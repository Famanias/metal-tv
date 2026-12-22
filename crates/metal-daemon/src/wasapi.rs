use metal_core::traits::AudioBackend;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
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

/// Turns bursts of captured stereo audio into a steady stream that keeps wall-clock time.
///
/// Packets rarely line up with reads. Anything extra waits here for the next read instead of
/// being thrown away, and silence is added only once the source has really gone quiet.
///
/// A sound device's clock also runs slightly fast or slow. Over hours that would build up a delay
/// or run the queue dry, so single frames are dropped or repeated to hold the queue steady.
#[derive(Debug)]
pub struct AudioPacer {
    rate: u32,
    pending: VecDeque<f32>,
    flowing: bool,
    frames_out: u64,
    /// Fewest frames left waiting after any read in the current window.
    low_water: usize,
    window_start: u64,
    /// Frames still to drop (positive) or repeat (negative), one per read.
    correction: i64,
}

impl AudioPacer {
    /// Audio held back when sound starts, to absorb packet jitter.
    const CUSHION_MS: usize = 10;
    /// Longest gap (system sleep, debugger) that's filled in rather than skipped.
    const MAX_CATCH_UP_SECS: u64 = 5;
    /// Drift is corrected only outside this range, so a steady device plays back untouched. The
    /// lower end leaves room for one late packet, which is usually 10 ms.
    const LOW_WATER_MS: std::ops::RangeInclusive<usize> = 8..=30;
    const TARGET_MS: usize = 15;

    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            pending: VecDeque::new(),
            flowing: false,
            frames_out: 0,
            low_water: usize::MAX,
            window_start: 0,
            correction: 0,
        }
    }

    fn frames(&self, ms: usize) -> usize {
        self.rate as usize * ms / 1000
    }

    pub fn push(&mut self, stereo: &[f32]) {
        self.pending.extend(stereo);
    }

    /// How much audio is waiting, i.e. how far the sound is behind.
    pub fn backlog(&self) -> Duration {
        Duration::from_secs_f64(self.pending.len() as f64 / 2.0 / f64::from(self.rate))
    }

    /// Appends every frame due by `elapsed` since the stream began.
    pub fn pull(&mut self, elapsed: Duration, out: &mut Vec<f32>) {
        let due = (elapsed.as_secs_f64() * f64::from(self.rate)) as u64;
        let mut frames = due.saturating_sub(self.frames_out);
        if frames > Self::MAX_CATCH_UP_SECS * u64::from(self.rate) {
            frames = u64::from(self.rate) / 50;
            self.pending.clear();
            self.frames_out = due - frames;
        }
        self.frames_out += frames;

        let want = frames as usize * 2;
        if !self.flowing && self.pending.len() >= want + self.frames(Self::CUSHION_MS) * 2 {
            self.flowing = true;
            self.restart_window();
        }
        if self.flowing && want >= 2 {
            self.correct_drift();
        }
        let take = if self.flowing { want.min(self.pending.len()) } else { 0 };
        out.extend(self.pending.drain(..take));
        if take < want {
            out.resize(out.len() + want - take, 0.0);
            self.flowing = false;
        }
        self.measure_drift();
    }

    fn restart_window(&mut self) {
        self.low_water = usize::MAX;
        self.window_start = self.frames_out;
        self.correction = 0;
    }

    /// Drops or repeats one frame, too little to hear.
    fn correct_drift(&mut self) {
        if self.correction > 0 && self.pending.len() >= 2 {
            self.pending.drain(..2);
            self.correction -= 1;
        } else if self.correction < 0 && self.pending.len() >= 2 {
            let (l, r) = (self.pending[0], self.pending[1]);
            self.pending.push_front(r);
            self.pending.push_front(l);
            self.correction += 1;
        }
    }

    /// Once a second, compares the emptiest the queue got with where it should be. A correction
    /// runs to its target before the next measurement, or it would stop at the edge of the range.
    fn measure_drift(&mut self) {
        if !self.flowing {
            return;
        }
        if self.correction != 0 {
            self.low_water = usize::MAX;
            self.window_start = self.frames_out;
            return;
        }
        self.low_water = self.low_water.min(self.pending.len() / 2);
        if self.frames_out - self.window_start < u64::from(self.rate) {
            return;
        }
        let (min, max) = (
            self.frames(*Self::LOW_WATER_MS.start()),
            self.frames(*Self::LOW_WATER_MS.end()),
        );
        let low = self.low_water;
        self.restart_window();
        if low < min || low > max {
            self.correction = low as i64 - self.frames(Self::TARGET_MS) as i64;
        }
    }
}

/// Linear resampler that carries its position across packets.
#[derive(Debug)]
struct Resampler {
    step: f64,
    pos: f64,
    input: Vec<f32>,
}

impl Resampler {
    fn new(from: u32, to: u32) -> Self {
        Self {
            step: f64::from(from) / f64::from(to),
            pos: 0.0,
            input: Vec::new(),
        }
    }

    fn process(&mut self, stereo: &[f32], out: &mut Vec<f32>) {
        self.input.extend_from_slice(stereo);
        let frames = self.input.len() / 2;
        while (self.pos as usize) + 1 < frames {
            let i = self.pos as usize;
            let t = (self.pos - i as f64) as f32;
            for ch in 0..2 {
                let (a, b) = (self.input[i * 2 + ch], self.input[i * 2 + 2 + ch]);
                out.push(a + (b - a) * t);
            }
            self.pos += self.step;
        }
        let used = (self.pos as usize).min(frames);
        self.input.drain(..used * 2);
        self.pos -= used as f64;
    }
}

struct WasapiStream {
    _client: IAudioClient,
    capture: IAudioCaptureClient,
    src_channels: u16,
    resampler: Option<Resampler>,
}

/// Real WASAPI dual-track audio capture (system render loopback for Game Audio +
/// capture endpoint for Microphone) with automatic silence pacing when no packets
/// arrive or if a USB device disconnects, preventing A/V drift.
pub struct WasapiAudioCapture {
    target_rate: u32,
    channels: u16,
    pacer: AudioPacer,
    started: Option<Instant>,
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
        let stream = Self::try_init_wasapi(mode, sample_rate).ok();
        Self {
            target_rate: sample_rate,
            channels,
            pacer: AudioPacer::new(sample_rate),
            started: None,
            stream,
            com_initialized,
        }
    }

    pub fn is_hardware_active(&self) -> bool {
        self.stream.is_some()
    }

    fn try_init_wasapi(mode: WasapiMode, target_rate: u32) -> windows::core::Result<WasapiStream> {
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
            // One second (in 100ns units), so a brief stall doesn't lose audio.
            let hns_buffer_duration = 10_000_000i64;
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
                resampler: (src_rate != target_rate)
                    .then(|| Resampler::new(src_rate, target_rate)),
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
        let started = *self.started.get_or_insert_with(Instant::now);
        out.clear();
        while out.is_empty() {
            std::thread::sleep(Duration::from_millis(20));
            self.drain_packets();
            self.pacer.pull(started.elapsed(), out);
        }
        out.len()
    }
}

impl WasapiAudioCapture {
    /// Moves everything the device has captured into the pacer.
    fn drain_packets(&mut self) {
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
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
                    let samples = std::slice::from_raw_parts(
                        data_ptr.cast::<f32>(),
                        frames_avail as usize * src_ch,
                    );
                    for frame in samples.chunks_exact(src_ch) {
                        captured.push(frame[0]);
                        captured.push(if src_ch > 1 { frame[1] } else { frame[0] });
                    }
                }
                let _ = stream.capture.ReleaseBuffer(frames_avail);
            }
        }
        match stream.resampler.as_mut() {
            Some(resampler) => {
                let mut converted = Vec::new();
                resampler.process(&captured, &mut converted);
                self.pacer.push(&converted);
            }
            None => self.pacer.push(&captured),
        }
        if disconnected {
            // Survive a USB disconnect: the pacer carries on with silence.
            self.stream = None;
        }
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
