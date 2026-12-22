use metal_core::hotkeys::{self, HotkeyAction};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer,
    PostThreadMessageW, SetTimer, TranslateMessage, EVENT_SYSTEM_FOREGROUND, MSG,
    WINEVENT_OUTOFCONTEXT, WM_HOTKEY, WM_QUIT, WM_TIMER,
};

const TIMER_ID_POLL: usize = 100;

#[derive(Debug, Clone)]
pub enum DaemonEvent {
    ForegroundChanged { exe: String },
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
    Tick,
}

static EVENT_TX: OnceLock<std::sync::Mutex<Option<Sender<DaemonEvent>>>> = OnceLock::new();

fn query_window_exe(hwnd: HWND) -> Option<String> {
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
            return Some(String::from_utf16_lossy(&buf[..len as usize]));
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
    if let Some(exe) = query_window_exe(hwnd) {
        if let Some(lock) = EVENT_TX.get() {
            if let Ok(guard) = lock.lock() {
                if let Some(tx) = guard.as_ref() {
                    let _ = tx.send(DaemonEvent::ForegroundChanged { exe });
                }
            }
        }
    }
}

/// Registers one hotkey for this thread, with its place in `HotkeyAction::ALL` as the id.
fn register(id: usize, key: &str) -> Result<(), String> {
    let (mods, vk) = hotkeys::parse_hotkey(key).ok_or_else(|| format!("Invalid hotkey '{key}'"))?;
    let mods = HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT;
    unsafe { RegisterHotKey(None, id as i32, mods, vk) }.map_err(|e| {
        if e.code().0 as u32 & 0xFFFF == 1409 {
            format!("Hotkey {key} is already in use by another app")
        } else {
            format!("Failed to register hotkey {key}: {e}")
        }
    })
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
            for (id, (action, key)) in HotkeyAction::ALL.into_iter().zip(&keys).enumerate() {
                if key.trim().is_empty() {
                    continue;
                }
                match register(id, key) {
                    Ok(()) => tracing::info!("Registered {key} for {}", action.label()),
                    Err(e) => {
                        tracing::error!("{}: {e}", action.label());
                        errors.push((action, e));
                    }
                }
            }
            let _ = tx.send(DaemonEvent::HotkeyRegistration(errors));

            let timer = SetTimer(None, TIMER_ID_POLL, 1000, None);

            // Emit initial foreground window
            let fg = GetForegroundWindow();
            if let Some(exe) = query_window_exe(fg) {
                let _ = tx.send(DaemonEvent::ForegroundChanged { exe });
            }

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                match msg.message {
                    WM_HOTKEY => {
                        if let Some(action) = HotkeyAction::ALL.get(msg.wParam.0) {
                            let _ = tx.send(DaemonEvent::Hotkey(*action));
                        }
                    }
                    WM_TIMER => {
                        let _ = tx.send(DaemonEvent::Tick);
                    }
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }

            if timer != 0 {
                let _ = KillTimer(None, timer);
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
