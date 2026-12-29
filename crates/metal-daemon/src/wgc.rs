use crate::capture_timing::{timed, CaptureTiming};
use crate::wasapi::ensure_mta;
use metal_core::traits::CaptureBackend;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::SizeInt32;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
    MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HMONITOR, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, SRCCOPY,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, IsIconic, IsWindow, MONITORINFOF_PRIMARY, SM_CXSCREEN, SM_CYSCREEN,
};

/// Longest gap (system sleep, debugger) that's filled with repeats rather than skipped.
const MAX_CATCH_UP: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureTarget {
    PrimaryDisplay,
    Display(isize),
    Window(isize),
}

fn monitor_info(raw: isize) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = HMONITOR(raw as *mut std::ffi::c_void);
    unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool().then_some(info)
}

impl CaptureTarget {
    /// `None` once the window is closed or the display is gone.
    pub(crate) fn is_minimized(self) -> Option<bool> {
        match self {
            Self::PrimaryDisplay => Some(false),
            Self::Display(raw) => monitor_info(raw).map(|_| false),
            Self::Window(raw) => {
                let hwnd = HWND(raw as *mut std::ffi::c_void);
                unsafe { IsWindow(hwnd).as_bool().then(|| IsIconic(hwnd).as_bool()) }
            }
        }
    }

    fn is_primary_display(self) -> bool {
        match self {
            Self::PrimaryDisplay => true,
            Self::Display(raw) => {
                monitor_info(raw).is_some_and(|info| info.dwFlags & MONITORINFOF_PRIMARY != 0)
            }
            Self::Window(_) => false,
        }
    }
}

/// Keeps to a fixed timetable. Sleeping "one interval from now" each time would run slow, because
/// every sleep overshoots a little.
pub(crate) struct Pace {
    interval: Duration,
    next_due: Option<Instant>,
}

impl Pace {
    pub(crate) fn new(fps: u32) -> Self {
        Self { interval: Duration::from_secs_f64(1.0 / f64::from(fps)), next_due: None }
    }

    /// Waits for the next frame's moment. Returns whether it's over already, by a frame or more.
    pub(crate) fn wait(&mut self) -> bool {
        let now = Instant::now();
        let mut due = *self.next_due.get_or_insert(now);
        let mut late = false;
        if due > now {
            std::thread::sleep(due - now);
        } else if now - due > MAX_CATCH_UP {
            due = now;
        } else {
            late = now - due >= self.interval;
        }
        self.next_due = Some(due + self.interval);
        late
    }
}

pub(crate) struct WgcPipeline {
    // Dropped in declaration order: close and release the capture session, frame pool,
    // capture item, and staging texture before the D3D11 device they depend on.
    session: GraphicsCaptureSession,
    frame_pool: Direct3D11CaptureFramePool,
    pub(crate) item: GraphicsCaptureItem,
    pool_size: SizeInt32,
    buffers: i32,
    staging: Option<(u32, u32, ID3D11Texture2D)>,
    d3d_device: IDirect3DDevice,
    pub(crate) context: ID3D11DeviceContext,
    pub(crate) device: ID3D11Device,
}

impl WgcPipeline {
    /// With `on_card`, frames are encoded where they are: the device can do video, and there's one
    /// buffer more, because the newest frame is held on to.
    pub(crate) fn open(target: CaptureTarget, on_card: bool) -> windows::core::Result<Self> {
        let mut flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        if on_card {
            flags |= D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        }
        let buffers = if on_card { 3 } else { 2 };
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let feature_levels = [D3D_FEATURE_LEVEL_11_0];

        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                flags,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }

        let device = device.ok_or_else(windows::core::Error::from_win32)?;
        let context = context.ok_or_else(windows::core::Error::from_win32)?;
        let dxgi_device: IDXGIDevice = device.cast()?;
        let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device)? };
        let d3d_device: IDirect3DDevice = inspectable.cast()?;

        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = match target {
            CaptureTarget::Window(raw_hwnd) => {
                let hwnd = HWND(raw_hwnd as *mut std::ffi::c_void);
                if unsafe { IsIconic(hwnd).as_bool() } {
                    return Err(windows::core::Error::from_win32());
                }
                unsafe { interop.CreateForWindow(hwnd)? }
            }
            CaptureTarget::Display(raw_hmon) => {
                let hmon = HMONITOR(raw_hmon as *mut std::ffi::c_void);
                unsafe { interop.CreateForMonitor(hmon)? }
            }
            CaptureTarget::PrimaryDisplay => {
                let hmon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
                unsafe { interop.CreateForMonitor(hmon)? }
            }
        };

        let size = item.Size()?;
        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &d3d_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            buffers,
            size,
        )?;
        let session = match frame_pool.CreateCaptureSession(&item) {
            Ok(s) => s,
            Err(e) => {
                let _ = frame_pool.Close();
                return Err(e);
            }
        };
        let pipeline = WgcPipeline {
            session,
            frame_pool,
            item,
            pool_size: size,
            buffers,
            staging: None,
            d3d_device,
            context,
            device,
        };
        // Best-effort borderless capture on Windows 11+
        let _ = pipeline.session.SetIsBorderRequired(false);
        pipeline.session.StartCapture()?;

        Ok(pipeline)
    }

    /// The graphics driver restarted or the card is gone. No frame will come anymore.
    pub(crate) fn is_lost(&self) -> bool {
        unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }

    /// The newest frame since the last call, if there's one at the size the source has now.
    pub(crate) fn newest_frame(
        &mut self,
        source_size: &SourceSize,
    ) -> windows::core::Result<Option<Direct3D11CaptureFrame>> {
        let mut newest: Option<Direct3D11CaptureFrame> = None;
        while let Ok(frame) = self.frame_pool.TryGetNextFrame() {
            if let Some(old) = newest.replace(frame) {
                let _ = old.Close();
            }
        }
        let Some(frame) = newest else {
            return Ok(None);
        };

        let content = frame.ContentSize()?;
        if content != self.pool_size {
            // This frame is cropped or padded to the old size. Keep the last good picture and
            // take the next one at the new size.
            let _ = frame.Close();
            drop(frame);
            if content.Width > 0 && content.Height > 0 {
                self.frame_pool.Recreate(
                    &self.d3d_device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    self.buffers,
                    content,
                )?;
                self.pool_size = content;
                let (ew, eh) = even_dims(content.Width, content.Height);
                source_size.set(ew, eh);
            }
            return Ok(None);
        }
        Ok(Some(frame))
    }
}

impl Drop for WgcPipeline {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.frame_pool.Close();
    }
}

/// Size of the captured source right now, shared with whoever owns the session.
#[derive(Debug, Clone, Default)]
pub struct SourceSize(Arc<AtomicU64>);

impl SourceSize {
    pub fn set(&self, w: u32, h: u32) {
        self.0
            .store((u64::from(w) << 32) | u64::from(h), Ordering::Relaxed);
    }

    pub fn get(&self) -> (u32, u32) {
        let v = self.0.load(Ordering::Relaxed);
        ((v >> 32) as u32, v as u32)
    }
}

/// Encoder-safe even dimensions, matching `fit_bgra`'s 1-pixel odd tolerance.
pub fn even_dims(width: i32, height: i32) -> (u32, u32) {
    (
        (width.max(64) as u32) & !1,
        (height.max(64) as u32) & !1,
    )
}

pub(crate) fn frame_texture(
    frame: &Direct3D11CaptureFrame,
) -> windows::core::Result<ID3D11Texture2D> {
    let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
    unsafe { access.GetInterface() }
}

/// A BGRA texture that the processor can read.
pub(crate) fn staging_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> windows::core::Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
    texture.ok_or_else(windows::core::Error::empty)
}

/// Copies a BGRA image into a `dw`×`dh` buffer. Same size (give or take the odd pixel dropped for
/// the encoder) is a straight copy; anything else is scaled to fit, with black bars.
pub fn fit_bgra(
    src: &[u8],
    pitch: usize,
    (sw, sh): (usize, usize),
    dst: &mut [u8],
    (dw, dh): (usize, usize),
) {
    if sw == 0 || sh == 0 {
        return;
    }
    if sw.abs_diff(dw) <= 1 && sh.abs_diff(dh) <= 1 {
        let (w, h) = (sw.min(dw), sh.min(dh));
        for y in 0..h {
            dst[y * dw * 4..][..w * 4].copy_from_slice(&src[y * pitch..][..w * 4]);
        }
        return;
    }

    dst.fill(0);
    let scale = (dw as f64 / sw as f64).min(dh as f64 / sh as f64);
    let w = ((sw as f64 * scale).round() as usize).clamp(1, dw);
    let h = ((sh as f64 * scale).round() as usize).clamp(1, dh);
    let (left, top) = ((dw - w) / 2, (dh - h) / 2);
    // Bilinear with 8-bit weights: (first sample, second sample, weight of the second).
    let axis = |out: usize, len: usize| -> Vec<(usize, usize, u32)> {
        (0..out)
            .map(|i| {
                let p = ((i as f64 + 0.5) * len as f64 / out as f64 - 0.5).max(0.0);
                let a = (p as usize).min(len - 1);
                (a, (a + 1).min(len - 1), ((p - a as f64) * 256.0) as u32)
            })
            .collect()
    };
    let xs = axis(w, sw);
    for (y, (y0, y1, fy)) in axis(h, sh).into_iter().enumerate() {
        let (r0, r1) = (&src[y0 * pitch..][..sw * 4], &src[y1 * pitch..][..sw * 4]);
        let row = &mut dst[((top + y) * dw + left) * 4..][..w * 4];
        for (px, &(x0, x1, fx)) in row.chunks_exact_mut(4).zip(&xs) {
            for c in 0..4 {
                let at = |r: &[u8], x: usize| u32::from(r[x * 4 + c]);
                let a = at(r0, x0) * (256 - fx) + at(r0, x1) * fx;
                let b = at(r1, x0) * (256 - fx) + at(r1, x1) * fx;
                px[c] = ((a * (256 - fy) + b * fy) >> 16) as u8;
            }
        }
    }
}

/// Windows Graphics Capture (WGC) of one window or display, at a constant frame rate.
///
/// The output size is fixed when capture starts; if the source is resized, its picture is scaled
/// to fit. The primary display falls back to GDI `BitBlt` when WGC is unavailable. Nothing else does:
/// GDI copies that display, which would record whatever is on it.
pub struct WgcCapture {
    target: CaptureTarget,
    width: u32,
    height: u32,
    fps: u32,
    pace: Pace,
    /// Latest picture; black until the first one arrives.
    current: Vec<u8>,
    source_size: SourceSize,
    wgc: Option<WgcPipeline>,
    timing: Option<CaptureTiming>,
}

pub type DesktopCapture = WgcCapture;

// SAFETY: The process-wide MTA stays alive via `ensure_mta()`, `CreateFreeThreaded` and D3D11
// interfaces are agile/free-threaded, and `WgcCapture` owns no thread-local COM state.
unsafe impl Send for WgcCapture {}

impl WgcCapture {
    pub fn new(fps: u32) -> windows::core::Result<Self> {
        Self::for_target(CaptureTarget::PrimaryDisplay, fps)
    }

    pub fn for_target(target: CaptureTarget, fps: u32) -> windows::core::Result<Self> {
        ensure_mta();
        let fps = fps.clamp(15, 120);
        let wgc = match WgcPipeline::open(target, false) {
            Ok(p) => {
                tracing::info!("WGC capture initialized for {target:?}");
                Some(p)
            }
            Err(e) if !target.is_primary_display() => {
                tracing::warn!("WGC init failed for {target:?}: {e}");
                return Err(e);
            }
            Err(e) => {
                tracing::warn!("WGC init failed for {target:?}: {e}; falling back to GDI BitBlt");
                None
            }
        };
        let (width, height) = match wgc.as_ref().and_then(|p| p.item.Size().ok()) {
            Some(sz) => even_dims(sz.Width, sz.Height),
            None => Self::screen_dims(),
        };
        let source_size = SourceSize::default();
        source_size.set(width, height);

        Ok(Self {
            target,
            width,
            height,
            fps,
            pace: Pace::new(fps),
            current: vec![0u8; (width * height * 4) as usize],
            source_size,
            wgc,
            timing: CaptureTiming::if_enabled(width, height, fps),
        })
    }

    pub fn source_size(&self) -> SourceSize {
        self.source_size.clone()
    }

    pub fn is_using_wgc(&self) -> bool {
        self.wgc.is_some()
    }

    fn screen_dims() -> (u32, u32) {
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(640) as u32;
        let h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(360) as u32;
        (w & !1, h & !1)
    }

    /// Updates `current` if the compositor has produced a new picture.
    fn poll_wgc(&mut self) -> windows::core::Result<()> {
        let Some(wgc) = self.wgc.as_mut() else {
            return Ok(());
        };
        let Some(frame) = wgc.newest_frame(&self.source_size)? else {
            return Ok(());
        };

        let copy = (|| -> windows::core::Result<()> {
            let texture = frame_texture(&frame)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { texture.GetDesc(&mut desc) };
            let (sw, sh) = (desc.Width, desc.Height);

            if !matches!(&wgc.staging, Some((w, h, _)) if *w == sw && *h == sh) {
                wgc.staging = Some((sw, sh, staging_texture(&wgc.device, sw, sh)?));
            }
            let Some((_, _, staging)) = &wgc.staging else {
                return Ok(());
            };
            let bytes = sw as usize * sh as usize * 4;
            unsafe {
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                // The copy is only queued here. `Map` waits until the graphics card has done it.
                timed(&mut self.timing, "GPU to memory", bytes, || {
                    wgc.context.CopyResource(staging, &texture);
                    wgc.context
                        .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                })?;
                let pitch = mapped.RowPitch as usize;
                if !mapped.pData.is_null() && pitch >= sw as usize * 4 && sh > 0 {
                    let src =
                        std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * sh as usize);
                    timed(&mut self.timing, "copy or resize", bytes, || {
                        fit_bgra(
                            src,
                            pitch,
                            (sw as usize, sh as usize),
                            &mut self.current,
                            (self.width as usize, self.height as usize),
                        );
                    });
                }
                wgc.context.Unmap(staging, 0);
            }
            Ok(())
        })();
        let _ = frame.Close();
        copy
    }

    /// Copies the primary display. Only for display targets; see the type docs.
    fn capture_gdi(&mut self) {
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return;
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
                    biHeight: -(self.height as i32),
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
                Some(self.current.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            SelectObject(mem_dc, old);
            let _ = DeleteObject(hbmp);
            let _ = DeleteDC(mem_dc);
            ReleaseDC(None, screen_dc);
        }
    }
}

impl CaptureBackend for WgcCapture {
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
        self.pace.wait();
        let Some(minimized) = self.target.is_minimized() else {
            return false;
        };
        if minimized {
            // Hold the last picture; a minimized window has nothing real to show.
        } else if let Some(wgc) = &self.wgc {
            if wgc.is_lost() {
                return false;
            }
            if let Err(e) = self.poll_wgc() {
                tracing::debug!("WGC frame skipped: {e}");
            }
        } else {
            let mut timing = self.timing.take();
            timed(&mut timing, "GDI screen copy", self.current.len(), || self.capture_gdi());
            self.timing = timing;
        }
        timed(&mut self.timing, "copy to queue", self.current.len(), || {
            out.clear();
            out.extend_from_slice(&self.current);
        });
        true
    }
}
