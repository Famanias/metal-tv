use metal_core::config::ToastCorner;
use metal_ffmpeg::import::VIDEO_TYPES;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, GlobalFree, BOOL, ERROR_CANCELLED, HANDLE, HGLOBAL, HWND, RPC_E_CHANGED_MODE,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenElevation,
    TokenIntegrityLevel, TOKEN_ELEVATION, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, WaitForSingleObject,
    PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, ILCreateFromPathW, IShellItem, SHCreateItemFromParsingName,
    SHOpenFolderAndSelectItems, ShellExecuteW, DROPFILES, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
    FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Validates that a URL strictly uses the `https://` scheme and contains no control characters.
pub fn validate_https_url(url: &str) -> Result<&str, String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return Err(format!("Refused non-HTTPS URL: {trimmed}"));
    }
    if trimmed.len() <= "https://".len() {
        return Err("Refused empty HTTPS URL".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Refused URL containing whitespace or control characters".to_string());
    }
    Ok(trimmed)
}

/// Restores, shows, and focuses the main Metal TV window by title via Win32
/// (`FindWindowW` + `ShowWindow(SW_SHOW | SW_RESTORE)` + `SetForegroundWindow`),
/// working even while `eframe`'s event loop is asleep in the system tray.
pub fn restore_main_window(window_title: &str) -> bool {
    let wide: Vec<u16> = window_title
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        // The class of eframe's windows. By title alone it could be a folder of the same name.
        if let Ok(hwnd) = FindWindowW(w!("Window Class"), PCWSTR(wide.as_ptr())) {
            if !hwnd.0.is_null() {
                set_cloaked(hwnd, false);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
                return true;
            }
        }
    }
    false
}

/// Keeps a window off the screen and taskbar even while it's technically visible.
pub fn set_cloaked(hwnd: HWND, cloaked: bool) {
    let value = BOOL::from(cloaked);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            std::ptr::addr_of!(value).cast(),
            std::mem::size_of_val(&value) as u32,
        );
    }
}

/// Applies Windows 11 DWM rounded corners and `#262A33` border color to an opaque frameless window.
pub fn apply_win11_dwm_frame(hwnd: HWND) {
    unsafe {
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::addr_of!(pref).cast(),
            std::mem::size_of_val(&pref) as u32,
        );
        // COLORREF is 0x00BBGGRR -> #262A33 = 0x00332A26
        let border_color: u32 = 0x0033_2A26;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            std::ptr::addr_of!(border_color).cast(),
            std::mem::size_of_val(&border_color) as u32,
        );
    }
}

/// The full path the way other programs understand it, without the `\\?\` that `canonicalize` adds.
fn plain_path(path: &Path) -> String {
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    without_verbatim(&full.to_string_lossy())
}

fn without_verbatim(full: &str) -> String {
    match full.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => full.strip_prefix(r"\\?\").unwrap_or(full).to_owned(),
    }
}

/// Paths as `CF_HDROP` lists them: each ends with a zero, and the list with one more.
pub fn hdrop_list(files: &[PathBuf]) -> Vec<u16> {
    let mut list = Vec::new();
    for file in files {
        list.extend(plain_path(file).encode_utf16());
        list.push(0);
    }
    list.push(0);
    list
}

/// Files as `CF_HDROP`, the way the clipboard and dragging both want them.
pub fn files_in_memory(files: &[PathBuf]) -> Result<HGLOBAL, String> {
    let header = DROPFILES {
        pFiles: std::mem::size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    in_memory(Some(header), &hdrop_list(files))
}

/// Copies files to the Windows clipboard as `CF_HDROP` so the user can Ctrl+V directly into
/// Discord, Slack, or Explorer.
pub fn copy_files_to_clipboard(files: &[PathBuf]) -> Result<(), String> {
    set_clipboard(u32::from(CF_HDROP.0), files_in_memory(files)?)
}

/// Copies plain text to the Windows clipboard.
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    set_clipboard(u32::from(CF_UNICODETEXT.0), in_memory(None, &wide)?)
}

/// Memory that Windows can pass on to other programs.
fn in_memory(header: Option<DROPFILES>, wide: &[u16]) -> Result<HGLOBAL, String> {
    let header_size = header.map_or(0, |_| std::mem::size_of::<DROPFILES>());
    let total_bytes = header_size + wide.len() * 2;
    unsafe {
        let hglobal =
            GlobalAlloc(GMEM_MOVEABLE, total_bytes).map_err(|e| format!("GlobalAlloc failed: {e}"))?;
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            let _ = GlobalFree(hglobal);
            return Err("GlobalLock returned null".into());
        }
        if let Some(header) = header {
            std::ptr::write(ptr.cast::<DROPFILES>(), header);
        }
        let dest_wide = ptr.cast::<u8>().add(header_size).cast::<u16>();
        std::ptr::copy_nonoverlapping(wide.as_ptr(), dest_wide, wide.len());
        let _ = GlobalUnlock(hglobal);
        Ok(hglobal)
    }
}

/// Puts `memory` on the clipboard, which owns it from then on.
fn set_clipboard(format: u32, memory: HGLOBAL) -> Result<(), String> {
    unsafe {
        // Another app may be holding the clipboard for a moment.
        let mut opened = OpenClipboard(None);
        for _ in 0..10 {
            if opened.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
            opened = OpenClipboard(None);
        }
        let result = opened.map_err(|e| format!("OpenClipboard failed: {e}")).and_then(|()| {
            let _ = EmptyClipboard();
            let set = SetClipboardData(format, HANDLE(memory.0));
            let _ = CloseClipboard();
            set.map(drop).map_err(|e| format!("SetClipboardData failed: {e}"))
        });
        if result.is_err() {
            let _ = GlobalFree(memory);
        }
        result
    }
}

/// Opens Windows Explorer with `path` selected using Win32 `SHOpenFolderAndSelectItems`
/// (safe on commas, spaces, and Unicode paths).
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let clean = plain_path(path);
    let wide: Vec<u16> = clean.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
        if pidl.is_null() {
            return Err(format!("ILCreateFromPathW failed for {clean}"));
        }
        let hr = SHOpenFolderAndSelectItems(pidl, None, 0);
        CoTaskMemFree(Some(pidl.cast()));
        hr.map_err(|e| format!("SHOpenFolderAndSelectItems failed: {e}"))
    }
}

/// Opens a validated `https://` URL in the default browser via Win32 `ShellExecuteW`.
/// Rejects non-HTTPS URLs and never spawns `cmd.exe`.
pub fn open_url(url: &str) -> Result<(), String> {
    let valid = validate_https_url(url)?;
    let wide: Vec<u16> = valid.encode_utf16().chain(std::iter::once(0)).collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        return Err(format!("ShellExecuteW failed with code {}", res.0 as isize));
    }
    Ok(())
}

/// Lets the user pick a folder in Windows' own dialog. `Ok(None)` if they cancel.
pub fn pick_folder_dialog(initial_dir: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let picked = open_dialog("Select Metal TV Clip Storage Folder", initial_dir, None)?;
    Ok(picked.into_iter().next())
}

/// Lets the user pick videos. Empty if they cancel.
pub fn pick_videos_dialog() -> Result<Vec<PathBuf>, String> {
    let types = VIDEO_TYPES.map(|t| format!("*.{t}")).join(";");
    open_dialog("Import videos", None, Some(&types))
}

/// Windows' dialog for a folder, or for any number of files of these `types`.
fn open_dialog(title: &str, initial_dir: Option<&Path>, types: Option<&str>) -> Result<Vec<PathBuf>, String> {
    unsafe {
        let coinit = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = if coinit.is_ok() {
            true
        } else if coinit == RPC_E_CHANGED_MODE {
            false
        } else {
            return Err(format!("CoInitializeEx failed: {coinit:?}"));
        };

        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let _guard = ComGuard(should_uninit);

        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("Failed to create FileOpenDialog: {e}"))?;

        let kind = if types.is_some() { FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST } else { FOS_PICKFOLDERS };
        let opts = dialog
            .GetOptions()
            .map_err(|e| format!("GetOptions failed: {e}"))?;
        dialog
            .SetOptions(opts | kind | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR)
            .map_err(|e| format!("SetOptions failed: {e}"))?;

        let _ = dialog.SetTitle(&HSTRING::from(title));
        if let Some(types) = types.map(HSTRING::from) {
            let videos = COMDLG_FILTERSPEC { pszName: w!("Videos"), pszSpec: PCWSTR(types.as_ptr()) };
            let _ = dialog.SetFileTypes(&[videos]);
        }

        if let Some(dir) = initial_dir.filter(|p| p.exists()) {
            let clean = dir.to_string_lossy();
            let wide: Vec<u16> = clean
                .strip_prefix(r"\\?\")
                .unwrap_or(&clean)
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            if let Ok(folder) =
                SHCreateItemFromParsingName::<PCWSTR, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
            {
                let _ = dialog.SetFolder(&folder);
            }
        }

        if let Err(err) = dialog.Show(None) {
            if err.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(Vec::new());
            }
            return Err(format!("Folder picker failed: {err}"));
        }

        let items = dialog.GetResults().map_err(|e| format!("GetResults failed: {e}"))?;
        let count = items.GetCount().map_err(|e| format!("GetCount failed: {e}"))?;
        let path = |i| {
            let item = items.GetItemAt(i).map_err(|e| format!("GetItemAt failed: {e}"))?;
            let raw_name = item
                .GetDisplayName(SIGDN_FILESYSPATH)
                .map_err(|e| format!("GetDisplayName failed: {e}"))?;
            let name = raw_name.to_string().map_err(|e| format!("Invalid UTF-16 path: {e}"));
            CoTaskMemFree(Some(raw_name.as_ptr().cast()));
            name.map(PathBuf::from)
        };
        (0..count).map(path).collect()
    }
}

/// Shows the corner notification with the sibling `metal-toast.exe`. `key` is what to press next.
pub fn show_toast(corner: ToastCorner, title: &str, subtitle: &str, key: &str, failed: bool) {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("metal-toast.exe")));
    let Some(exe) = exe.filter(|p| p.is_file()) else {
        return;
    };
    let _ = Command::new(exe)
        .creation_flags(CREATE_NO_WINDOW)
        .args(["--title", title, "--subtitle", subtitle, "--hotkey", key])
        .args(["--corner", corner.as_str()])
        .args(failed.then_some("--failed"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Launches the sibling `metal-daemon.exe` next to the current executable with no console window.
pub fn spawn_sibling_daemon() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "current_exe has no parent directory".to_string())?;
    let daemon_path = dir.join("metal-daemon.exe");
    if !daemon_path.exists() {
        return Err(format!(
            "Sibling daemon binary not found at {}",
            daemon_path.display()
        ));
    }

    Command::new(&daemon_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Failed to spawn metal-daemon.exe: {e}"))?;

    Ok(())
}

/// High integrity RID (`SECURITY_MANDATORY_HIGH_RID`, Administrator).
const HIGH_INTEGRITY_RID: u32 = 0x3000;

fn is_token_elevated(token: HANDLE) -> bool {
    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len = 0u32;
    let elevated = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    };
    if elevated.is_ok() && elevation.TokenIsElevated != 0 {
        return true;
    }

    let mut label_len = 0u32;
    let _ = unsafe { GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut label_len) };
    if label_len == 0 {
        return false;
    }
    let mut buf = vec![0u8; label_len as usize];
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buf.as_mut_ptr().cast()),
            label_len,
            &mut label_len,
        )
    };
    if ok.is_err() || (label_len as usize) < std::mem::size_of::<TOKEN_MANDATORY_LABEL>() {
        return false;
    }
    unsafe {
        let label = &*(buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>());
        let sid = label.Label.Sid;
        if sid.0.is_null() {
            return false;
        }
        let count_ptr = GetSidSubAuthorityCount(sid);
        if count_ptr.is_null() || *count_ptr == 0 {
            return false;
        }
        let rid_ptr = GetSidSubAuthority(sid, u32::from(*count_ptr - 1));
        !rid_ptr.is_null() && *rid_ptr >= HIGH_INTEGRITY_RID
    }
}

/// Whether the current UI process is running elevated as Administrator.
pub fn is_current_process_elevated() -> bool {
    let mut token = HANDLE::default();
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let elevated = is_token_elevated(token);
        let _ = CloseHandle(token);
        elevated
    }
}

/// Launches a fresh elevated copy of this executable via Windows UAC (`ShellExecuteW` `"runas"`),
/// instructing it to wait for `wait_pid` to exit before acquiring the single-instance mutex.
pub fn launch_elevated_self(wait_pid: u32) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let exe_str = exe.to_string_lossy();
    let exe_clean = exe_str.strip_prefix(r"\\?\").unwrap_or(&exe_str);
    let exe_wide: Vec<u16> = exe_clean.encode_utf16().chain(std::iter::once(0)).collect();
    let args = format!("--wait-pid {wait_pid}");
    let args_wide: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();

    let res = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe_wide.as_ptr()),
            PCWSTR(args_wide.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = res.0 as isize;
    if code <= 32 {
        let last_err = unsafe { GetLastError() };
        if code == 5 || last_err == ERROR_CANCELLED {
            return Err("Administrator restart was cancelled.".into());
        }
        return Err(format!("Couldn't restart as Administrator (code {code})."));
    }
    Ok(())
}

/// Waits up to `timeout` for `pid` to exit, used during an Administrator restart handoff so the
/// previous copy releases its single-instance mutex and tray icon before the new copy starts.
pub fn wait_for_process_exit(pid: u32, timeout: Duration) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(handle, ms);
            let _ = CloseHandle(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_on_a_network_share_stay_whole() {
        assert_eq!(without_verbatim(r"\\?\C:\Clips\a.mp4"), r"C:\Clips\a.mp4");
        assert_eq!(without_verbatim(r"\\?\UNC\nas\clips\a.mp4"), r"\\nas\clips\a.mp4");
        assert_eq!(without_verbatim(r"Z:\gone.mp4"), r"Z:\gone.mp4");
    }
}
