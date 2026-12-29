use crate::process_loopback;
use metal_core::models::AudioDeviceTarget;
use metal_core::traits::AudioBackend;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, EDataFlow, IAudioCaptureClient, IAudioClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    DEVICE_STATE_ACTIVE, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVE_FORMAT_PCM,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::{
    KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};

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

/// What one track records. Voice process IDs are 0 while no voice app is running.
#[derive(Debug, Clone)]
pub enum AudioSource {
    Speakers,
    /// Capture endpoint ID, or `None` for the Windows default input device.
    Microphone(Option<String>),
    /// One program, by the root of its process tree.
    App(u32),
    Voice(Arc<AtomicU32>),
    ExceptVoice(Arc<AtomicU32>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Endpoint {
    Speakers,
    Microphone(Option<String>),
    Only(u32),
    Except(u32),
}

impl AudioSource {
    /// What to have open right now. `None` is silence.
    fn endpoint(&self) -> Option<Endpoint> {
        match self {
            Self::Speakers => Some(Endpoint::Speakers),
            Self::Microphone(id) => Some(Endpoint::Microphone(id.clone())),
            Self::App(pid) => Some(Endpoint::Only(*pid)),
            Self::Voice(pid) => match pid.load(Ordering::Relaxed) {
                0 => None,
                pid => Some(Endpoint::Only(pid)),
            },
            Self::ExceptVoice(pid) => Some(match pid.load(Ordering::Relaxed) {
                0 => Endpoint::Speakers,
                pid => Endpoint::Except(pid),
            }),
        }
    }
}

/// One second (in 100ns units), so a brief stall doesn't lose audio.
const BUFFER_DURATION: i64 = 10_000_000;
/// Wait before reopening a stream that was lost or didn't open.
const RETRY_DELAY: Duration = Duration::from_secs(2);

/// Sample layout reported by a WASAPI device's shared mix format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SampleFormat {
    F32,
    I16,
    I24,
    I32,
}

impl SampleFormat {
    fn bytes_per_sample(self) -> usize {
        match self {
            Self::F32 | Self::I32 => 4,
            Self::I24 => 3,
            Self::I16 => 2,
        }
    }
}

unsafe fn detect_sample_format(mix: *const WAVEFORMATEX) -> SampleFormat {
    let tag = u32::from((*mix).wFormatTag);
    let bits = (*mix).wBitsPerSample;
    if tag == WAVE_FORMAT_IEEE_FLOAT {
        return SampleFormat::F32;
    }
    if tag == WAVE_FORMAT_PCM {
        return match bits {
            16 => SampleFormat::I16,
            24 => SampleFormat::I24,
            32 => SampleFormat::I32,
            _ => SampleFormat::F32,
        };
    }
    if tag == WAVE_FORMAT_EXTENSIBLE {
        let ext = &*(mix.cast::<WAVEFORMATEXTENSIBLE>());
        let sub = std::ptr::addr_of!(ext.SubFormat).read_unaligned();
        if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
            return SampleFormat::F32;
        }
        return match bits {
            16 => SampleFormat::I16,
            24 => SampleFormat::I24,
            32 => SampleFormat::I32,
            _ => SampleFormat::F32,
        };
    }
    SampleFormat::F32
}

/// Decodes raw interleaved WASAPI capture bytes into stereo `f32` samples, sanitizing non-finite
/// values so a misbehaving audio driver can never poison downstream filters.
fn decode_to_stereo_f32(
    raw: &[u8],
    frames: usize,
    src_ch: usize,
    fmt: SampleFormat,
    out: &mut Vec<f32>,
) {
    let ch = src_ch.max(1);
    let sample_bytes = fmt.bytes_per_sample();
    let frame_bytes = ch.saturating_mul(sample_bytes);
    if frame_bytes == 0 || frames == 0 {
        return;
    }
    let avail_frames = (raw.len() / frame_bytes).min(frames);
    out.reserve(avail_frames * 2);

    let read_sample = |bytes: &[u8]| -> f32 {
        match fmt {
            SampleFormat::F32 => {
                let s = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                if s.is_finite() { s } else { 0.0 }
            }
            SampleFormat::I16 => {
                f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32_768.0
            }
            SampleFormat::I24 => {
                // Sign-extend 24-bit little-endian two's complement into i32.
                let signed = i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) >> 8;
                signed as f32 / 8_388_608.0
            }
            SampleFormat::I32 => {
                i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32
                    / 2_147_483_648.0
            }
        }
    };

    for frame in raw[..avail_frames * frame_bytes].chunks_exact(frame_bytes) {
        let left = read_sample(&frame[..sample_bytes]);
        let right = if ch > 1 {
            read_sample(&frame[sample_bytes..sample_bytes * 2])
        } else {
            left
        };
        out.push(left);
        out.push(right);
    }
}

struct WasapiStream {
    endpoint: Endpoint,
    /// Which device was the default one, if that's what was opened.
    default_device: Option<String>,
    _client: IAudioClient,
    capture: IAudioCaptureClient,
    src_channels: u16,
    src_rate: u32,
    src_format: SampleFormat,
    resampler: Option<Resampler>,
}

impl WasapiStream {
    fn open(endpoint: Endpoint, target_rate: u32) -> windows::core::Result<Self> {
        let (client, src_channels, src_rate, src_format) = match &endpoint {
            Endpoint::Speakers => open_default_device(eRender, AUDCLNT_STREAMFLAGS_LOOPBACK)?,
            Endpoint::Microphone(device_id) => open_microphone(device_id.as_deref())?,
            Endpoint::Only(pid) | Endpoint::Except(pid) => {
                let exclude = matches!(endpoint, Endpoint::Except(_));
                let client = process_loopback::open(*pid, exclude, target_rate, BUFFER_DURATION)?;
                (client, 2, target_rate, SampleFormat::F32)
            }
        };
        unsafe {
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self {
                default_device: default_device(&endpoint),
                endpoint,
                _client: client,
                capture,
                src_channels,
                src_rate,
                src_format,
                resampler: (src_rate != target_rate)
                    .then(|| Resampler::new(src_rate, target_rate)),
            })
        }
    }
}

/// ID of the device that `endpoint` stands for right now, if that's Windows' default one.
fn default_device(endpoint: &Endpoint) -> Option<String> {
    let flow = match endpoint {
        Endpoint::Speakers => eRender,
        Endpoint::Microphone(id) if id.as_deref().is_none_or(|id| id.trim().is_empty()) => eCapture,
        _ => return None,
    };
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        device_id(&enumerator.GetDefaultAudioEndpoint(flow, eConsole).ok()?)
    }
}

unsafe fn activate_device(
    device: &IMMDevice,
    flags: u32,
) -> windows::core::Result<(IAudioClient, u16, u32, SampleFormat)> {
    let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
    let mix_ptr = client.GetMixFormat()?;
    let channels = (*mix_ptr).nChannels.max(1);
    let rate = (*mix_ptr).nSamplesPerSec.max(8000);
    let format = detect_sample_format(mix_ptr);
    let opened =
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_DURATION, 0, mix_ptr, None);
    CoTaskMemFree(Some(mix_ptr.cast()));
    opened?;
    Ok((client, channels, rate, format))
}

/// Opens the default device. Returns its channel count, sample rate, and sample format too.
fn open_default_device(
    flow: EDataFlow,
    flags: u32,
) -> windows::core::Result<(IAudioClient, u16, u32, SampleFormat)> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(flow, eConsole)?;
        activate_device(&device, flags)
    }
}

/// Opens either a specific active capture endpoint by ID or the Windows default microphone.
fn open_microphone(
    device_id: Option<&str>,
) -> windows::core::Result<(IAudioClient, u16, u32, SampleFormat)> {
    let Some(id) = device_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return open_default_device(eCapture, 0);
    };
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let wide = HSTRING::from(id);
        let device = enumerator.GetDevice(&wide)?;
        if device.GetState()? != DEVICE_STATE_ACTIVE {
            return Err(windows::core::Error::new(
                AUDCLNT_E_DEVICE_INVALIDATED,
                "Selected microphone is not active",
            ));
        }
        activate_device(&device, 0)
    }
}

/// Keeps COM's multi-threaded apartment alive for the rest of the process.
///
/// Letting the process MTA count drop to zero on `CoUninitialize` unloads WinRT/COM DLLs
/// (`GraphicsCapture.dll`, `MMDevApi.dll`) while their background worker threads and
/// `windows-core`'s static WinRT factory cache still point into them, causing `0xc0000005`.
pub(crate) fn ensure_mta() {
    static MTA: Once = Once::new();
    MTA.call_once(|| {
        let _ = unsafe { CoIncrementMTAUsage() };
    });
}

pub(crate) struct ComGuard(bool);

impl ComGuard {
    pub(crate) fn new() -> Self {
        ensure_mta();
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() })
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Records one audio track. Opens on first use and follows its source as the voice app starts and
/// quits. Silence stands in whenever there's nothing to record, so the track never falls behind.
pub struct WasapiAudioCapture {
    source: AudioSource,
    target_rate: u32,
    pacer: AudioPacer,
    started: Option<Instant>,
    stream: Option<WasapiStream>,
    wanted: Option<Endpoint>,
    retry_at: Option<Instant>,
    /// When to look next whether the default device is still the same.
    check_at: Option<Instant>,
    // Last, so that COM outlives the stream.
    com: Option<ComGuard>,
}

// SAFETY: COM and the stream are set up by the first read, and a session reads and drops each
// source on one thread.
unsafe impl Send for WasapiAudioCapture {}

impl WasapiAudioCapture {
    pub fn new(source: AudioSource, sample_rate: u32) -> Self {
        Self {
            source,
            target_rate: sample_rate,
            pacer: AudioPacer::new(sample_rate),
            started: None,
            stream: None,
            wanted: None,
            retry_at: None,
            check_at: None,
            com: None,
        }
    }

    /// Whether the user has switched to other speakers or another microphone. Windows leaves an
    /// open stream on the old device, which only gives silence from then on.
    fn default_device_changed(&mut self) -> bool {
        let Some(opened) = self.stream.as_ref().filter(|s| s.default_device.is_some()) else {
            return false;
        };
        if self.check_at.is_some_and(|at| Instant::now() < at) {
            return false;
        }
        self.check_at = Some(Instant::now() + RETRY_DELAY);
        let now = default_device(&opened.endpoint);
        now.is_some() && now != opened.default_device
    }

    /// Switches streams when the source has changed, and reopens one that was lost.
    fn follow_source(&mut self) {
        let wanted = self.source.endpoint();
        if wanted != self.wanted {
            self.wanted = wanted.clone();
            self.retry_at = None;
        }
        let Some(endpoint) = wanted else {
            self.stream = None;
            return;
        };
        let moved = self.default_device_changed();
        let current = self.stream.as_ref().map(|s| &s.endpoint);
        if (current == Some(&endpoint) && !moved) || self.retry_at.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let first_try = self.retry_at.is_none();
        self.retry_at = Some(Instant::now() + RETRY_DELAY);
        let fallback_speakers = matches!(endpoint, Endpoint::Except(_)) && current.is_none();
        let opened = WasapiStream::open(endpoint.clone(), self.target_rate).or_else(|e| {
            if first_try {
                tracing::warn!("Couldn't record {endpoint:?}: {}", e.message());
            }
            if fallback_speakers {
                // Better to have the voice in the game track than to have no sound at all.
                WasapiStream::open(Endpoint::Speakers, self.target_rate)
            } else {
                Err(e)
            }
        });
        if let Ok(new) = opened {
            // The new stream is already running, so nothing is lost in between.
            self.drain_packets();
            tracing::info!(
                "Recording sound from {:?} ({}ch, {} Hz, {:?})",
                new.endpoint,
                new.src_channels,
                new.src_rate,
                new.src_format
            );
            self.stream = Some(new);
        }
    }
}

impl AudioBackend for WasapiAudioCapture {
    fn sample_rate(&self) -> u32 {
        self.target_rate
    }

    fn channels(&self) -> u16 {
        2
    }

    fn read_samples_f32(&mut self, out: &mut Vec<f32>) -> usize {
        self.com.get_or_insert_with(ComGuard::new);
        let started = *self.started.get_or_insert_with(Instant::now);
        out.clear();
        while out.is_empty() {
            self.follow_source();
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
                    let byte_len =
                        frames_avail as usize * src_ch * stream.src_format.bytes_per_sample();
                    let raw = std::slice::from_raw_parts(data_ptr, byte_len);
                    decode_to_stereo_f32(
                        raw,
                        frames_avail as usize,
                        src_ch,
                        stream.src_format,
                        &mut captured,
                    );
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
            // A device was unplugged, for example. The pacer fills in silence until it reopens.
            self.stream = None;
        }
    }
}

fn device_id(device: &IMMDevice) -> Option<String> {
    unsafe {
        let raw = device.GetId().ok()?;
        let id = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        id.filter(|s| !s.is_empty())
    }
}

fn device_friendly_name(device: &IMMDevice) -> Option<String> {
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        // `windows_core::PROPVARIANT` calls `PropVariantClear` on drop.
        let prop = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let name = prop.to_string();
        let trimmed = name.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }
}

/// Enumerates all active WASAPI capture (microphone) endpoints, with the default device first.
pub fn enumerate_microphones() -> Vec<AudioDeviceTarget> {
    ensure_mta();
    let mut out = Vec::new();
    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return out;
        };
        let default_id = enumerator
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .ok()
            .and_then(|d| device_id(&d));
        let Ok(collection) = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) else {
            return out;
        };
        let count = collection.GetCount().unwrap_or(0);
        for idx in 0..count {
            let Ok(device) = collection.Item(idx) else {
                continue;
            };
            let Some(id) = device_id(&device) else {
                continue;
            };
            let name = device_friendly_name(&device).unwrap_or_else(|| id.clone());
            let is_default = default_id.as_deref() == Some(id.as_str());
            out.push(AudioDeviceTarget {
                id,
                name,
                is_default,
            });
        }
    }
    out.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// Enumerates active WASAPI render (game audio) and capture (microphone) endpoint counts.
pub fn enumerate_wasapi_endpoint_counts() -> (u32, u32) {
    ensure_mta();
    unsafe {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Media::KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM;

    #[test]
    fn opening_missing_microphone_id_returns_error() {
        let _com = ComGuard::new();
        assert!(open_microphone(Some("{0.0.1.00000000}.{00000000-0000-0000-0000-000000000000}")).is_err());
    }

    #[test]
    fn decode_to_stereo_f32_handles_f32_i16_i24_i32_mono_and_nan() {
        let mut out = Vec::new();
        // F32 mono with NaN/Inf sanitized to 0.0 and duplicated to stereo.
        let f32_bytes: Vec<u8> = [0.5_f32, f32::NAN, f32::INFINITY]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        decode_to_stereo_f32(&f32_bytes, 3, 1, SampleFormat::F32, &mut out);
        assert_eq!(out, vec![0.5, 0.5, 0.0, 0.0, 0.0, 0.0]);

        // I16 stereo
        out.clear();
        let i16_bytes: Vec<u8> = [16_384_i16, -16_384_i16]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect();
        decode_to_stereo_f32(&i16_bytes, 1, 2, SampleFormat::I16, &mut out);
        assert!((out[0] - 0.5).abs() < 1e-4);
        assert!((out[1] + 0.5).abs() < 1e-4);

        // I24 mono (+0.5 and -0.5 in 24-bit signed little-endian)
        out.clear();
        let i24_bytes: [u8; 6] = [0x00, 0x00, 0x40, 0x00, 0x00, 0xC0];
        decode_to_stereo_f32(&i24_bytes, 2, 1, SampleFormat::I24, &mut out);
        assert!((out[0] - 0.5).abs() < 1e-5);
        assert!((out[1] - 0.5).abs() < 1e-5);
        assert!((out[2] + 0.5).abs() < 1e-5);
        assert!((out[3] + 0.5).abs() < 1e-5);

        // I32 stereo
        out.clear();
        let i32_bytes: Vec<u8> = [1_073_741_824_i32, -1_073_741_824_i32]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect();
        decode_to_stereo_f32(&i32_bytes, 1, 2, SampleFormat::I32, &mut out);
        assert!((out[0] - 0.5).abs() < 1e-5);
        assert!((out[1] + 0.5).abs() < 1e-5);
    }

    #[test]
    fn detect_sample_format_distinguishes_pcm_float_and_extensible() {
        let pcm16 = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            wBitsPerSample: 16,
            ..Default::default()
        };
        assert_eq!(unsafe { detect_sample_format(&pcm16) }, SampleFormat::I16);

        let ieee = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            wBitsPerSample: 32,
            ..Default::default()
        };
        assert_eq!(unsafe { detect_sample_format(&ieee) }, SampleFormat::F32);

        let ext_pcm24 = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                wBitsPerSample: 24,
                ..Default::default()
            },
            SubFormat: KSDATAFORMAT_SUBTYPE_PCM,
            ..Default::default()
        };
        assert_eq!(
            unsafe { detect_sample_format(&ext_pcm24.Format) },
            SampleFormat::I24
        );

        let ext_float = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                wBitsPerSample: 32,
                ..Default::default()
            },
            SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            ..Default::default()
        };
        assert_eq!(
            unsafe { detect_sample_format(&ext_float.Format) },
            SampleFormat::F32
        );
    }
}
