use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer,
    PostThreadMessageW, SetTimer, TranslateMessage, EVENT_SYSTEM_FOREGROUND, MSG,
    WINEVENT_OUTOFCONTEXT, WM_HOTKEY, WM_QUIT, WM_TIMER,
};

pub const HOTKEY_ID_SAVE_CLIP: i32 = 1;
pub const HOTKEY_ID_TOGGLE_RECORD: i32 = 2;
const TIMER_ID_POLL: usize = 100;

#[derive(Debug, Clone)]
pub enum DaemonEvent {
    ForegroundChanged { exe: String },
    HotkeySaveClip,
    HotkeyToggleRecord,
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

/// Parses a hotkey string like `"Alt+F10"` or `"Ctrl+Shift+F9"` into Win32 modifiers + VK code.
pub fn parse_hotkey(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut vk: Option<u32> = None;

    for part in spec.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "alt" => mods |= MOD_ALT,
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            key => {
                if let Some(rest) = key.strip_prefix('f') {
                    if let Ok(n) = rest.parse::<u32>() {
                        if (1..=24).contains(&n) {
                            vk = Some(0x70 + (n - 1)); // VK_F1..VK_F24
                        }
                    }
                } else if key.len() == 1 {
                    let b = key.as_bytes()[0].to_ascii_uppercase();
                    if b.is_ascii_alphanumeric() {
                        vk = Some(u32::from(b));
                    }
                }
            }
        }
    }

    vk.map(|v| (mods, v))
}

pub struct WinEventLoopHandle {
    thread_id: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl WinEventLoopHandle {
    pub fn spawn(
        tx: Sender<DaemonEvent>,
        clip_hotkey: String,
        record_hotkey: String,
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

            if let Some((mods, vk)) = parse_hotkey(&clip_hotkey) {
                let _ = RegisterHotKey(None, HOTKEY_ID_SAVE_CLIP, mods, vk);
            }
            if let Some((mods, vk)) = parse_hotkey(&record_hotkey) {
                let _ = RegisterHotKey(None, HOTKEY_ID_TOGGLE_RECORD, mods, vk);
            }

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
                        let id = msg.wParam.0 as i32;
                        if id == HOTKEY_ID_SAVE_CLIP {
                            let _ = tx.send(DaemonEvent::HotkeySaveClip);
                        } else if id == HOTKEY_ID_TOGGLE_RECORD {
                            let _ = tx.send(DaemonEvent::HotkeyToggleRecord);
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
            let _ = UnregisterHotKey(None, HOTKEY_ID_SAVE_CLIP);
            let _ = UnregisterHotKey(None, HOTKEY_ID_TOGGLE_RECORD);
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
