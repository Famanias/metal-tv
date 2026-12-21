use std::path::Path;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_HDROP;
use windows::Win32::UI::Shell::{
    ILCreateFromPathW, SHOpenFolderAndSelectItems, ShellExecuteW, DROPFILES,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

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

/// Copies a local file path to the Windows clipboard as `CF_HDROP` so the user can Ctrl+V
/// directly into Discord, Slack, or Explorer.
pub fn copy_file_to_clipboard_hdrop(path: &Path) -> Result<(), String> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path_str = abs.to_string_lossy();
    let clean = path_str.strip_prefix(r"\\?\").unwrap_or(&path_str);
    let mut wide: Vec<u16> = clean.encode_utf16().collect();
    wide.push(0);
    wide.push(0);

    let header_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_size + wide.len() * 2;

    unsafe {
        OpenClipboard(None).map_err(|e| format!("OpenClipboard failed: {e}"))?;
        let _ = EmptyClipboard();

        let hglobal = GlobalAlloc(GMEM_MOVEABLE, total_bytes).map_err(|e| {
            let _ = CloseClipboard();
            format!("GlobalAlloc failed: {e}")
        })?;

        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            let _ = CloseClipboard();
            return Err("GlobalLock returned null".into());
        }

        let dropfiles = DROPFILES {
            pFiles: header_size as u32,
            fWide: true.into(),
            ..Default::default()
        };
        std::ptr::write(ptr.cast::<DROPFILES>(), dropfiles);
        let dest_wide = ptr.cast::<u8>().add(header_size).cast::<u16>();
        std::ptr::copy_nonoverlapping(wide.as_ptr(), dest_wide, wide.len());
        let _ = GlobalUnlock(hglobal);

        let res = SetClipboardData(u32::from(CF_HDROP.0), HANDLE(hglobal.0));
        let _ = CloseClipboard();
        res.map_err(|e| format!("SetClipboardData failed: {e}"))?;
    }

    Ok(())
}

/// Opens Windows Explorer with `path` selected using Win32 `SHOpenFolderAndSelectItems`
/// (safe on commas, spaces, and Unicode paths).
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path_str = abs.to_string_lossy();
    let clean = path_str.strip_prefix(r"\\?\").unwrap_or(&path_str);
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
