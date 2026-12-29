use crate::targets::is_process_elevated;
use metal_core::highlights::GameEvent;
use metal_core::hotkeys::{self, HotkeyAction, MOD_ALT, MOD_CTRL, MOD_SHIFT};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer,
    PostThreadMessageW, SetTimer, TranslateMessage, EVENT_SYSTEM_FOREGROUND, MSG,
    WINEVENT_OUTOFCONTEXT, WM_HOTKEY, WM_QUIT, WM_TIMER,
};

const TIMER_ID_POLL: usize = 100;
const TIMER_ID_KEY_POLL: usize = 101;
const KEY_POLL_MS: u32 = 25;
/// Window used to deduplicate `WM_HOTKEY` against the hook-free `GetAsyncKeyState` fallback so
/// one physical key press never triggers an action twice.
const DEDUPE_WINDOW: Duration = Duration::from_millis(150);

#[derive(Debug, Clone)]
pub enum DaemonEvent {
    ForegroundChanged {
        exe: String,
        pid: u32,
        elevated: bool,
    },
    Hotkey(HotkeyAction),
    /// The player said the voice command.
    VoiceClip,
    /// Hotkeys have been set up; lists the ones that failed and why.
    HotkeyRegistration(Vec<(HotkeyAction, String)>),
    /// A replay save or recording started from a hotkey has finished in the background.
    SaveFinished {
        replay: bool,
        error: Option<String>,
    },
    /// The player did something in a game that reports it.
    Game(GameEvent),
    Tick,
}

static EVENT_TX: OnceLock<std::sync::Mutex<Option<Sender<DaemonEvent>>>> = OnceLock::new();

fn query_window_info(hwnd: HWND) -> Option<(String, u32, bool)> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return None;
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc_handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(proc_handle);
        if ok && len > 0 {
            let exe = String::from_utf16_lossy(&buf[..len as usize]);
            let elevated = is_process_elevated(pid);
            return Some((exe, pid, elevated));
        }
    }
    None
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if let Some((exe, pid, elevated)) = query_window_info(hwnd) {
        if let Some(lock) = EVENT_TX.get() {
            if let Ok(guard) = lock.lock() {
                if let Some(tx) = guard.as_ref() {
                    let _ = tx.send(DaemonEvent::ForegroundChanged { exe, pid, elevated });
                }
            }
        }
    }
}

/// Registers one hotkey for this thread, with its place in `HotkeyAction::ALL` as the id.
fn register(id: usize, key: &str) -> Result<(u32, u32), String> {
    let (mods, vk) = hotkeys::parse_hotkey(key).ok_or_else(|| format!("Invalid hotkey '{key}'"))?;
    let win_mods = HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT;
    unsafe { RegisterHotKey(None, id as i32, win_mods, vk) }
        .map(|()| (mods, vk))
        .map_err(|e| {
            if e.code().0 as u32 & 0xFFFF == 1409 {
                format!("Hotkey {key} is already in use by another app")
            } else {
                format!("Failed to register hotkey {key}: {e}")
            }
        })
}

fn is_vk_down(vk: u32) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

#[derive(Debug, Clone)]
struct TrackedBinding {
    id: usize,
    action: HotkeyAction,
    mods: u32,
    vk: u32,
    was_down: bool,
    wm_hotkey_at: Option<Instant>,
    poll_at: Option<Instant>,
}

/// Combines event-driven `WM_HOTKEY` delivery with a hook-free `GetAsyncKeyState` edge-detection
/// fallback (for games that set `RIDEV_NOHOTKEYS` and suppress `WM_HOTKEY`), while ensuring one
/// physical press never double-fires and held keys never auto-repeat.
#[derive(Debug, Default)]
pub struct HotkeyTracker {
    bindings: Vec<TrackedBinding>,
}

impl HotkeyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// Starts tracking a successfully registered hotkey, latching its initial physical state so a
    /// key already held at startup does not spuriously fire.
    pub fn add(&mut self, id: usize, action: HotkeyAction, mods: u32, vk: u32, initially_down: bool) {
        self.bindings.push(TrackedBinding {
            id,
            action,
            mods,
            vk,
            was_down: initially_down,
            wm_hotkey_at: None,
            poll_at: None,
        });
    }

    /// Processes a `WM_HOTKEY` message. Returns `None` if the polling fallback already fired for
    /// this exact physical press.
    pub fn on_wm_hotkey(&mut self, id: usize, now: Instant) -> Option<HotkeyAction> {
        let binding = self.bindings.iter_mut().find(|b| b.id == id)?;
        let already_polled = binding.was_down
            && binding
                .poll_at
                .is_some_and(|t| now.saturating_duration_since(t) < DEDUPE_WINDOW);
        if already_polled {
            return None;
        }
        binding.was_down = true;
        binding.wm_hotkey_at = Some(now);
        Some(binding.action)
    }

    /// Polls key states using a caller-provided predicate (Win32 `GetAsyncKeyState` in production,
    /// deterministic mocks in tests) and returns actions whose main key transitioned up -> down
    /// with exact modifiers and without a recent `WM_HOTKEY` for the same binding.
    pub fn poll(&mut self, now: Instant, is_down: impl Fn(u32) -> bool) -> Vec<HotkeyAction> {
        let mut current_mods = 0u32;
        if is_down(u32::from(VK_MENU.0)) {
            current_mods |= MOD_ALT;
        }
        if is_down(u32::from(VK_CONTROL.0)) {
            current_mods |= MOD_CTRL;
        }
        if is_down(u32::from(VK_SHIFT.0)) {
            current_mods |= MOD_SHIFT;
        }
        let win_down = is_down(u32::from(VK_LWIN.0)) || is_down(u32::from(VK_RWIN.0));

        let mut fired = Vec::new();
        for binding in &mut self.bindings {
            let down = is_down(binding.vk);
            if !down {
                binding.was_down = false;
                continue;
            }
            if binding.was_down {
                continue;
            }
            // Latch on the rising edge even if modifiers don't match, so releasing an extra
            // modifier while holding the main key never fires unexpectedly.
            binding.was_down = true;
            if win_down || current_mods != binding.mods {
                continue;
            }
            let recent_wm = binding
                .wm_hotkey_at
                .is_some_and(|t| now.saturating_duration_since(t) < DEDUPE_WINDOW);
            if recent_wm {
                continue;
            }
            binding.poll_at = Some(now);
            fired.push(binding.action);
        }
        fired
    }
}

pub struct WinEventLoopHandle {
    thread_id: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl WinEventLoopHandle {
    pub fn spawn(
        tx: Sender<DaemonEvent>,
        keys: [String; HotkeyAction::ALL.len()],
    ) -> Self {
        let lock = EVENT_TX.get_or_init(|| std::sync::Mutex::new(None));
        *lock.lock().unwrap() = Some(tx.clone());

        let (tid_tx, tid_rx) = std::sync::mpsc::channel();
        let join = std::thread::spawn(move || unsafe {
            let tid = GetCurrentThreadId();
            let _ = tid_tx.send(tid);

            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );

            let mut errors = Vec::new();
            let mut tracker = HotkeyTracker::new();
            for (id, (action, key)) in HotkeyAction::ALL.into_iter().zip(&keys).enumerate() {
                if key.trim().is_empty() {
                    continue;
                }
                match register(id, key) {
                    Ok((mods, vk)) => {
                        tracing::info!("Registered {key} for {}", action.label());
                        tracker.add(id, action, mods, vk, is_vk_down(vk));
                    }
                    Err(e) => {
                        tracing::error!("{}: {e}", action.label());
                        errors.push((action, e));
                    }
                }
            }
            let _ = tx.send(DaemonEvent::HotkeyRegistration(errors));

            let tick_timer = SetTimer(None, TIMER_ID_POLL, 1000, None);
            let key_timer = if tracker.is_empty() {
                0
            } else {
                SetTimer(None, TIMER_ID_KEY_POLL, KEY_POLL_MS, None)
            };

            // Emit initial foreground window
            let fg = GetForegroundWindow();
            if let Some((exe, pid, elevated)) = query_window_info(fg) {
                let _ = tx.send(DaemonEvent::ForegroundChanged { exe, pid, elevated });
            }

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                match msg.message {
                    WM_HOTKEY => {
                        if let Some(action) = tracker.on_wm_hotkey(msg.wParam.0, Instant::now()) {
                            let _ = tx.send(DaemonEvent::Hotkey(action));
                        }
                    }
                    WM_TIMER => {
                        if msg.wParam.0 == tick_timer {
                            let _ = tx.send(DaemonEvent::Tick);
                        } else if key_timer != 0 && msg.wParam.0 == key_timer {
                            for action in tracker.poll(Instant::now(), is_vk_down) {
                                let _ = tx.send(DaemonEvent::Hotkey(action));
                            }
                        }
                    }
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }

            if tick_timer != 0 {
                let _ = KillTimer(None, tick_timer);
            }
            if key_timer != 0 {
                let _ = KillTimer(None, key_timer);
            }
            for id in 0..HotkeyAction::ALL.len() {
                let _ = UnregisterHotKey(None, id as i32);
            }
            if !hook.is_invalid() {
                let _ = UnhookWinEvent(hook);
            }
        });

        let thread_id = tid_rx.recv().unwrap_or(0);
        Self {
            thread_id,
            join: Some(join),
        }
    }

    pub fn stop(&mut self) {
        if self.thread_id != 0 {
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for WinEventLoopHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VK_F8: u32 = 0x77;
    const VK_F9: u32 = 0x78;

    #[test]
    fn wm_hotkey_deduplicates_following_poll_and_no_autorepeat() {
        let mut tracker = HotkeyTracker::new();
        tracker.add(0, HotkeyAction::SaveClip, 0, VK_F8, false);
        let t0 = Instant::now();

        assert_eq!(tracker.on_wm_hotkey(0, t0), Some(HotkeyAction::SaveClip));
        // Key still held on subsequent polls must not double-fire or auto-repeat.
        assert!(tracker.poll(t0 + Duration::from_millis(12), |vk| vk == VK_F8).is_empty());
        assert!(tracker.poll(t0 + Duration::from_millis(200), |vk| vk == VK_F8).is_empty());

        // Release resets the latch; a new WM_HOTKEY fires again.
        assert!(tracker.poll(t0 + Duration::from_millis(225), |_| false).is_empty());
        assert_eq!(
            tracker.on_wm_hotkey(0, t0 + Duration::from_millis(250)),
            Some(HotkeyAction::SaveClip)
        );
    }

    #[test]
    fn poll_fallback_fires_once_and_suppresses_late_wm_hotkey() {
        let mut tracker = HotkeyTracker::new();
        tracker.add(0, HotkeyAction::ToggleRecording, 0, VK_F9, false);
        let t0 = Instant::now();

        // Poll observes key down before WM_HOTKEY (or when a game suppresses WM_HOTKEY via
        // RIDEV_NOHOTKEYS).
        assert_eq!(
            tracker.poll(t0, |vk| vk == VK_F9),
            vec![HotkeyAction::ToggleRecording]
        );
        // Late WM_HOTKEY for the same physical press must be deduplicated.
        assert_eq!(tracker.on_wm_hotkey(0, t0 + Duration::from_millis(5)), None);
        // Holding key down never repeats.
        assert!(tracker.poll(t0 + Duration::from_millis(300), |vk| vk == VK_F9).is_empty());

        // Releasing and pressing again fires cleanly.
        assert!(tracker.poll(t0 + Duration::from_millis(325), |_| false).is_empty());
        assert_eq!(
            tracker.poll(t0 + Duration::from_millis(350), |vk| vk == VK_F9),
            vec![HotkeyAction::ToggleRecording]
        );
    }

    #[test]
    fn poll_enforces_exact_modifiers_and_ignores_initially_held_keys() {
        let mut tracker = HotkeyTracker::new();
        tracker.add(0, HotkeyAction::SaveClip, 0, VK_F8, true);
        tracker.add(1, HotkeyAction::ToggleRecording, MOD_CTRL | MOD_SHIFT, VK_F9, false);
        let t0 = Instant::now();

        // F8 was already held on startup -> must not fire until released and pressed again.
        assert!(tracker.poll(t0, |vk| vk == VK_F8).is_empty());
        assert!(tracker.poll(t0 + Duration::from_millis(25), |_| false).is_empty());

        // Ctrl+F8 must NOT fire plain F8; releasing Ctrl while still holding F8 must NOT fire F8.
        let ctrl = u32::from(VK_CONTROL.0);
        let shift = u32::from(VK_SHIFT.0);
        let lwin = u32::from(VK_LWIN.0);
        assert!(tracker
            .poll(t0 + Duration::from_millis(50), |vk| vk == VK_F8 || vk == ctrl)
            .is_empty());
        assert!(tracker
            .poll(t0 + Duration::from_millis(75), |vk| vk == VK_F8)
            .is_empty());

        // Win+Ctrl+Shift+F9 must NOT fire Ctrl+Shift+F9.
        assert!(tracker
            .poll(t0 + Duration::from_millis(100), |vk| vk == VK_F9
                || vk == ctrl
                || vk == shift
                || vk == lwin)
            .is_empty());
        assert!(tracker.poll(t0 + Duration::from_millis(125), |_| false).is_empty());

        // Exact Ctrl+Shift+F9 fires cleanly.
        assert_eq!(
            tracker.poll(t0 + Duration::from_millis(150), |vk| vk == VK_F9
                || vk == ctrl
                || vk == shift),
            vec![HotkeyAction::ToggleRecording]
        );
    }

    #[test]
    fn rapid_deliberate_double_tap_via_wm_hotkey_fires_both_times() {
        let mut tracker = HotkeyTracker::new();
        tracker.add(2, HotkeyAction::Bookmark, 0, 0x79, false);
        let t0 = Instant::now();

        assert_eq!(tracker.on_wm_hotkey(2, t0), Some(HotkeyAction::Bookmark));
        // Key released before second deliberate tap 90ms later.
        assert!(tracker.poll(t0 + Duration::from_millis(30), |_| false).is_empty());
        // Even if poll happens right as the second tap begins within the dedupe window, poll defers
        // to WM_HOTKEY so the second tap still fires exactly once.
        assert!(tracker.poll(t0 + Duration::from_millis(85), |vk| vk == 0x79).is_empty());
        assert_eq!(
            tracker.on_wm_hotkey(2, t0 + Duration::from_millis(90)),
            Some(HotkeyAction::Bookmark)
        );
    }
}
