//! Live microphone input test with playback for Settings > Audio Tracks.
//!
//! Captures from the selected WASAPI microphone in shared mode into a short in-memory buffer
//! (capped at 15 seconds), drives a live dB meter while recording, and plays the recording back
//! through Windows' default audio output via `cpal` once stopped. Nothing is written to disk,
//! logged, or sent, and the buffer is wiped when switching devices or leaving Audio Tracks.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use metal_core::voice_match::{Lesson, Teacher, VoicePrint};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED,
    AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    WAVE_FORMAT_PCM,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::{
    KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    CLSCTX_ALL, COINIT_MULTITHREADED,
};

/// Minimum dB level shown on the microphone test meter.
pub const FLOOR_DB: f32 = -60.0;
/// Input level above which Metal TV considers audible speech/signal detected.
pub const HEARD_THRESHOLD_DB: f32 = -48.0;
/// Input level above which the microphone is near clipping.
pub const CLIP_THRESHOLD_DB: f32 = -1.5;
/// Hard cap on in-memory test recording length so RAM usage stays tiny (~2.8 MB max).
pub const MAX_RECORD_SECS: f32 = 15.0;

const LEVEL_DECAY_DB_PER_SEC: f32 = 28.0;
const PEAK_HOLD_DURATION: Duration = Duration::from_millis(800);
const PEAK_DECAY_DB_PER_SEC: f32 = 18.0;
/// 200 ms shared-mode WASAPI capture buffer (in 100 ns units).
const TEST_BUFFER_DURATION: i64 = 2_000_000;

/// Current lifecycle phase of the microphone test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MicTestPhase {
    #[default]
    Idle,
    Recording,
    Playing,
    /// Learning the voice command. Nothing is kept to play back.
    Teaching,
}

/// Short mono recording kept only in RAM while the user stays on Audio Tracks.
#[derive(Debug, Clone)]
pub struct RecordedAudio {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
    pub heard_signal: bool,
}

impl RecordedAudio {
    pub fn duration_secs(&self) -> f32 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        self.samples.len() as f32 / self.sample_rate as f32
    }
}

/// UI-ready snapshot of the current microphone test.
#[derive(Debug, Clone, PartialEq)]
pub struct MicTestSnapshot {
    pub phase: MicTestPhase,
    pub level_db: f32,
    pub peak_db: f32,
    pub heard_signal: bool,
    pub recorded_secs: f32,
    pub playback_secs: f32,
    pub has_recording: bool,
    pub error: Option<String>,
    /// How far teaching the voice command is, also once it's over.
    pub lesson: Option<Lesson>,
}

impl Default for MicTestSnapshot {
    fn default() -> Self {
        Self {
            phase: MicTestPhase::Idle,
            level_db: FLOOR_DB,
            peak_db: FLOOR_DB,
            heard_signal: false,
            recorded_secs: 0.0,
            playback_secs: 0.0,
            has_recording: false,
            error: None,
            lesson: None,
        }
    }
}

impl MicTestSnapshot {
    pub fn is_busy(&self) -> bool {
        self.phase != MicTestPhase::Idle
    }
}

/// Smoothed meter levels and captured audio shared between worker threads and the UI thread.
pub struct MeterState {
    level_db: f32,
    peak_db: f32,
    peak_held_until: Option<Instant>,
    heard_signal: bool,
    sample_rate: u32,
    samples: Vec<f32>,
    playback_secs: f32,
    finished: bool,
    error: Option<String>,
    last_tick: Instant,
    teacher: Option<Teacher>,
}

impl MeterState {
    pub fn new(now: Instant) -> Self {
        Self {
            level_db: FLOOR_DB,
            peak_db: FLOOR_DB,
            peak_held_until: None,
            heard_signal: false,
            sample_rate: 48_000,
            samples: Vec::new(),
            playback_secs: 0.0,
            finished: false,
            error: None,
            last_tick: now,
            teacher: None,
        }
    }

    /// Advances smooth decay to `now` without new audio packets.
    pub fn tick(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;
        if dt <= 0.0 {
            return;
        }
        self.level_db = (self.level_db - LEVEL_DECAY_DB_PER_SEC * dt).max(FLOOR_DB);
        if self.peak_held_until.is_none_or(|until| now >= until) {
            self.peak_db = (self.peak_db - PEAK_DECAY_DB_PER_SEC * dt).max(self.level_db);
        }
    }

    /// Updates the meter with a newly measured block peak in dB.
    pub fn push_db(&mut self, raw_db: f32, now: Instant) {
        self.tick(now);
        let db = raw_db.clamp(FLOOR_DB, 0.0);
        if db >= self.level_db {
            self.level_db = db;
        }
        if db >= self.peak_db {
            self.peak_db = db;
            self.peak_held_until = Some(now + PEAK_HOLD_DURATION);
        }
        if db >= HEARD_THRESHOLD_DB {
            self.heard_signal = true;
        }
    }

    /// Appends mono samples recorded at `sample_rate`, stopping once [`MAX_RECORD_SECS`] is reached.
    /// Returns `true` if the cap was reached.
    pub fn push_recorded(&mut self, sample_rate: u32, mono: &[f32], now: Instant) -> bool {
        let rate = sample_rate.max(8_000);
        self.sample_rate = rate;
        if let Some(teacher) = &mut self.teacher {
            teacher.hear(&resample_mono(mono, rate, 48_000), 1);
            let over = matches!(teacher.lesson(), Lesson::Done | Lesson::Failed);
            self.push_db(peak_to_db(mono.iter().fold(0.0, |m, s| m.max(s.abs()))), now);
            return over;
        }
        let max_samples = (rate as f32 * MAX_RECORD_SECS) as usize;
        let room = max_samples.saturating_sub(self.samples.len());
        let take = mono.len().min(room);
        self.samples.extend_from_slice(&mono[..take]);
        let peak = mono[..take]
            .iter()
            .fold(0.0_f32, |m, &s| if s.is_finite() { m.max(s.abs()) } else { m });
        self.push_db(peak_to_db(peak), now);
        self.samples.len() >= max_samples
    }

    pub fn set_playback_progress(&mut self, secs: f32, level_db: f32, now: Instant) {
        self.playback_secs = secs.max(0.0);
        self.push_db(level_db, now);
    }

    pub fn mark_finished(&mut self) {
        self.finished = true;
    }

    pub fn set_error(&mut self, message: impl Into<String>) {
        self.error = Some(message.into());
        self.finished = true;
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn recorded_secs(&self) -> f32 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        self.samples.len() as f32 / self.sample_rate as f32
    }

    fn take_recording(&mut self) -> Option<RecordedAudio> {
        if self.samples.is_empty() {
            return None;
        }
        Some(RecordedAudio {
            sample_rate: self.sample_rate,
            samples: std::mem::take(&mut self.samples),
            heard_signal: self.heard_signal,
        })
    }
}

/// Converts a linear peak amplitude in `0.0..=1.0` to dBFS clamped to `[FLOOR_DB, 0.0]`.
pub fn peak_to_db(peak: f32) -> f32 {
    if !peak.is_finite() || peak <= 0.0 {
        return FLOOR_DB;
    }
    (20.0 * peak.log10()).clamp(FLOOR_DB, 0.0)
}

/// Downmixes interleaved multi-channel PCM into mono while preserving single-channel USB/XLR
/// interfaces (e.g. voice on left only) and inverted-phase stereo mics.
pub fn downmix_to_mono(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    let ch = channels.max(1);
    let frames = interleaved.len() / ch;
    out.clear();
    out.reserve(frames);
    if ch == 1 {
        out.extend(interleaved.iter().map(|&s| if s.is_finite() { s } else { 0.0 }));
        return;
    }
    if ch == 2 {
        let (mut dot, mut e_l, mut e_r) = (0.0_f32, 0.0_f32, 0.0_f32);
        for frame in interleaved.chunks_exact(2) {
            let l = if frame[0].is_finite() { frame[0] } else { 0.0 };
            let r = if frame[1].is_finite() { frame[1] } else { 0.0 };
            dot += l * r;
            e_l += l * l;
            e_r += r * r;
        }
        let inverted = e_l > 1e-8 && e_r > 1e-8 && dot < -0.5 * (e_l * e_r).sqrt();
        let left_only = e_l > 1e-8 && e_r < e_l * 0.02;
        let right_only = e_r > 1e-8 && e_l < e_r * 0.02;
        for frame in interleaved.chunks_exact(2) {
            let l = if frame[0].is_finite() { frame[0] } else { 0.0 };
            let r = if frame[1].is_finite() { frame[1] } else { 0.0 };
            let sample = if inverted || left_only {
                l
            } else if right_only {
                r
            } else {
                0.5 * (l + r)
            };
            out.push(sample);
        }
        return;
    }
    for frame in interleaved.chunks_exact(ch) {
        let sum: f32 = frame
            .iter()
            .map(|&s| if s.is_finite() { s } else { 0.0 })
            .sum();
        out.push(sum / ch as f32);
    }
}

/// Linearly resamples mono audio from `from_rate` to `to_rate` so playback keeps exact pitch.
pub fn resample_mono(samples: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if samples.is_empty() || from_rate == 0 || to_rate == 0 || from_rate == to_rate {
        return samples.to_vec();
    }
    let out_len = ((samples.len() as u64) * u64::from(to_rate) / u64::from(from_rate)).max(1) as usize;
    let step = f64::from(from_rate) / f64::from(to_rate);
    let last = samples.len() - 1;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * step;
        let idx = (pos as usize).min(last);
        let next = (idx + 1).min(last);
        let frac = (pos - idx as f64) as f32;
        out.push(samples[idx] + (samples[next] - samples[idx]) * frac);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SampleFormat {
    F32,
    I16,
    I32,
}

unsafe fn detect_sample_format(mix: *const WAVEFORMATEX) -> SampleFormat {
    let tag = (*mix).wFormatTag as u32;
    let bits = (*mix).wBitsPerSample;
    if tag == WAVE_FORMAT_IEEE_FLOAT {
        return SampleFormat::F32;
    }
    if tag == WAVE_FORMAT_PCM {
        return match bits {
            16 => SampleFormat::I16,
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
            32 => SampleFormat::I32,
            _ => SampleFormat::F32,
        };
    }
    SampleFormat::F32
}

unsafe fn decode_buffer_f32(
    data: *const u8,
    frames: usize,
    channels: usize,
    fmt: SampleFormat,
    out: &mut Vec<f32>,
) {
    out.clear();
    let count = frames.saturating_mul(channels);
    if count == 0 || data.is_null() {
        return;
    }
    out.reserve(count);
    match fmt {
        SampleFormat::F32 => {
            out.extend_from_slice(std::slice::from_raw_parts(data.cast::<f32>(), count));
        }
        SampleFormat::I16 => {
            out.extend(
                std::slice::from_raw_parts(data.cast::<i16>(), count)
                    .iter()
                    .map(|&s| f32::from(s) / 32768.0),
            );
        }
        SampleFormat::I32 => {
            out.extend(
                std::slice::from_raw_parts(data.cast::<i32>(), count)
                    .iter()
                    .map(|&s| s as f32 / 2_147_483_648.0),
            );
        }
    }
}

fn ensure_mta() {
    static MTA: Once = Once::new();
    MTA.call_once(|| {
        let _ = unsafe { CoIncrementMTAUsage() };
    });
}

struct ComGuard(bool);

impl ComGuard {
    fn new() -> Self {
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

fn open_mic_client(
    device_id: Option<&str>,
) -> std::result::Result<(IAudioClient, u16, u32, SampleFormat), String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("Couldn't access Windows audio: {}", e.message()))?;
        let device: IMMDevice = match device_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => {
                let wide = HSTRING::from(id);
                let dev = enumerator
                    .GetDevice(&wide)
                    .map_err(|_| {
                        "Selected microphone wasn't found. Try refreshing the list.".to_string()
                    })?;
                let state = dev
                    .GetState()
                    .map_err(|e| format!("Couldn't check microphone state: {}", e.message()))?;
                if state != DEVICE_STATE_ACTIVE {
                    return Err("Selected microphone is disconnected or disabled.".to_string());
                }
                dev
            }
            None => enumerator
                .GetDefaultAudioEndpoint(eCapture, eConsole)
                .map_err(|_| "No active default microphone was found in Windows.".to_string())?,
        };

        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("Couldn't open microphone: {}", e.message()))?;
        let mix_ptr = client
            .GetMixFormat()
            .map_err(|e| format!("Couldn't read microphone format: {}", e.message()))?;
        let channels = (*mix_ptr).nChannels.max(1);
        let sample_rate = (*mix_ptr).nSamplesPerSec.max(8_000);
        let format = detect_sample_format(mix_ptr);
        let init = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            0,
            TEST_BUFFER_DURATION,
            0,
            mix_ptr,
            None,
        );
        CoTaskMemFree(Some(mix_ptr.cast()));
        init.map_err(|e| {
            if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
                "Selected microphone was disconnected.".to_string()
            } else {
                format!(
                    "Couldn't start microphone test (check Windows microphone privacy settings): {}",
                    e.message()
                )
            }
        })?;
        Ok((client, channels, sample_rate, format))
    }
}

fn run_wasapi_capture(
    device_id: Option<String>,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<MeterState>>,
) {
    let _com = ComGuard::new();
    let (client, channels, sample_rate, format) = match open_mic_client(device_id.as_deref()) {
        Ok(opened) => opened,
        Err(msg) => {
            state.lock().unwrap().set_error(msg);
            return;
        }
    };

    let capture: IAudioCaptureClient = match unsafe { client.GetService() } {
        Ok(c) => c,
        Err(e) => {
            state
                .lock()
                .unwrap()
                .set_error(format!("Couldn't read microphone stream: {}", e.message()));
            return;
        }
    };

    if let Err(e) = unsafe { client.Start() } {
        state
            .lock()
            .unwrap()
            .set_error(format!("Couldn't start microphone stream: {}", e.message()));
        return;
    }

    let mut decoded = Vec::new();
    let mut mono = Vec::new();
    let mut block_mono = Vec::new();

    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(20));
        block_mono.clear();
        let mut disconnected = false;
        unsafe {
            loop {
                let Ok(pkt_len) = capture.GetNextPacketSize() else {
                    disconnected = true;
                    break;
                };
                if pkt_len == 0 {
                    break;
                }
                let mut data_ptr = std::ptr::null_mut();
                let mut frames_avail = 0u32;
                let mut flags = 0u32;
                if capture
                    .GetBuffer(&mut data_ptr, &mut frames_avail, &mut flags, None, None)
                    .is_err()
                {
                    disconnected = true;
                    break;
                }
                let silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                if silent || data_ptr.is_null() {
                    block_mono.resize(block_mono.len() + frames_avail as usize, 0.0);
                } else {
                    decode_buffer_f32(
                        data_ptr,
                        frames_avail as usize,
                        channels as usize,
                        format,
                        &mut decoded,
                    );
                    downmix_to_mono(&decoded, channels as usize, &mut mono);
                    block_mono.extend_from_slice(&mono);
                }
                let _ = capture.ReleaseBuffer(frames_avail);
            }
        }
        if disconnected {
            state
                .lock()
                .unwrap()
                .set_error("Microphone was disconnected during the test.");
            break;
        }
        if !block_mono.is_empty() {
            let now = Instant::now();
            let capped = state
                .lock()
                .unwrap()
                .push_recorded(sample_rate, &block_mono, now);
            if capped {
                break;
            }
        }
    }

    let _ = unsafe { client.Stop() };
    state.lock().unwrap().mark_finished();
}

fn run_cpal_playback(
    recording: RecordedAudio,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<MeterState>>,
) {
    let _com = ComGuard::new();
    let Some(device) = cpal::default_host().default_output_device() else {
        state
            .lock()
            .unwrap()
            .set_error("Couldn't play back: no audio output device found.");
        return;
    };
    let default_cfg = match device.default_output_config() {
        Ok(cfg) => cfg,
        Err(e) => {
            state
                .lock()
                .unwrap()
                .set_error(format!("Couldn't read audio output format: {e}"));
            return;
        }
    };

    let out_rate = default_cfg.sample_rate().0.max(8_000);
    let out_channels = usize::from(default_cfg.channels().max(1));
    let sample_format = default_cfg.sample_format();
    let stream_cfg: cpal::StreamConfig = default_cfg.into();
    let resampled = Arc::new(resample_mono(
        &recording.samples,
        recording.sample_rate,
        out_rate,
    ));
    let total_frames = resampled.len();
    if total_frames == 0 {
        state.lock().unwrap().mark_finished();
        return;
    }

    let cursor = Arc::new(Mutex::new(0usize));
    let done = Arc::new(AtomicBool::new(false));
    let stream_err = Arc::new(Mutex::new(None::<String>));

    let err_slot = Arc::clone(&stream_err);
    let err_done = Arc::clone(&done);
    let err_fn = move |e: cpal::StreamError| {
        *err_slot.lock().unwrap() = Some(format!("Audio playback interrupted: {e}"));
        err_done.store(true, Ordering::Release);
    };

    let build_result = match sample_format {
        cpal::SampleFormat::F32 => {
            let samples = Arc::clone(&resampled);
            let pos = Arc::clone(&cursor);
            let done_cb = Arc::clone(&done);
            let stop_cb = Arc::clone(&stop);
            let meter = Arc::clone(&state);
            device.build_output_stream(
                &stream_cfg,
                move |data: &mut [f32], _| {
                    write_playback_block(
                        &samples,
                        &pos,
                        &done_cb,
                        &stop_cb,
                        &meter,
                        out_rate,
                        out_channels,
                        data,
                        |s| s,
                    );
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let samples = Arc::clone(&resampled);
            let pos = Arc::clone(&cursor);
            let done_cb = Arc::clone(&done);
            let stop_cb = Arc::clone(&stop);
            let meter = Arc::clone(&state);
            device.build_output_stream(
                &stream_cfg,
                move |data: &mut [i16], _| {
                    write_playback_block(
                        &samples,
                        &pos,
                        &done_cb,
                        &stop_cb,
                        &meter,
                        out_rate,
                        out_channels,
                        data,
                        |s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16,
                    );
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let samples = Arc::clone(&resampled);
            let pos = Arc::clone(&cursor);
            let done_cb = Arc::clone(&done);
            let stop_cb = Arc::clone(&stop);
            let meter = Arc::clone(&state);
            device.build_output_stream(
                &stream_cfg,
                move |data: &mut [u16], _| {
                    write_playback_block(
                        &samples,
                        &pos,
                        &done_cb,
                        &stop_cb,
                        &meter,
                        out_rate,
                        out_channels,
                        data,
                        |s| ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * f32::from(u16::MAX)) as u16,
                    );
                },
                err_fn,
                None,
            )
        }
        other => {
            state
                .lock()
                .unwrap()
                .set_error(format!("Unsupported audio output format: {other:?}"));
            return;
        }
    };

    let stream = match build_result {
        Ok(s) => s,
        Err(e) => {
            state
                .lock()
                .unwrap()
                .set_error(format!("Couldn't open audio output: {e}"));
            return;
        }
    };
    if let Err(e) = stream.play() {
        state
            .lock()
            .unwrap()
            .set_error(format!("Couldn't start audio playback: {e}"));
        return;
    }

    // Keep the stream alive until all samples have played (plus a tiny drain tail) or stopped.
    while !stop.load(Ordering::Relaxed) && !done.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(20));
    }
    if !stop.load(Ordering::Relaxed) && stream_err.lock().unwrap().is_none() {
        // Give the WASAPI render buffer a moment to drain the final samples cleanly.
        thread::sleep(Duration::from_millis(80));
    }
    drop(stream);

    let err = stream_err.lock().unwrap().take();
    if let Some(err) = err {
        state.lock().unwrap().set_error(err);
    } else {
        state.lock().unwrap().mark_finished();
    }
}

#[allow(clippy::too_many_arguments)]
fn write_playback_block<T: Copy>(
    samples: &[f32],
    cursor: &Mutex<usize>,
    done: &AtomicBool,
    stop: &AtomicBool,
    meter: &Mutex<MeterState>,
    out_rate: u32,
    out_channels: usize,
    out: &mut [T],
    convert: impl Fn(f32) -> T,
) {
    let mut pos = cursor.lock().unwrap();
    let mut peak = 0.0_f32;
    let stopping = stop.load(Ordering::Relaxed);
    for frame in out.chunks_exact_mut(out_channels) {
        let s = if stopping || *pos >= samples.len() {
            0.0
        } else {
            let v = samples[*pos];
            *pos += 1;
            peak = peak.max(v.abs());
            v
        };
        let encoded = convert(s);
        for ch in frame {
            *ch = encoded;
        }
    }
    let cur = *pos;
    if cur >= samples.len() {
        done.store(true, Ordering::Release);
    }
    drop(pos);
    if let Ok(mut st) = meter.try_lock() {
        st.set_playback_progress(cur as f32 / out_rate as f32, peak_to_db(peak), Instant::now());
    }
}

pub type CaptureFactory = Arc<
    dyn Fn(Option<String>, Arc<AtomicBool>, Arc<Mutex<MeterState>>) -> JoinHandle<()> + Send + Sync,
>;

pub type PlaybackFactory = Arc<
    dyn Fn(RecordedAudio, Arc<AtomicBool>, Arc<Mutex<MeterState>>) -> JoinHandle<()> + Send + Sync,
>;

struct ActiveWorker {
    phase: MicTestPhase,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<MeterState>>,
    handle: Option<JoinHandle<()>>,
}

/// Manages recording and playing back a short microphone test on the chosen input device.
pub struct MicTester {
    capture: CaptureFactory,
    playback: PlaybackFactory,
    device_id: Option<String>,
    active: Option<ActiveWorker>,
    recorded: Option<RecordedAudio>,
    last_error: Option<String>,
    /// How the last lesson ended, and what came of it.
    lesson: Option<Lesson>,
    learned: Option<VoicePrint>,
}

impl Default for MicTester {
    fn default() -> Self {
        Self::new()
    }
}

impl MicTester {
    pub fn new() -> Self {
        Self::with_workers(
            Arc::new(|device_id, stop, state| {
                thread::spawn(move || run_wasapi_capture(device_id, stop, state))
            }),
            Arc::new(|recording, stop, state| {
                thread::spawn(move || run_cpal_playback(recording, stop, state))
            }),
        )
    }

    /// Creates a tester with custom capture and playback workers for deterministic tests.
    pub fn with_workers(capture: CaptureFactory, playback: PlaybackFactory) -> Self {
        Self {
            capture,
            playback,
            device_id: None,
            active: None,
            recorded: None,
            last_error: None,
            lesson: None,
            learned: None,
        }
    }

    /// Starts recording a new test on `device_id` (`None` = Windows Default Input).
    pub fn start_recording(&mut self, device_id: Option<String>) {
        self.start(device_id, MicTestPhase::Recording, None);
    }

    /// Starts teaching the voice command on `device_id`.
    pub fn start_teaching(&mut self, device_id: Option<String>) {
        self.start(device_id, MicTestPhase::Teaching, Some(Teacher::default()));
    }

    /// The voice that was just learned, once.
    pub fn take_learned(&mut self) -> Option<VoicePrint> {
        self.learned.take()
    }

    fn start(&mut self, device_id: Option<String>, phase: MicTestPhase, teacher: Option<Teacher>) {
        self.stop_worker_only();
        self.lesson = None;
        self.learned = None;
        self.recorded = None;
        self.last_error = None;
        let normalized = device_id
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty());
        self.device_id = normalized.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let mut meter = MeterState::new(Instant::now());
        meter.teacher = teacher;
        let state = Arc::new(Mutex::new(meter));
        let handle = (self.capture)(normalized, Arc::clone(&stop), Arc::clone(&state));
        self.active = Some(ActiveWorker {
            phase,
            stop,
            state,
            handle: Some(handle),
        });
    }

    /// Stops recording and immediately plays back what was captured.
    pub fn stop_recording_and_play(&mut self) {
        let Some(mut worker) = self.active.take() else {
            return;
        };
        if worker.phase != MicTestPhase::Recording {
            self.active = Some(worker);
            self.stop_worker_only();
            return;
        }
        worker.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = worker.handle.take() {
            let _ = handle.join();
        }
        let mut st = worker.state.lock().unwrap();
        if let Some(err) = st.error.take() {
            self.last_error = Some(err);
            return;
        }
        let recording = st.take_recording();
        drop(st);
        if let Some(rec) = recording {
            self.recorded = Some(rec);
            self.start_playback();
        } else {
            self.last_error = Some("No audio samples were received from this microphone.".into());
        }
    }

    /// Plays back the most recent recorded test clip.
    pub fn start_playback(&mut self) {
        self.stop_worker_only();
        let Some(recording) = self.recorded.clone() else {
            return;
        };
        self.last_error = None;
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(MeterState::new(Instant::now())));
        let handle = (self.playback)(recording, Arc::clone(&stop), Arc::clone(&state));
        self.active = Some(ActiveWorker {
            phase: MicTestPhase::Playing,
            stop,
            state,
            handle: Some(handle),
        });
    }

    /// Stops active recording or playback, keeping any finished recording in memory.
    pub fn stop_playback(&mut self) {
        self.stop_worker_only();
    }

    /// Stops any active test AND wipes the in-memory recording and error.
    pub fn reset(&mut self) {
        self.stop_worker_only();
        self.recorded = None;
        self.last_error = None;
        self.device_id = None;
        self.lesson = None;
        self.learned = None;
    }

    fn stop_worker_only(&mut self) {
        if let Some(mut worker) = self.active.take() {
            worker.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = worker.handle.take() {
                let _ = handle.join();
            }
        }
    }

    /// Polls worker completion (auto-playing if recording reached the 15s cap) and returns a
    /// fresh UI snapshot.
    pub fn poll_snapshot(&mut self) -> MicTestSnapshot {
        let completed_phase = self.active.as_ref().and_then(|w| {
            let st = w.state.lock().unwrap();
            st.finished.then_some(w.phase)
        });

        match completed_phase {
            Some(MicTestPhase::Recording) => {
                self.stop_recording_and_play();
            }
            Some(MicTestPhase::Teaching) => {
                if let Some(mut worker) = self.active.take() {
                    if let Some(handle) = worker.handle.take() {
                        let _ = handle.join();
                    }
                    let mut st = worker.state.lock().unwrap();
                    self.last_error = st.error.take();
                    if let Some(teacher) = st.teacher.as_mut() {
                        self.lesson = self.last_error.is_none().then(|| teacher.lesson());
                        self.learned = teacher.take();
                    }
                }
            }
            Some(MicTestPhase::Playing) => {
                if let Some(mut worker) = self.active.take() {
                    if let Some(handle) = worker.handle.take() {
                        let _ = handle.join();
                    }
                    if let Some(err) = worker.state.lock().unwrap().error.take() {
                        self.last_error = Some(err);
                    }
                }
            }
            _ => {}
        }

        if let Some(worker) = self.active.as_ref() {
            let mut st = worker.state.lock().unwrap();
            st.tick(Instant::now());
            return match worker.phase {
                MicTestPhase::Recording => MicTestSnapshot {
                    phase: MicTestPhase::Recording,
                    level_db: st.level_db,
                    peak_db: st.peak_db,
                    heard_signal: st.heard_signal,
                    recorded_secs: st.recorded_secs(),
                    playback_secs: 0.0,
                    has_recording: false,
                    error: None,
                    lesson: None,
                },
                MicTestPhase::Teaching => MicTestSnapshot {
                    phase: MicTestPhase::Teaching,
                    level_db: st.level_db,
                    peak_db: st.peak_db,
                    heard_signal: st.heard_signal,
                    lesson: st.teacher.as_ref().map(Teacher::lesson),
                    ..MicTestSnapshot::default()
                },
                MicTestPhase::Playing => {
                    let total = self.recorded.as_ref().map_or(0.0, RecordedAudio::duration_secs);
                    let heard = self.recorded.as_ref().is_some_and(|r| r.heard_signal);
                    MicTestSnapshot {
                        phase: MicTestPhase::Playing,
                        level_db: st.level_db,
                        peak_db: st.peak_db,
                        heard_signal: heard,
                        recorded_secs: total,
                        playback_secs: st.playback_secs.min(total),
                        has_recording: true,
                        error: None,
                        lesson: None,
                    }
                }
                MicTestPhase::Idle => MicTestSnapshot::default(),
            };
        }

        MicTestSnapshot {
            phase: MicTestPhase::Idle,
            level_db: FLOOR_DB,
            peak_db: FLOOR_DB,
            heard_signal: self.recorded.as_ref().is_some_and(|r| r.heard_signal),
            recorded_secs: self.recorded.as_ref().map_or(0.0, RecordedAudio::duration_secs),
            playback_secs: 0.0,
            has_recording: self.recorded.is_some(),
            error: self.last_error.clone(),
            lesson: self.lesson,
        }
    }

    pub fn phase(&self) -> MicTestPhase {
        self.active.as_ref().map_or(MicTestPhase::Idle, |w| w.phase)
    }

    pub fn is_busy(&self) -> bool {
        self.active.is_some()
    }

    pub fn has_recording(&self) -> bool {
        self.recorded.is_some()
    }

    pub fn device_id(&self) -> Option<&str> {
        self.device_id.as_deref()
    }

    pub fn has_state(&self) -> bool {
        self.active.is_some()
            || self.recorded.is_some()
            || self.last_error.is_some()
            || self.lesson.is_some()
    }
}

impl Drop for MicTester {
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_to_db_handles_silence_normal_and_clipping() {
        assert_eq!(peak_to_db(0.0), FLOOR_DB);
        assert_eq!(peak_to_db(-0.5), FLOOR_DB);
        assert_eq!(peak_to_db(f32::NAN), FLOOR_DB);
        assert!((peak_to_db(1.0) - 0.0).abs() < 0.01);
        assert!((peak_to_db(0.5) - (-6.02)).abs() < 0.1);
        assert_eq!(peak_to_db(2.0), 0.0);
    }

    #[test]
    fn meter_state_latches_heard_signal_and_decays_smoothly() {
        let t0 = Instant::now();
        let mut state = MeterState::new(t0);
        assert!(!state.heard_signal);

        state.push_db(-55.0, t0 + Duration::from_millis(20));
        assert!(!state.heard_signal);

        state.push_db(-18.0, t0 + Duration::from_millis(40));
        assert!(state.heard_signal);
        assert!((state.level_db - (-18.0)).abs() < 0.01);

        state.tick(t0 + Duration::from_millis(540));
        assert!(state.level_db < -25.0);
        assert!((state.peak_db - (-18.0)).abs() < 0.01);

        state.tick(t0 + Duration::from_millis(1500));
        assert!(state.peak_db < -18.5);
        assert!(state.heard_signal);
    }

    #[test]
    fn downmix_preserves_left_only_and_inverted_phase_mics() {
        let mut out = Vec::new();
        // Left-only USB interface
        let left_only = [0.5_f32, 0.0, -0.5, 0.0, 0.25, 0.0];
        downmix_to_mono(&left_only, 2, &mut out);
        assert_eq!(out, vec![0.5, -0.5, 0.25]);

        // Inverted-phase stereo mic (simple average would cancel to 0)
        let inverted = [0.6_f32, -0.6, -0.4, 0.4];
        downmix_to_mono(&inverted, 2, &mut out);
        assert_eq!(out, vec![0.6, -0.4]);
    }

    #[test]
    fn resample_mono_scales_duration_accurately() {
        let src: Vec<f32> = (0..44_100).map(|i| i as f32 / 44_100.0).collect();
        let dst = resample_mono(&src, 44_100, 48_000);
        assert_eq!(dst.len(), 48_000);
        assert!((dst[0] - 0.0).abs() < 0.001);
        assert!((*dst.last().unwrap() - 1.0).abs() < 0.001);
    }

    #[test]
    fn record_stop_auto_plays_and_replay_works() {
        let play_count = Arc::new(Mutex::new(0usize));
        let plays = Arc::clone(&play_count);
        let mut tester = MicTester::with_workers(
            Arc::new(|_, stop, state| {
                thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        state
                            .lock()
                            .unwrap()
                            .push_recorded(48_000, &[0.25; 480], Instant::now());
                        thread::sleep(Duration::from_millis(10));
                    }
                    state.lock().unwrap().mark_finished();
                })
            }),
            Arc::new(move |rec, stop, state| {
                *plays.lock().unwrap() += 1;
                thread::spawn(move || {
                    assert!(!rec.samples.is_empty());
                    let start = Instant::now();
                    while !stop.load(Ordering::Relaxed) && start.elapsed() < Duration::from_millis(60)
                    {
                        state
                            .lock()
                            .unwrap()
                            .set_playback_progress(0.05, -12.0, Instant::now());
                        thread::sleep(Duration::from_millis(10));
                    }
                    state.lock().unwrap().mark_finished();
                })
            }),
        );

        tester.start_recording(Some("mic-1".into()));
        thread::sleep(Duration::from_millis(40));
        let rec_snap = tester.poll_snapshot();
        assert_eq!(rec_snap.phase, MicTestPhase::Recording);
        assert!(rec_snap.heard_signal);
        assert!(rec_snap.recorded_secs > 0.0);

        // Stopping recording automatically starts playback.
        tester.stop_recording_and_play();
        let play_snap = tester.poll_snapshot();
        assert_eq!(play_snap.phase, MicTestPhase::Playing);
        assert!(play_snap.has_recording);
        assert_eq!(*play_count.lock().unwrap(), 1);

        // Wait for playback to finish -> returns to Idle with Play Again available.
        thread::sleep(Duration::from_millis(100));
        let done_snap = tester.poll_snapshot();
        assert_eq!(done_snap.phase, MicTestPhase::Idle);
        assert!(done_snap.has_recording);
        assert!(done_snap.heard_signal);

        // Replay plays again without re-recording.
        tester.start_playback();
        assert_eq!(tester.poll_snapshot().phase, MicTestPhase::Playing);
        assert_eq!(*play_count.lock().unwrap(), 2);

        // Reset wipes recording cleanly.
        tester.reset();
        let wiped = tester.poll_snapshot();
        assert_eq!(wiped.phase, MicTestPhase::Idle);
        assert!(!wiped.has_recording);
    }

    #[test]
    fn missing_wasapi_device_id_reports_error_cleanly() {
        let mut tester = MicTester::new();
        tester.start_recording(Some(
            "{0.0.1.00000000}.{00000000-0000-0000-0000-000000000000}".into(),
        ));
        let deadline = Instant::now() + Duration::from_secs(3);
        let snap = loop {
            let s = tester.poll_snapshot();
            if s.error.is_some() || Instant::now() >= deadline {
                break s;
            }
            thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(snap.phase, MicTestPhase::Idle);
        assert!(
            snap.error.as_deref().is_some_and(|e| !e.is_empty()),
            "expected error for missing mic ID, got {snap:?}"
        );
    }
}
