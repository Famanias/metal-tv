use metal_core::traits::AudioBackend;
use std::time::Duration;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WasapiMode {
    LoopbackRender,
    MicrophoneCapture,
}

struct WasapiStream {
    _client: IAudioClient,
    capture: IAudioCaptureClient,
    src_channels: u16,
    src_rate: u32,
}

/// Real WASAPI dual-track audio capture (system render loopback for Game Audio +
/// capture endpoint for Microphone) with automatic silence pacing when no packets
/// arrive or if a USB device disconnects, preventing A/V drift.
pub struct WasapiAudioCapture {
    target_rate: u32,
    channels: u16,
    chunk_frames: usize,
    stream: Option<WasapiStream>,
    com_initialized: bool,
}

pub type PacedSilenceAudio = WasapiAudioCapture;

// SAFETY: WASAPI COM interfaces are created in MTA (`COINIT_MULTITHREADED`) and owned exclusively by the audio thread.
unsafe impl Send for WasapiAudioCapture {}

impl WasapiAudioCapture {
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        Self::open(WasapiMode::LoopbackRender, sample_rate, channels)
    }

    pub fn new_loopback(sample_rate: u32) -> Self {
        Self::open(WasapiMode::LoopbackRender, sample_rate, 2)
    }

    pub fn new_microphone(sample_rate: u32) -> Self {
        Self::open(WasapiMode::MicrophoneCapture, sample_rate, 2)
    }

    pub fn open(mode: WasapiMode, sample_rate: u32, channels: u16) -> Self {
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let stream = Self::try_init_wasapi(mode).ok();
        Self {
            target_rate: sample_rate,
            channels,
            chunk_frames: (sample_rate / 50) as usize, // 20ms chunks
            stream,
            com_initialized,
        }
    }

    pub fn is_hardware_active(&self) -> bool {
        self.stream.is_some()
    }

    fn try_init_wasapi(mode: WasapiMode) -> windows::core::Result<WasapiStream> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let data_flow = match mode {
                WasapiMode::LoopbackRender => eRender,
                WasapiMode::MicrophoneCapture => eCapture,
            };
            let device = enumerator.GetDefaultAudioEndpoint(data_flow, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let mix_ptr = client.GetMixFormat()?;
            let src_channels = (*mix_ptr).nChannels.max(1);
            let src_rate = (*mix_ptr).nSamplesPerSec.max(8000);

            let flags = match mode {
                WasapiMode::LoopbackRender => AUDCLNT_STREAMFLAGS_LOOPBACK,
                WasapiMode::MicrophoneCapture => 0,
            };
            // 100ms buffer duration in 100ns units
            let hns_buffer_duration = 1_000_000i64;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                hns_buffer_duration,
                0,
                mix_ptr,
                None,
            )?;
            CoTaskMemFree(Some(mix_ptr.cast()));

            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;

            Ok(WasapiStream {
                _client: client,
                capture,
                src_channels,
                src_rate,
            })
        }
    }
}

impl Drop for WasapiAudioCapture {
    fn drop(&mut self) {
        self.stream = None;
        if self.com_initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

impl AudioBackend for WasapiAudioCapture {
    fn sample_rate(&self) -> u32 {
        self.target_rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn read_samples_f32(&mut self, out: &mut Vec<f32>) -> usize {
        std::thread::sleep(Duration::from_millis(20));
        let target_samples = self.chunk_frames * self.channels as usize;
        out.clear();

        if let Some(ref stream) = self.stream {
            let mut captured = Vec::new();
            let mut disconnected = false;
            unsafe {
                loop {
                    let Ok(pkt_len) = stream.capture.GetNextPacketSize() else {
                        disconnected = true;
                        break;
                    };
                    if pkt_len == 0 {
                        break;
                    }
                    let mut data_ptr = std::ptr::null_mut();
                    let mut frames_avail = 0u32;
                    let mut flags = 0u32;
                    if stream
                        .capture
                        .GetBuffer(&mut data_ptr, &mut frames_avail, &mut flags, None, None)
                        .is_err()
                    {
                        disconnected = true;
                        break;
                    }
                    let silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                    let src_ch = stream.src_channels as usize;
                    if silent || data_ptr.is_null() {
                        captured.resize(captured.len() + frames_avail as usize * 2, 0.0);
                    } else {
                        let f32_slice = std::slice::from_raw_parts(
                            data_ptr.cast::<f32>(),
                            frames_avail as usize * src_ch,
                        );
                        for frame in f32_slice.chunks_exact(src_ch) {
                            let l = frame[0];
                            let r = if src_ch > 1 { frame[1] } else { l };
                            captured.push(l);
                            captured.push(r);
                        }
                    }
                    let _ = stream.capture.ReleaseBuffer(frames_avail);
                }
            }
            if disconnected {
                // Survive USB disconnect cleanly by falling back to silence pacing
                self.stream = None;
            } else if !captured.is_empty() {
                // Simple linear resample if src_rate != target_rate
                if stream.src_rate != self.target_rate && captured.len() >= 4 {
                    let src_frames = captured.len() / 2;
                    let ratio = stream.src_rate as f64 / self.target_rate as f64;
                    let dst_frames = ((src_frames as f64) / ratio).round() as usize;
                    for i in 0..dst_frames.min(self.chunk_frames) {
                        let pos = (i as f64 * ratio).min((src_frames - 1) as f64);
                        let idx = (pos as usize) * 2;
                        out.push(captured[idx]);
                        out.push(captured[idx + 1]);
                    }
                } else {
                    out.extend_from_slice(&captured[..captured.len().min(target_samples)]);
                }
            }
        }

        // Pad any remainder with silence to keep exact 20ms CFR audio cadence
        if out.len() < target_samples {
            out.resize(target_samples, 0.0);
        }
        out.len()
    }
}

/// Enumerates active WASAPI render (game audio) and capture (microphone) endpoint counts.
pub fn enumerate_wasapi_endpoint_counts() -> (u32, u32) {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    let res = unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .ok()
            .map(|en| {
                let r = en
                    .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                    .and_then(|c| c.GetCount())
                    .unwrap_or(0);
                let c = en
                    .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
                    .and_then(|c| c.GetCount())
                    .unwrap_or(0);
                (r, c)
            })
            .unwrap_or((0, 0))
    };
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    res
}
