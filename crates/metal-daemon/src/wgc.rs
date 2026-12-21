use metal_core::traits::CaptureBackend;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

/// Desktop BGRA capture backend initialized on an MTA COM thread.
/// Uses Win32 GDI BitBlt as a zero-dependency, universally available capture path
/// that works across all displays and headless sessions without DLL injection.
pub struct DesktopCapture {
    width: u32,
    height: u32,
    fps: u32,
    frame_interval: Duration,
    last_frame: Instant,
    com_initialized: bool,
}

impl DesktopCapture {
    pub fn new(fps: u32) -> Self {
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(640) as u32;
        let h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(360) as u32;
        // Ensure even dimensions for yuv420p
        let width = w & !1;
        let height = h & !1;
        let fps = fps.clamp(15, 120);
        Self {
            width,
            height,
            fps,
            frame_interval: Duration::from_secs_f64(1.0 / f64::from(fps)),
            last_frame: Instant::now(),
            com_initialized,
        }
    }
}

impl Drop for DesktopCapture {
    fn drop(&mut self) {
        if self.com_initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

impl CaptureBackend for DesktopCapture {
    fn width(&self) -> u32 {
        self.width
    }

    fn height(&self) -> u32 {
        self.height
    }

    fn fps(&self) -> u32 {
        self.fps
    }

    fn next_bgra_frame(&mut self, out: &mut Vec<u8>) -> bool {
        let elapsed = self.last_frame.elapsed();
        if elapsed < self.frame_interval {
            std::thread::sleep(self.frame_interval - elapsed);
        }
        self.last_frame = Instant::now();

        let byte_len = (self.width * self.height * 4) as usize;
        out.resize(byte_len, 0);

        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return true;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let hbmp = CreateCompatibleBitmap(screen_dc, self.width as i32, self.height as i32);
            let old = SelectObject(mem_dc, hbmp);
            let _ = BitBlt(
                mem_dc,
                0,
                0,
                self.width as i32,
                self.height as i32,
                screen_dc,
                0,
                0,
                SRCCOPY,
            );

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: self.width as i32,
                    biHeight: -(self.height as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let _ = GetDIBits(
                mem_dc,
                hbmp,
                0,
                self.height,
                Some(out.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );

            SelectObject(mem_dc, old);
            let _ = DeleteObject(hbmp);
            let _ = DeleteDC(mem_dc);
            ReleaseDC(None, screen_dc);
        }
        true
    }
}
