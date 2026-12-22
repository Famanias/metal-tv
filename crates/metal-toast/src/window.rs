use crate::render::pixmap_to_premul_bgra;
use metal_core::config::ToastCorner;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetSystemMetrics,
    PeekMessageW, RegisterClassW, SetWindowDisplayAffinity, SetWindowPos, TranslateMessage,
    UpdateLayeredWindow, HWND_TOPMOST, MSG, PM_REMOVE, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// A zero-GPU layered window in a corner of the screen. Clicks pass through it, it never takes
/// focus, and it doesn't appear in recordings.
pub struct Overlay {
    hwnd: HWND,
    corner: ToastCorner,
    margin: i32,
}

impl Overlay {
    pub fn new(title: PCWSTR, corner: ToastCorner, margin: i32) -> Option<Self> {
        unsafe {
            let class_name: PCWSTR = w!("MetalTvToastClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW;
            let hwnd = CreateWindowExW(
                ex_style, class_name, title, WS_POPUP, 0, 0, 1, 1, None, None, None, None,
            )
            .ok()?;
            // Needs Windows 10 2004; on anything older it's simply recorded.
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            Some(Self {
                hwnd,
                corner,
                margin,
            })
        }
    }

    /// Puts `pixmap` on screen in place of whatever was there.
    pub fn show(&self, pixmap: &Pixmap) {
        let (w, h) = (pixmap.width() as i32, pixmap.height() as i32);
        unsafe {
            let right = GetSystemMetrics(SM_CXSCREEN) - w - self.margin;
            let bottom = GetSystemMetrics(SM_CYSCREEN) - h - self.margin - 48;
            let (x, y) = match self.corner {
                ToastCorner::TopLeft => (self.margin, self.margin),
                ToastCorner::TopRight => (right, self.margin),
                ToastCorner::BottomLeft => (self.margin, bottom),
                ToastCorner::BottomRight => (right, bottom),
            };
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            if let Ok(hbmp) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                if !bits.is_null() {
                    let bgra = pixmap_to_premul_bgra(pixmap);
                    std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits.cast::<u8>(), bgra.len());
                }
                let old_obj = SelectObject(mem_dc, hbmp);
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    self.hwnd,
                    screen_dc,
                    Some(&POINT { x, y }),
                    Some(&SIZE { cx: w, cy: h }),
                    mem_dc,
                    Some(&POINT { x: 0, y: 0 }),
                    windows::Win32::Foundation::COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                SelectObject(mem_dc, old_obj);
                let _ = DeleteObject(hbmp);
            }
            let _ = DeleteDC(mem_dc);
            ReleaseDC(None, screen_dc);
            // Asked for every time: a game that opened since may be on top as well.
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// Shows the rendered toast for `duration_ms`.
pub fn show_toast_window(pixmap: &Pixmap, corner: ToastCorner, duration_ms: u64) {
    let Some(overlay) = Overlay::new(w!("Metal TV Toast"), corner, 24) else {
        return;
    };
    overlay.show(pixmap);
    let start = Instant::now();
    let dur = Duration::from_millis(duration_ms);
    let mut msg = MSG::default();
    while start.elapsed() < dur {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}
