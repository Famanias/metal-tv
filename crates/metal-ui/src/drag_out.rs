//! Dragging clips out of the window, as files that other programs can take.

use crate::win_shell::files_in_memory;
use std::cell::Cell;
use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{IDropSource, CF_HDROP, DROPEFFECT_COPY};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, GetKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{SHCreateDataObject, SHDoDragDrop};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowThreadProcessId, KillTimer, SendMessageW, SetTimer, WindowFromPoint, WM_LBUTTONUP,
};

thread_local! {
    static WAITING: Cell<Vec<PathBuf>> = const { Cell::new(Vec::new()) };
}

/// Hands the drag over to Windows, once this frame is done. Must be called on the window's thread.
pub fn drag_files(files: &[PathBuf]) {
    WAITING.set(files.to_vec());
    // Windows runs its own message loop until the files are dropped. From a timer that loop isn't
    // inside egui or winit, so the window goes on drawing and nothing is locked.
    unsafe { SetTimer(None, 0, 0, Some(begin)) };
}

unsafe extern "system" fn begin(_: HWND, _: u32, timer: usize, _: u32) {
    let _ = KillTimer(None, timer);
    let files = WAITING.take();
    let released = GetKeyState(i32::from(VK_LBUTTON.0)) >= 0;
    if files.is_empty() || released {
        return;
    }
    // Windows keeps the real release for itself, and without one egui would go on dragging.
    let window = GetCapture();
    SendMessageW(window, WM_LBUTTONUP, WPARAM(0), LPARAM(0));
    if let Ok(data) = files_as_data(&files) {
        // Only ever a copy: the clip stays where it is.
        let _ = SHDoDragDrop(window, &data, None::<&IDropSource>, DROPEFFECT_COPY);
    }
}

/// The files as another program is offered them.
pub fn files_as_data(files: &[PathBuf]) -> Result<IDataObject, String> {
    let list = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let mut medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
    medium.u.hGlobal = files_in_memory(files)?;
    unsafe {
        // The shell's own, which also keeps the picture shown beside the mouse.
        SHCreateDataObject::<_, IDataObject>(None, None, None::<&IDataObject>)
            .and_then(|data| data.SetData(&list, &medium, true).map(|()| data))
            .map_err(|e| e.to_string())
    }
}

/// Whether the mouse is on another program's window, which can lie on top of this one.
pub fn over_another_window() -> bool {
    let (mut at, mut process) = (POINT::default(), 0);
    unsafe {
        if GetCursorPos(&mut at).is_err() {
            return false;
        }
        GetWindowThreadProcessId(WindowFromPoint(at), Some(&mut process));
    }
    process != 0 && process != std::process::id()
}
