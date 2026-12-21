use std::path::Path;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_HDROP;
use windows::Win32::UI::Shell::DROPFILES;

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
    // Strip verbatim prefix `\\?\` if present so apps accept the drop path cleanly
    let clean = path_str.strip_prefix(r"\\?\").unwrap_or(&path_str);
    let mut wide: Vec<u16> = clean.encode_utf16().collect();
    wide.push(0); // null terminator for path
    wide.push(0); // double-null terminator for DROPFILES list

    let header_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_size + wide.len() * 2;

    unsafe {
        OpenClipboard(None).map_err(|e| format!("OpenClipboard failed: {e}"))?;
        let _ = EmptyClipboard();

        let hglobal = GlobalAlloc(GMEM_MOVEABLE, total_bytes)
            .map_err(|e| {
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

/// Opens Windows Explorer with `path` selected.
pub fn reveal_in_explorer(path: &Path) {
    let arg = format!("/select,{}", path.to_string_lossy());
    let _ = std::process::Command::new("explorer.exe").arg(arg).spawn();
}

/// Opens a URL in the default system browser.
pub fn open_url(url: &str) {
    let _ = std::process::Command::new("cmd.exe")
        .args(["/C", "start", "", url])
        .spawn();
}
