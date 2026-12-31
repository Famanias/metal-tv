//! Starting the app when the user signs in to Windows.

use crate::win_shell::{restore_main_window, set_cloaked};
use metal_core::brand::{APP_NAME, OLD_APP_NAME};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;
use std::path::Path;
use std::time::Duration;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, HWND, LPARAM,
    RECT, WPARAM,
};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, IsIconic, IsWindowVisible, PostMessageW, WM_PAINT,
};

/// Starts the app without showing its window.
pub const TRAY_FLAG: &str = "--tray";
/// Waits for a previous process ID to exit before taking over the single-instance lock.
pub const WAIT_PID_FLAG: &str = "--wait-pid";

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

pub fn startup_command(exe: &Path) -> String {
    format!("\"{}\" {TRAY_FLAG}", exe.display())
}

/// Adds or removes this app from the programs Windows starts at sign-in, for this user only.
pub fn set_launch_on_startup(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    write_run_value(RUN_KEY, on.then(|| startup_command(&exe)).as_deref())
}

/// Whether the app is already open, told by a mutex that's held until this process ends.
pub fn is_already_open(mutex: PCWSTR) -> bool {
    // Left open on purpose. Windows closes it with the process.
    match unsafe { CreateMutexW(None, false, mutex) } {
        Ok(_) => (unsafe { GetLastError() }) == ERROR_ALREADY_EXISTS,
        // An elevated copy owns the mutex with a higher integrity label.
        Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
    }
}

/// Shows the window of the copy that's already open. False if it has none, so it may be stuck.
pub fn show_open_copy() -> bool {
    // One that has only just started needs a moment to make its window.
    (0..30).any(|_| {
        restore_main_window(APP_NAME) || {
            std::thread::sleep(Duration::from_millis(100));
            false
        }
    })
}

fn window_of(owner: &impl HasWindowHandle) -> Option<HWND> {
    match owner.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut c_void)),
        _ => None,
    }
}

/// Where eframe saves the window's size and position.
const WINDOW_KEY: &str = "window";
/// The app never gets smaller than this, in points.
pub const MIN_SIZE: [f32; 2] = [800.0, 540.0];
pub const USUAL_SIZE: [f32; 2] = [1280.0, 760.0];

/// Remembers the window's last proper size. eframe also saves the size of a minimised window,
/// 160 pixels wide in the corner, and the next start would open it like that.
pub struct WindowMemory {
    hwnd: isize,
    good: Option<String>,
}

impl WindowMemory {
    /// Also makes the window its usual size if it was opened with such a saved one.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let hwnd = window_of(cc)?;
        let mut rect = RECT::default();
        let known = unsafe { GetClientRect(hwnd, &mut rect) }.is_ok();
        // A point is at least a pixel, so anything below this is too small on every screen.
        let too_small = (rect.right as f32) < MIN_SIZE[0] || (rect.bottom as f32) < MIN_SIZE[1];
        let mut good = cc.storage.and_then(|s| s.get_string(WINDOW_KEY));
        if known && too_small {
            good = None;
            let show = |command| cc.egui_ctx.send_viewport_cmd(command);
            show(egui::ViewportCommand::InnerSize(USUAL_SIZE.into()));
            show(egui::ViewportCommand::OuterPosition(egui::pos2(100.0, 100.0)));
        }
        Some(Self { hwnd: hwnd.0 as isize, good })
    }

    /// Call when eframe has just saved the window. The next start mustn't open in full screen.
    pub fn keep(&mut self, storage: &mut dyn eframe::Storage, full_screen: bool) {
        let minimised = unsafe { IsIconic(HWND(self.hwnd as *mut c_void)) }.as_bool();
        self.keep_unless(minimised || full_screen, storage);
    }

    fn keep_unless(&mut self, unusual: bool, storage: &mut dyn eframe::Storage) {
        if unusual {
            // Empty means none, so the next start uses the usual size.
            storage.set_string(WINDOW_KEY, self.good.clone().unwrap_or_default());
        } else {
            self.good = storage.get_string(WINDOW_KEY);
        }
    }
}

pub fn is_hidden(frame: &eframe::Frame) -> bool {
    window_of(frame).is_some_and(|hwnd| !unsafe { IsWindowVisible(hwnd) }.as_bool())
}

/// Runs the app once a second while its window is hidden. Windows never asks a hidden window to
/// paint, so tray commands would wait until it's opened. eframe also keeps a whole CPU core busy
/// waiting for a repaint that never comes.
pub fn keep_running_while_hidden(cc: &eframe::CreationContext<'_>) {
    let Some(hwnd) = window_of(cc).map(|h| h.0 as isize) else { return };
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        let hwnd = HWND(hwnd as *mut c_void);
        unsafe {
            if !IsWindowVisible(hwnd).as_bool()
                && PostMessageW(hwnd, WM_PAINT, WPARAM(0), LPARAM(0)).is_err()
            {
                return;
            }
        }
    });
}

/// Keeps the window hidden until it's opened from the tray. eframe always shows it once the first
/// frame is drawn, so it stays cloaked until it's hidden again right after.
/// `restore_main_window` lifts the cloak.
pub fn start_hidden(cc: &eframe::CreationContext<'_>) {
    if let Some(hwnd) = window_of(cc) {
        set_cloaked(hwnd, true);
    }
    cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
}

fn write_run_value(key: PCWSTR, command: Option<&str>) -> Result<(), String> {
    // The old name, or people who had this on would get a second entry.
    let name = HSTRING::from(OLD_APP_NAME);
    let result = unsafe {
        match command {
            Some(command) => {
                let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key,
                    &name,
                    REG_SZ.0,
                    Some(wide.as_ptr().cast()),
                    (wide.len() * 2) as u32,
                )
            }
            None => match RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &name) {
                // It wasn't set to start.
                ERROR_FILE_NOT_FOUND => return Ok(()),
                result => result,
            },
        }
    };
    result.ok().map_err(|e| e.message())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{RegDeleteTreeW, RegGetValueW, RRF_RT_REG_SZ};

    #[test]
    fn a_minimised_window_does_not_replace_the_saved_size() {
        #[derive(Default)]
        struct Saved(String);
        impl eframe::Storage for Saved {
            fn get_string(&self, _: &str) -> Option<String> {
                Some(self.0.clone())
            }
            fn set_string(&mut self, _: &str, value: String) {
                self.0 = value;
            }
            fn flush(&mut self) {}
        }
        let mut memory = WindowMemory { hwnd: 0, good: None };
        let mut saved = Saved("tiny".into());
        memory.keep_unless(true, &mut saved);
        assert_eq!(saved.0, "", "nothing proper is known yet");
        saved.0 = "1280x760".into();
        memory.keep_unless(false, &mut saved);
        saved.0 = "tiny".into();
        memory.keep_unless(true, &mut saved);
        assert_eq!(saved.0, "1280x760");
    }

    #[test]
    fn only_the_first_copy_opens() {
        let mutex = w!("Local\\MetalTvOpenTest");
        assert!(!is_already_open(mutex));
        assert!(is_already_open(mutex));
    }

    #[test]
    fn startup_entry_is_written_and_removed() {
        // A key of its own, so the test never changes what this PC starts.
        let key = w!(r"Software\MetalTvStartupTest");
        let read = || unsafe {
            let (mut buf, mut size) = ([0u16; 260], 520u32);
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                &HSTRING::from(OLD_APP_NAME),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .ok()
            .ok()
            .map(|()| String::from_utf16_lossy(&buf[..size as usize / 2 - 1]))
        };
        let command = startup_command(Path::new(r"C:\Program Files\Metal\metal-ui.exe"));
        write_run_value(key, Some(&command)).unwrap();
        let written = read();
        write_run_value(key, None).unwrap();
        let removed = read();
        let again = write_run_value(key, None);
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key) };

        assert_eq!(
            written.as_deref(),
            Some(r#""C:\Program Files\Metal\metal-ui.exe" --tray"#)
        );
        assert_eq!(removed, None);
        assert_eq!(again, Ok(()), "removing it twice is fine");
    }
}
