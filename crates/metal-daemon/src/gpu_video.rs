//! Captures and encodes on the graphics card. A frame never passes through normal memory, only the
//! finished H.264 does.
//!
//! NVIDIA only: other cards take the way through FFmpeg in `wgc.rs`, because this hasn't been tried
//! on them.

use crate::camera::{Library, Raw};
use crate::capture_timing::{timed, CaptureTiming};
use crate::recorder::EncodedVideo;
use crate::wasapi::ensure_mta;
use crate::webcam::{Overlay, Webcam};
use crate::wgc::{
    even_dims, frame_texture, staging_texture, CaptureTarget, Pace, SourceSize, WgcPipeline,
};
use metal_core::models::{EncoderKind, ResolutionPreset};
use metal_core::sight::{Area, Glimpse, Sign};
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{s, w, Error, Interface, Result, GUID, HRESULT, VARIANT};
use windows::Graphics::Capture::Direct3D11CaptureFrame;
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, LUID, RECT};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
    DXGI_RATIONAL,
};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, DXGI_ERROR_WAS_STILL_DRAWING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;

const NVIDIA: u32 = 0x10DE;
/// An encoder that does nothing for this long is broken.
const STUCK: Duration = Duration::from_secs(2);
/// Pictures the encoder can hold at a time.
const MAX_PICTURES: u32 = 12;

/// It failed while running, so it isn't used again until the recorder restarts.
static BROKEN: AtomicBool = AtomicBool::new(false);

type Size = (u32, u32);

/// The size of the video. The same as FFmpeg's `scale=-2:height`.
fn video_size((width, height): Size, resolution: ResolutionPreset) -> Size {
    match resolution.target_height() {
        Some(target) if target < height => {
            let half = f64::from(width) * f64::from(target) / f64::from(height) / 2.0;
            (half.round() as u32 * 2, target)
        }
        _ => (width, height),
    }
}

/// The part of the source that's used, and where it goes in the video. The odd pixel is dropped, as
/// in `fit_bgra`. Any other change of shape gets black bars.
fn fit(source: Size, video: Size, started: Size) -> (RECT, RECT) {
    let rect = |left: u32, top: u32, (width, height): Size| RECT {
        left: left as i32,
        top: top as i32,
        right: (left + width) as i32,
        bottom: (top + height) as i32,
    };
    let used = (source.0.min(source.0 & !1).max(1), source.1.min(source.1 & !1).max(1));
    if source.0.abs_diff(started.0) <= 1 && source.1.abs_diff(started.1) <= 1 {
        return (rect(0, 0, used), rect(0, 0, video));
    }
    let scale = (f64::from(video.0) / f64::from(used.0)).min(f64::from(video.1) / f64::from(used.1));
    let size = |n: u32, max: u32| ((f64::from(n) * scale).round() as u32).clamp(1, max);
    let drawn = (size(used.0, video.0), size(used.1, video.1));
    // Colour has half the resolution, so it starts at an even pixel.
    let at = (((video.0 - drawn.0) / 2) & !1, ((video.1 - drawn.1) / 2) & !1);
    (rect(0, 0, used), rect(at.0, at.1, drawn))
}

/// Whether this H.264 brings the settings that a decoder needs to start with it.
fn has_settings(h264: &[u8]) -> bool {
    h264.windows(4).any(|b| b[..3] == [0, 0, 1] && b[3] & 0x1F == 7)
}

/// Turns pictures into the encoder's format and size.
struct Converter {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext1,
    kinds: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    source: Size,
}

impl Converter {
    fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        source: Size,
        (video, started): (Size, Size),
        fps: u32,
    ) -> Result<Self> {
        let device: ID3D11VideoDevice = device.cast()?;
        let context: ID3D11VideoContext1 = context.cast()?;
        let rate = DXGI_RATIONAL { Numerator: fps, Denominator: 1 };
        let about = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: source.0,
            InputHeight: source.1,
            OutputFrameRate: rate,
            OutputWidth: video.0,
            OutputHeight: video.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let (from, to) = fit(source, video, started);
        unsafe {
            let kinds = device.CreateVideoProcessorEnumerator(&about)?;
            let processor = device.CreateVideoProcessor(&kinds, 0)?;
            let p = &processor;
            context.VideoProcessorSetStreamFrameFormat(p, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // Or the driver "improves" the picture, which costs time and changes its colours.
            context.VideoProcessorSetStreamAutoProcessingMode(p, 0, false);
            context.VideoProcessorSetStreamSourceRect(p, 0, true, Some(&from));
            context.VideoProcessorSetStreamDestRect(p, 0, true, Some(&to));
            context.VideoProcessorSetStreamColorSpace1(p, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            context.VideoProcessorSetOutputColorSpace1(p, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            let black = D3D11_VIDEO_COLOR {
                Anonymous: D3D11_VIDEO_COLOR_0 {
                    RGBA: D3D11_VIDEO_COLOR_RGBA { R: 0.0, G: 0.0, B: 0.0, A: 1.0 },
                },
            };
            context.VideoProcessorSetOutputBackgroundColor(p, false, &black);
            Ok(Self { device, context, kinds, processor, source })
        }
    }

    fn convert(&self, picture: &ID3D11Texture2D, out: &ID3D11Texture2D, slice: u32) -> Result<()> {
        let input_view = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0::default(),
        };
        let output_view = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2DArray: D3D11_TEX2D_ARRAY_VPOV {
                    MipSlice: 0,
                    FirstArraySlice: slice,
                    ArraySize: 1,
                },
            },
        };
        let (mut input, mut output) = (None, None);
        unsafe {
            self.device.CreateVideoProcessorInputView(
                picture,
                &self.kinds,
                &input_view,
                Some(&mut input),
            )?;
            self.device.CreateVideoProcessorOutputView(
                out,
                &self.kinds,
                &output_view,
                Some(&mut output),
            )?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(input),
                ..Default::default()
            };
            let done = self.context.VideoProcessorBlt(
                &self.processor,
                output.as_ref(),
                0,
                std::slice::from_ref(&stream),
            );
            ManuallyDrop::drop(&mut stream.pInputSurface);
            done
        }
    }
}

/// Media Foundation, running until this is dropped. Looked up instead of linked, for the reason
/// given in `camera.rs`.
struct MediaFoundation {
    shutdown: unsafe extern "system" fn() -> HRESULT,
    create_attributes: unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT,
    create_media_type: unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT,
    create_manager:
        unsafe extern "system" fn(*mut u32, *mut Option<IMFDXGIDeviceManager>) -> HRESULT,
    create_allocator: unsafe extern "system" fn(*const GUID, *mut Raw) -> HRESULT,
    create_sample: unsafe extern "system" fn(*mut Option<IMFSample>) -> HRESULT,
    create_buffer: unsafe extern "system" fn(u32, *mut Option<IMFMediaBuffer>) -> HRESULT,
    enum_transforms: unsafe extern "system" fn(
        GUID,
        u32,
        *const MFT_REGISTER_TYPE_INFO,
        *const MFT_REGISTER_TYPE_INFO,
        Raw,
        *mut *mut Option<IMFActivate>,
        *mut u32,
    ) -> HRESULT,
}

impl MediaFoundation {
    fn start() -> Result<Self> {
        let plat = Library::load(w!("mfplat.dll"))?;
        // SAFETY: The types are those of the functions in Microsoft's headers.
        unsafe {
            let startup: unsafe extern "system" fn(u32, u32) -> HRESULT =
                plat.function(s!("MFStartup"))?;
            let this = ManuallyDrop::new(Self {
                shutdown: plat.function(s!("MFShutdown"))?,
                create_attributes: plat.function(s!("MFCreateAttributes"))?,
                create_media_type: plat.function(s!("MFCreateMediaType"))?,
                create_manager: plat.function(s!("MFCreateDXGIDeviceManager"))?,
                create_allocator: plat.function(s!("MFCreateVideoSampleAllocatorEx"))?,
                create_sample: plat.function(s!("MFCreateSample"))?,
                create_buffer: plat.function(s!("MFCreateMemoryBuffer"))?,
                enum_transforms: plat.function(s!("MFTEnum2"))?,
            });
            startup(MF_VERSION, MFSTARTUP_LITE).ok()?;
            Ok(ManuallyDrop::into_inner(this))
        }
    }

    fn attributes(&self) -> Result<IMFAttributes> {
        let mut out = None;
        unsafe { (self.create_attributes)(&mut out, 1) }.ok()?;
        out.ok_or_else(Error::empty)
    }

    fn video_type(&self, format: &GUID, size: Size, fps: u32) -> Result<IMFMediaType> {
        let mut out = None;
        unsafe {
            (self.create_media_type)(&mut out).ok()?;
            let kind: IMFMediaType = out.ok_or_else(Error::empty)?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            kind.SetGUID(&MF_MT_SUBTYPE, format)?;
            kind.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(size.0) << 32 | u64::from(size.1))?;
            kind.SetUINT64(&MF_MT_FRAME_RATE, u64::from(fps) << 32 | 1)?;
            kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
            kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            Ok(kind)
        }
    }

    /// The H.264 encoder of one graphics card.
    fn encoder(&self, card: LUID) -> Result<IMFActivate> {
        let video = |format| MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: format,
        };
        let on_card = self.attributes()?;
        let mut luid = [0; 8];
        luid[..4].copy_from_slice(&card.LowPart.to_ne_bytes());
        luid[4..].copy_from_slice(&card.HighPart.to_ne_bytes());
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        unsafe {
            on_card.SetBlob(&MFT_ENUM_ADAPTER_LUID, &luid)?;
            (self.enum_transforms)(
                MFT_CATEGORY_VIDEO_ENCODER,
                (MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER).0 as u32,
                &video(MFVideoFormat_NV12),
                &video(MFVideoFormat_H264),
                on_card.as_raw(),
                &mut list,
                &mut count,
            )
            .ok()?;
            let found: Vec<_> = (0..count as usize).filter_map(|i| (*list.add(i)).take()).collect();
            CoTaskMemFree(Some(list as _));
            let first = found.into_iter().next();
            first.ok_or_else(|| Error::new(E_FAIL, "the card has no H.264 encoder"))
        }
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        let _ = unsafe { (self.shutdown)() };
    }
}

/// The encoder of the graphics card, through Windows' interface to it.
///
/// Dropped from top to bottom: each part needs the ones below it.
struct H264Encoder {
    pictures: IMFVideoSampleAllocatorEx,
    events: IMFMediaEventGenerator,
    transform: IMFTransform,
    activate: IMFActivate,
    _manager: IMFDXGIDeviceManager,
    streams: (u32, u32),
    /// Pictures the encoder has asked for.
    wanted: u32,
    drained: bool,
    ready: VecDeque<Vec<u8>>,
    /// Time of the last finished frame.
    last_time: i64,
    /// H.264 that belongs in front of the first frame, if the encoder keeps it separate.
    header: Vec<u8>,
    mf: MediaFoundation,
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.pictures.UninitializeSampleAllocator();
            let _ = self.activate.ShutdownObject();
        }
    }
}

impl H264Encoder {
    fn new(
        device: &ID3D11Device,
        card: LUID,
        size: Size,
        fps: u32,
        bitrate_kbps: u32,
    ) -> Result<Self> {
        let mf = MediaFoundation::start()?;
        let bits = bitrate_kbps.saturating_mul(1000);
        unsafe {
            // The encoder uses the device from its own threads.
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let (mut token, mut manager) = (0, None);
            (mf.create_manager)(&mut token, &mut manager).ok()?;
            let manager = manager.ok_or_else(Error::empty)?;
            manager.ResetDevice(device, token)?;

            let mut raw = std::ptr::null_mut();
            (mf.create_allocator)(&IMFVideoSampleAllocatorEx::IID, &mut raw).ok()?;
            let pictures = IMFVideoSampleAllocatorEx::from_raw(raw);
            pictures.SetDirectXManager(&manager)?;
            let options = mf.attributes()?;
            let bind = D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0;
            options.SetUINT32(&MF_SA_D3D11_BINDFLAGS, bind as u32)?;
            let input = mf.video_type(&MFVideoFormat_NV12, size, fps)?;
            pictures.InitializeSampleAllocatorEx(3, MAX_PICTURES, &options, &input)?;

            let activate = mf.encoder(card)?;
            let transform: IMFTransform = activate.ActivateObject()?;
            let events = transform.cast()?;
            let mut this = Self {
                pictures,
                events,
                transform,
                activate,
                _manager: manager,
                streams: (0, 0),
                wanted: 0,
                drained: false,
                ready: VecDeque::new(),
                last_time: -1,
                header: Vec::new(),
                mf,
            };
            let transform = &this.transform;
            transform.GetAttributes()?.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            let (mut from, mut to) = ([0], [0]);
            match transform.GetStreamIDs(&mut from, &mut to) {
                Ok(()) => this.streams = (from[0], to[0]),
                // They're numbered from 0.
                Err(e) if e.code() == E_NOTIMPL => {}
                Err(e) => return Err(e),
            }
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, this._manager.as_raw() as usize)?;

            let codec: ICodecAPI = transform.cast()?;
            // Each second starts a fragment.
            codec.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(fps))?;
            let peak = eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32;
            for (setting, value) in [
                // NVIDIA's encoder refuses this one, but makes none anyway. `take_output` checks.
                (&CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32)),
                (&CODECAPI_AVEncCommonRateControlMode, VARIANT::from(peak)),
                (&CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(bits)),
                (&CODECAPI_AVEncCommonMaxBitRate, VARIANT::from(bits)),
                (&CODECAPI_AVEncCommonBufferSize, VARIANT::from(bits.saturating_mul(2))),
                (&CODECAPI_AVLowLatencyMode, VARIANT::from(true)),
            ] {
                if let Err(e) = codec.SetValue(setting, &value) {
                    tracing::debug!("The encoder doesn't take {setting:?}: {e}");
                }
            }

            let output = this.mf.video_type(&MFVideoFormat_H264, size, fps)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
            output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            transform.SetOutputType(this.streams.1, &output, 0)?;
            transform.SetInputType(this.streams.0, &input, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            this.read_header();
            Ok(this)
        }
    }

    fn read_header(&mut self) {
        let (mut bytes, mut len) = (std::ptr::null_mut(), 0);
        unsafe {
            let Ok(kind) = self.transform.GetOutputCurrentType(self.streams.1) else {
                return;
            };
            if kind.GetAllocatedBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut bytes, &mut len).is_ok() {
                self.header = std::slice::from_raw_parts(bytes, len as usize).to_vec();
                CoTaskMemFree(Some(bytes as _));
            }
        }
    }

    /// Handles what the encoder has to say until `enough`.
    #[allow(non_upper_case_globals)] // Windows' names.
    fn listen(&mut self, enough: impl Fn(&Self) -> bool) -> Result<()> {
        let began = Instant::now();
        loop {
            match unsafe { self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
                Ok(event) => {
                    unsafe { event.GetStatus()? }.ok()?;
                    match MF_EVENT_TYPE(unsafe { event.GetType()? } as i32) {
                        METransformNeedInput => self.wanted += 1,
                        METransformHaveOutput => self.take_output()?,
                        METransformDrainComplete => self.drained = true,
                        _ => {}
                    }
                }
                Err(e) if e.code() != MF_E_NO_EVENTS_AVAILABLE => return Err(e),
                Err(_) if enough(self) => return Ok(()),
                Err(_) if began.elapsed() > STUCK => {
                    return Err(Error::new(E_FAIL, "the encoder doesn't answer"));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(1)),
            }
        }
    }

    fn take_output(&mut self) -> Result<()> {
        unsafe {
            let info = self.transform.GetOutputStreamInfo(self.streams.1)?;
            let mut sample = None;
            if info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 == 0 {
                let mut buffer = None;
                (self.mf.create_sample)(&mut sample).ok()?;
                (self.mf.create_buffer)(info.cbSize, &mut buffer).ok()?;
                if let Some(sample) = &sample {
                    sample.AddBuffer(buffer.as_ref())?;
                }
            }
            let mut out = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: self.streams.1,
                pSample: ManuallyDrop::new(sample),
                ..Default::default()
            }];
            let mut status = 0;
            let result = self.transform.ProcessOutput(0, &mut out, &mut status);
            let [out] = out;
            let sample = ManuallyDrop::into_inner(out.pSample);
            drop(ManuallyDrop::into_inner(out.pEvents));
            match result {
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    let kind = self.transform.GetOutputAvailableType(self.streams.1, 0)?;
                    self.transform.SetOutputType(self.streams.1, &kind, 0)?;
                    self.read_header();
                    return Ok(());
                }
                result => result?,
            }
            let sample = sample.ok_or_else(Error::empty)?;
            let time = sample.GetSampleTime()?;
            if time <= self.last_time {
                return Err(Error::new(E_FAIL, "the encoder changes the order of the frames"));
            }
            self.last_time = time;
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut len))?;
            let h264 = std::slice::from_raw_parts(data, len as usize);
            let mut frame = std::mem::take(&mut self.header);
            if has_settings(h264) {
                frame.clear();
            }
            frame.extend_from_slice(h264);
            let _ = buffer.Unlock();
            self.ready.push_back(frame);
        }
        Ok(())
    }

    /// An unused picture, once the encoder has room for one.
    fn picture(&mut self) -> Result<IMFSample> {
        let began = Instant::now();
        loop {
            self.listen(|this| this.wanted > 0)?;
            match unsafe { self.pictures.AllocateSample() } {
                Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY && began.elapsed() < STUCK => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                picture => return picture,
            }
        }
    }

    fn encode(&mut self, picture: &IMFSample, number: u64, fps: u32) -> Result<()> {
        let at = |n: u64| (n * 10_000_000 / u64::from(fps)) as i64;
        unsafe {
            picture.SetSampleTime(at(number))?;
            picture.SetSampleDuration(at(number + 1) - at(number))?;
            // Some encoders take a buffer without a length for an empty one.
            let buffer = picture.GetBufferByIndex(0)?;
            buffer.SetCurrentLength(buffer.GetMaxLength()?)?;
            self.transform.ProcessInput(self.streams.0, picture, 0)?;
        }
        self.wanted -= 1;
        self.listen(|_| true)
    }

    /// Gets the last frames out.
    fn finish(&mut self) -> Result<()> {
        unsafe {
            self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
            self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        }
        self.listen(|this| this.drained)
    }
}

/// A picture on the graphics card.
struct Held {
    texture: ID3D11Texture2D,
    size: Size,
    /// Windows doesn't draw on the texture again before this is closed.
    frame: Option<Direct3D11CaptureFrame>,
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(frame) = &self.frame {
            let _ = frame.Close();
        }
    }
}

/// A texture on the card, black to begin with.
fn card_texture(device: &ID3D11Device, (width, height): Size) -> Result<ID3D11Texture2D> {
    let black = vec![0u32; width as usize * height as usize];
    let pixels = D3D11_SUBRESOURCE_DATA {
        pSysMem: black.as_ptr().cast(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    };
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { staging_texture(device, width, height)?.GetDesc(&mut desc) };
    desc.Usage = D3D11_USAGE_DEFAULT;
    desc.CPUAccessFlags = 0;
    desc.BindFlags = (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32;
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, Some(&pixels), Some(&mut texture))? };
    texture.ok_or_else(Error::empty)
}

/// A part of a picture on its way from the graphics card.
struct Coming {
    texture: ID3D11Texture2D,
    area: Area,
    screen_height: u32,
}

/// Windows Graphics Capture of one window or display, encoded where the frames are.
pub struct GpuCapture {
    // Dropped in this order: whatever uses the device goes before it.
    held: Held,
    /// `held` with the webcam on it, as of the last frame.
    drawn: Option<Held>,
    glimpse: Option<Coming>,
    converter: Converter,
    encoder: H264Encoder,
    wgc: WgcPipeline,
    target: CaptureTarget,
    /// Even size of the source at the start, which the video was made for.
    started: Size,
    video: Size,
    fps: u32,
    number: u64,
    pace: Pace,
    source_size: SourceSize,
    overlay: Overlay,
    timing: Option<CaptureTiming>,
}

// SAFETY: As for `WgcCapture`. Media Foundation's objects are free-threaded too.
unsafe impl Send for GpuCapture {}

impl GpuCapture {
    /// An error says why frames have to go through normal memory instead.
    pub fn open(
        target: CaptureTarget,
        fps: u32,
        encoder: EncoderKind,
        resolution: ResolutionPreset,
        bitrate_kbps: u32,
        webcam: Arc<Webcam>,
    ) -> std::result::Result<Self, String> {
        if encoder != EncoderKind::Nvenc {
            return Err("only done with NVENC".into());
        }
        if BROKEN.load(Ordering::Relaxed) {
            return Err("it failed before".into());
        }
        ensure_mta();
        Self::start(target, fps.clamp(15, 120), resolution, bitrate_kbps, webcam)
            .map_err(|e| e.to_string())
    }

    fn start(
        target: CaptureTarget,
        fps: u32,
        resolution: ResolutionPreset,
        bitrate_kbps: u32,
        webcam: Arc<Webcam>,
    ) -> Result<Self> {
        let wgc = WgcPipeline::open(target, true)?;
        let card = unsafe { wgc.device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()? };
        if card.VendorId != NVIDIA {
            return Err(Error::new(E_FAIL, "the screen isn't on an NVIDIA card"));
        }
        let size = wgc.item.Size()?;
        let started = even_dims(size.Width, size.Height);
        let video = video_size(started, resolution);
        let encoder = H264Encoder::new(&wgc.device, card.AdapterLuid, video, fps, bitrate_kbps)?;
        let held = Held { texture: card_texture(&wgc.device, started)?, size: started, frame: None };
        let converter =
            Converter::new(&wgc.device, &wgc.context, started, (video, started), fps)?;
        let source_size = SourceSize::default();
        source_size.set(started.0, started.1);
        Ok(Self {
            held,
            drawn: None,
            glimpse: None,
            converter,
            encoder,
            wgc,
            target,
            started,
            video,
            fps,
            number: 0,
            pace: Pace::new(fps),
            source_size,
            overlay: Overlay::new(webcam),
            timing: CaptureTiming::if_enabled(started.0, started.1, fps),
        })
    }

    pub fn source_size(&self) -> SourceSize {
        self.source_size.clone()
    }

    fn poll(&mut self) -> Result<()> {
        let Some(frame) = self.wgc.newest_frame(&self.source_size)? else {
            return Ok(());
        };
        let texture = frame_texture(&frame)?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        self.held = Held { texture, size: (desc.Width, desc.Height), frame: Some(frame) };
        Ok(())
    }

    /// Puts the webcam on a copy of the picture, if it's on.
    fn draw_webcam(&mut self) -> Result<()> {
        let size = self.held.size;
        let Some(webcam) = self.overlay.next((size.0 & !1, size.1 & !1)) else {
            self.drawn = None;
            return Ok(());
        };
        let drawn = match self.drawn.take().filter(|d| d.size == size) {
            Some(drawn) => drawn,
            None => Held { texture: card_texture(&self.wgc.device, size)?, size, frame: None },
        };
        let (left, top, width, height) = webcam.place;
        let (pixels, pitch) = webcam.pixels();
        let place = D3D11_BOX {
            left,
            top,
            front: 0,
            right: left + width,
            bottom: top + height,
            back: 1,
        };
        unsafe {
            self.wgc.context.CopyResource(&drawn.texture, &self.held.texture);
            self.wgc.context.UpdateSubresource(
                &drawn.texture,
                0,
                Some(&place),
                pixels.as_ptr().cast(),
                pitch as u32,
                0,
            );
        }
        self.drawn = Some(drawn);
        Ok(())
    }

    fn encode_next(&mut self, minimized: bool) -> Result<()> {
        let mut timing = self.timing.take();
        let sample = timed(&mut timing, "wait for encoder", 0, || self.encoder.picture())?;
        timed(&mut timing, "convert and encode", 0, || {
            // A minimized window has nothing real to show, so the last picture stays.
            if !minimized {
                if let Err(e) = self.poll() {
                    tracing::debug!("WGC frame skipped: {e}");
                }
            }
            self.draw_webcam()?;
            let picture = self.drawn.as_ref().unwrap_or(&self.held);
            if self.converter.source != picture.size {
                self.converter = Converter::new(
                    &self.wgc.device,
                    &self.wgc.context,
                    picture.size,
                    (self.video, self.started),
                    self.fps,
                )?;
            }
            unsafe {
                let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
                let mut raw = std::ptr::null_mut();
                buffer.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
                let texture = ID3D11Texture2D::from_raw(raw);
                self.converter.convert(&picture.texture, &texture, buffer.GetSubresourceIndex()?)?;
            }
            self.encoder.encode(&sample, self.number, self.fps)
        })?;
        self.number += 1;
        self.timing = timing;
        Ok(())
    }

    /// Takes the part that was copied by the call before, and copies the next one. Waiting for a copy
    /// instead could hold up the video while the game keeps the card busy.
    fn next_glimpse(&mut self, sign: Sign) -> Result<Option<Glimpse>> {
        let context = &self.wgc.context;
        let mut seen = None;
        if let Some(coming) = &self.glimpse {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let flags = D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32;
            let map = unsafe { context.Map(&coming.texture, 0, D3D11_MAP_READ, flags, Some(&mut mapped)) };
            match map {
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => return Ok(None),
                map => map?,
            }
            let (row, pitch) = (coming.area.width * 4, mapped.RowPitch as usize);
            let mut bgra = Vec::with_capacity(row * coming.area.height);
            for y in 0..coming.area.height {
                // SAFETY: The mapped texture has this many rows, each `pitch` bytes apart.
                let from = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(y * pitch), row) };
                bgra.extend_from_slice(from);
            }
            unsafe { context.Unmap(&coming.texture, 0) };
            let screen_height = coming.screen_height as usize;
            seen = Some(Glimpse { bgra, width: coming.area.width, screen_height });
        }
        let (width, height) = self.held.size;
        let area = sign.area((width as usize, height as usize));
        if area.width == 0 || area.height == 0 {
            self.glimpse = None;
            return Ok(seen);
        }
        let texture = match self.glimpse.take().filter(|c| c.area == area) {
            Some(coming) => coming.texture,
            None => staging_texture(&self.wgc.device, area.width as u32, area.height as u32)?,
        };
        let part = D3D11_BOX {
            left: area.x as u32,
            top: area.y as u32,
            front: 0,
            right: (area.x + area.width) as u32,
            bottom: (area.y + area.height) as u32,
            back: 1,
        };
        unsafe {
            context.CopySubresourceRegion(&texture, 0, 0, 0, 0, &self.held.texture, 0, Some(&part));
        }
        self.glimpse = Some(Coming { texture, area, screen_height: height });
        Ok(seen)
    }

    fn read_back(&self, picture: &Held) -> Result<Vec<u8>> {
        let (width, height) = picture.size;
        let (device, context) = (&self.wgc.device, &self.wgc.context);
        let staging = staging_texture(device, width, height)?;
        let (w, h) = (self.started.0 as usize, self.started.1 as usize);
        let mut bgra = vec![0; w * h * 4];
        unsafe {
            context.CopyResource(&staging, &picture.texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            let pixels = std::slice::from_raw_parts(mapped.pData.cast(), pitch * height as usize);
            let size = (width as usize, height as usize);
            crate::wgc::fit_bgra(pixels, pitch, size, &mut bgra, (w, h));
            context.Unmap(&staging, 0);
        }
        Ok(bgra)
    }
}

impl EncodedVideo for GpuCapture {
    fn size(&self) -> Size {
        self.started
    }

    fn fps(&self) -> u32 {
        self.fps
    }

    fn next_frame(&mut self) -> std::result::Result<Option<bool>, String> {
        let late = self.pace.wait();
        let Some(minimized) = self.target.is_minimized() else {
            return Ok(None);
        };
        match self.encode_next(minimized) {
            Ok(()) => Ok(Some(late)),
            // The driver restarted. That's not the encoder's fault, so the next capture may use it.
            Err(_) if self.wgc.is_lost() => Ok(None),
            Err(e) => {
                BROKEN.store(true, Ordering::Relaxed);
                Err(format!("Encoding on the graphics card failed: {e}"))
            }
        }
    }

    fn take_encoded(&mut self) -> Option<Vec<u8>> {
        self.encoder.ready.pop_front()
    }

    fn finish(&mut self) {
        if let Err(e) = self.encoder.finish() {
            tracing::warn!("The last frames were lost: {e}");
        }
    }

    fn screenshot(&mut self) -> Option<Vec<u8>> {
        self.held.frame.as_ref()?;
        let with_webcam = self.drawn.as_ref().filter(|_| self.overlay.in_screenshots);
        self.read_back(with_webcam.unwrap_or(&self.held))
            .inspect_err(|e| tracing::warn!("No picture for the screenshot: {e}"))
            .ok()
    }

    fn glimpse(&mut self, sign: Sign) -> Option<Glimpse> {
        self.held.frame.as_ref()?;
        self.next_glimpse(sign).unwrap_or_else(|e| {
            tracing::debug!("No picture to look for kills in: {e}");
            self.glimpse = None;
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sides(r: RECT) -> [i32; 4] {
        [r.left, r.top, r.right, r.bottom]
    }

    #[test]
    fn video_is_as_large_as_ffmpeg_would_make_it() {
        let native = ResolutionPreset::Native;
        assert_eq!(video_size((2560, 1440), native), (2560, 1440));
        assert_eq!(video_size((2560, 1440), ResolutionPreset::P1080), (1920, 1080));
        assert_eq!(video_size((3440, 1440), ResolutionPreset::P1080), (2580, 1080));
        assert_eq!(video_size((1280, 720), ResolutionPreset::P1080), (1280, 720), "never larger");
    }

    #[test]
    fn a_changed_shape_gets_bars_and_an_odd_pixel_is_dropped() {
        let started = (1920, 1080);
        let (from, to) = fit((1921, 1081), started, started);
        assert_eq!((sides(from), sides(to)), ([0, 0, 1920, 1080], [0, 0, 1920, 1080]));
        let (from, to) = fit((1080, 1080), (1280, 720), started);
        assert_eq!((sides(from), sides(to)), ([0, 0, 1080, 1080], [280, 0, 1000, 720]));
    }

    #[test]
    fn the_settings_are_found_in_h264() {
        assert!(has_settings(&[0, 0, 0, 1, 9, 16, 0, 0, 0, 1, 0x67, 100]));
        assert!(!has_settings(&[0, 0, 0, 1, 9, 16, 0, 0, 1, 0x65, 7]));
    }
}
