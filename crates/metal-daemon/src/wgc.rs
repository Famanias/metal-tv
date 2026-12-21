use metal_core::traits::CaptureBackend;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HMONITOR, MONITOR_DEFAULTTOPRIMARY, SRCCOPY,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, IsIconic, SM_CXSCREEN, SM_CYSCREEN,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureTarget {
    PrimaryDisplay,
    Display(isize),
    Window(isize),
}

struct WgcPipeline {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    _d3d_device: IDirect3DDevice,
    _item: GraphicsCaptureItem,
    frame_pool: Direct3D11CaptureFramePool,
    _session: GraphicsCaptureSession,
    staging: Option<(u32, u32, ID3D11Texture2D)>,
}

/// Real Windows Graphics Capture (WGC) backend initialized on an MTA COM thread,
/// supporting `CaptureTarget::Window` and `CaptureTarget::Display` with `IsIconic` guard,
/// `SetIsBorderRequired(false)`, and D3D11 fixed-resolution letterbox copy.
/// Falls back cleanly to GDI `BitBlt` only when WGC is unavailable (e.g. headless session).
pub struct WgcCapture {
    target: CaptureTarget,
    width: u32,
    height: u32,
    fps: u32,
    frame_interval: Duration,
    last_frame: Instant,
    last_valid_frame: Vec<u8>,
    has_valid_frame: bool,
    wgc: Option<WgcPipeline>,
    com_initialized: bool,
}

pub type DesktopCapture = WgcCapture;

// SAFETY: WGC & D3D11 interfaces are created in MTA (`COINIT_MULTITHREADED`) and owned exclusively by the capture thread.
unsafe impl Send for WgcCapture {}

impl WgcCapture {
    pub fn new(fps: u32) -> Self {
        Self::for_target(CaptureTarget::PrimaryDisplay, fps)
    }

    pub fn for_target(target: CaptureTarget, fps: u32) -> Self {
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let fps = fps.clamp(15, 120);

        let wgc = match Self::try_init_wgc(target) {
            Ok(p) => {
                tracing::info!("WGC capture initialized for {target:?}");
                Some(p)
            }
            Err(e) => {
                tracing::warn!("WGC init failed for {target:?}: {e}; falling back to GDI BitBlt");
                None
            }
        };
        let (width, height) = if let Some(ref p) = wgc {
            if let Ok(sz) = p._item.Size() {
                ((sz.Width.max(64) as u32) & !1, (sz.Height.max(64) as u32) & !1)
            } else {
                Self::screen_dims()
            }
        } else {
            Self::screen_dims()
        };

        Self {
            target,
            width,
            height,
            fps,
            frame_interval: Duration::from_secs_f64(1.0 / f64::from(fps)),
            last_frame: Instant::now(),
            last_valid_frame: vec![0u8; (width * height * 4) as usize],
            has_valid_frame: false,
            wgc,
            com_initialized,
        }
    }

    pub fn is_using_wgc(&self) -> bool {
        self.wgc.is_some()
    }

    fn screen_dims() -> (u32, u32) {
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(640) as u32;
        let h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(360) as u32;
        (w & !1, h & !1)
    }

    fn try_init_wgc(target: CaptureTarget) -> windows::core::Result<WgcPipeline> {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let feature_levels = [D3D_FEATURE_LEVEL_11_0];

        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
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
            2,
            size,
        )?;
        let session = frame_pool.CreateCaptureSession(&item)?;
        // Best-effort borderless capture on Windows 11+
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture()?;

        Ok(WgcPipeline {
            device,
            context,
            _d3d_device: d3d_device,
            _item: item,
            frame_pool,
            _session: session,
            staging: None,
        })
    }

    fn capture_wgc_frame(&mut self, out: &mut Vec<u8>) -> bool {
        if let CaptureTarget::Window(raw_hwnd) = self.target {
            if unsafe { IsIconic(HWND(raw_hwnd as *mut std::ffi::c_void)).as_bool() } {
                out.clear();
                out.extend_from_slice(&self.last_valid_frame);
                return true;
            }
        }

        let Some(ref mut wgc) = self.wgc else {
            return false;
        };

        let Ok(frame) = wgc.frame_pool.TryGetNextFrame() else {
            if !self.has_valid_frame {
                return false;
            }
            // CFR pacing: reuse last valid frame if compositor hasn't produced a new one yet
            out.clear();
            out.extend_from_slice(&self.last_valid_frame);
            return true;
        };

        let Ok(surface) = frame.Surface() else {
            if !self.has_valid_frame {
                return false;
            }
            out.clear();
            out.extend_from_slice(&self.last_valid_frame);
            return true;
        };

        let Ok(access) = surface.cast::<IDirect3DDxgiInterfaceAccess>() else {
            return false;
        };
        let Ok(src_tex) = (unsafe { access.GetInterface::<ID3D11Texture2D>() }) else {
            return false;
        };

        let mut src_desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { src_tex.GetDesc(&mut src_desc) };

        let sw = src_desc.Width;
        let sh = src_desc.Height;
        let needs_new = match &wgc.staging {
            Some((tw, th, _)) => *tw != sw || *th != sh,
            None => true,
        };
        if needs_new {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: sw,
                Height: sh,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging_tex: Option<ID3D11Texture2D> = None;
            if unsafe { wgc.device.CreateTexture2D(&desc, None, Some(&mut staging_tex)).is_ok() } {
                if let Some(tex) = staging_tex {
                    wgc.staging = Some((sw, sh, tex));
                }
            }
        }

        if let Some((_, _, ref staging_tex)) = wgc.staging {
            unsafe {
                wgc.context.CopyResource(staging_tex, &src_tex);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                if wgc
                    .context
                    .Map(staging_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .is_ok()
                {
                    let dst_w = self.width as usize;
                    let dst_h = self.height as usize;
                    self.last_valid_frame.fill(0);

                    let copy_w = (sw as usize).min(dst_w);
                    let copy_h = (sh as usize).min(dst_h);
                    let pitch = mapped.RowPitch as usize;
                    let src_base = mapped.pData.cast::<u8>();

                    for row in 0..copy_h {
                        let src_row = std::slice::from_raw_parts(src_base.add(row * pitch), copy_w * 4);
                        let dst_off = row * dst_w * 4;
                        self.last_valid_frame[dst_off..dst_off + copy_w * 4]
                            .copy_from_slice(src_row);
                    }
                    wgc.context.Unmap(staging_tex, 0);
                    self.has_valid_frame = true;
                }
            }
        }

        out.clear();
        out.extend_from_slice(&self.last_valid_frame);
        true
    }

    fn capture_gdi_fallback(&mut self, out: &mut Vec<u8>) {
        let byte_len = (self.width * self.height * 4) as usize;
        out.resize(byte_len, 0);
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
                Some(out.as_mut_ptr().cast()),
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

impl Drop for WgcCapture {
    fn drop(&mut self) {
        self.wgc = None;
        if self.com_initialized {
            unsafe {
                CoUninitialize();
            }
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
        let elapsed = self.last_frame.elapsed();
        if elapsed < self.frame_interval {
            std::thread::sleep(self.frame_interval - elapsed);
        }
        self.last_frame = Instant::now();

        if self.wgc.is_some() && self.capture_wgc_frame(out) {
            return true;
        }
        self.capture_gdi_fallback(out);
        true
    }
}
