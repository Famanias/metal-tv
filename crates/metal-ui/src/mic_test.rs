//! Live microphone input test for Settings > Audio Tracks.
//!
//! Opens the selected WASAPI capture endpoint in shared mode, computes peak dB levels in memory,
//! and discards every sample immediately. Nothing spoken is kept, logged, or sent.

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

const LEVEL_DECAY_DB_PER_SEC: f32 = 28.0;
const PEAK_HOLD_DURATION: Duration = Duration::from_millis(800);
const PEAK_DECAY_DB_PER_SEC: f32 = 18.0;
/// 200 ms shared-mode WASAPI capture buffer (in 100 ns units).
const TEST_BUFFER_DURATION: i64 = 2_000_000;

/// UI-ready snapshot of the current microphone test.
#[derive(Debug, Clone, PartialEq)]
pub struct MicTestSnapshot {
    pub active: bool,
    pub level_db: f32,
    pub peak_db: f32,
    pub heard_signal: bool,
    pub error: Option<String>,
}

impl Default for MicTestSnapshot {
    fn default() -> Self {
        Self {
            active: false,
            level_db: FLOOR_DB,
            peak_db: FLOOR_DB,
            heard_signal: false,
            error: None,
        }
    }
}

/// Smoothed meter levels shared between the capture thread and UI thread.
#[derive(Debug)]
pub struct MeterState {
    level_db: f32,
    peak_db: f32,
    peak_held_until: Option<Instant>,
    heard_signal: bool,
    error: Option<String>,
    last_tick: Instant,
}

impl MeterState {
    pub fn new(now: Instant) -> Self {
        Self {
            level_db: FLOOR_DB,
            peak_db: FLOOR_DB,
            peak_held_until: None,
            heard_signal: false,
            error: None,
            last_tick: now,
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

    pub fn set_error(&mut self, message: impl Into<String>) {
        self.error = Some(message.into());
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// Converts a linear peak amplitude in `0.0..=1.0` to dBFS clamped to `[FLOOR_DB, 0.0]`.
pub fn peak_to_db(peak: f32) -> f32 {
    if !peak.is_finite() || peak <= 0.0 {
        return FLOOR_DB;
    }
    (20.0 * peak.log10()).clamp(FLOOR_DB, 0.0)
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

unsafe fn buffer_peak(data: *const u8, frames: usize, channels: usize, fmt: SampleFormat) -> f32 {
    let count = frames.saturating_mul(channels);
    if count == 0 || data.is_null() {
        return 0.0;
    }
    match fmt {
        SampleFormat::F32 => std::slice::from_raw_parts(data.cast::<f32>(), count)
            .iter()
            .fold(0.0_f32, |m, &s| if s.is_finite() { m.max(s.abs()) } else { m }),
        SampleFormat::I16 => std::slice::from_raw_parts(data.cast::<i16>(), count)
            .iter()
            .fold(0.0_f32, |m, &s| m.max((f32::from(s) / 32768.0).abs())),
        SampleFormat::I32 => std::slice::from_raw_parts(data.cast::<i32>(), count)
            .iter()
            .fold(0.0_f32, |m, &s| m.max((s as f32 / 2_147_483_648.0).abs())),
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
) -> std::result::Result<(IAudioClient, u16, SampleFormat), String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("Couldn't access Windows audio: {}", e.message()))?;
        let device: IMMDevice = match device_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => {
                let wide = HSTRING::from(id);
                let dev = enumerator
                    .GetDevice(&wide)
                    .map_err(|_| "Selected microphone wasn't found. Try refreshing the list.".to_string())?;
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
        Ok((client, channels, format))
    }
}

fn run_wasapi_test(
    device_id: Option<String>,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<MeterState>>,
) {
    let _com = ComGuard::new();
    let (client, channels, format) = match open_mic_client(device_id.as_deref()) {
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

    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(20));
        let mut max_peak = 0.0_f32;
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
                if !silent && !data_ptr.is_null() {
                    let peak =
                        buffer_peak(data_ptr, frames_avail as usize, channels as usize, format);
                    max_peak = max_peak.max(peak);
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
        let now = Instant::now();
        state.lock().unwrap().push_db(peak_to_db(max_peak), now);
    }

    let _ = unsafe { client.Stop() };
}

type WorkerFactory =
    Arc<dyn Fn(Option<String>, Arc<AtomicBool>, Arc<Mutex<MeterState>>) -> JoinHandle<()> + Send + Sync>;

struct ActiveRun {
    device_id: Option<String>,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<MeterState>>,
    handle: Option<JoinHandle<()>>,
}

/// Manages a live microphone test session on the currently chosen input device.
pub struct MicTester {
    worker: WorkerFactory,
    run: Option<ActiveRun>,
}

impl Default for MicTester {
    fn default() -> Self {
        Self::new()
    }
}

impl MicTester {
    pub fn new() -> Self {
        Self::with_worker(Arc::new(|device_id, stop, state| {
            thread::spawn(move || run_wasapi_test(device_id, stop, state))
        }))
    }

    /// Creates a tester with a custom worker factory (for deterministic tests without hardware).
    pub fn with_worker(worker: WorkerFactory) -> Self {
        Self { worker, run: None }
    }

    pub fn start(&mut self, device_id: Option<String>) {
        self.stop();
        let normalized = device_id
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty());
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(MeterState::new(Instant::now())));
        let handle = (self.worker)(normalized.clone(), Arc::clone(&stop), Arc::clone(&state));
        self.run = Some(ActiveRun {
            device_id: normalized,
            stop,
            state,
            handle: Some(handle),
        });
    }

    pub fn stop(&mut self) {
        if let Some(mut run) = self.run.take() {
            run.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = run.handle.take() {
                let _ = handle.join();
            }
        }
    }

    /// True while a live capture session is actively running without error.
    pub fn is_running(&self) -> bool {
        let Some(run) = self.run.as_ref() else {
            return false;
        };
        run.state.lock().unwrap().error().is_none()
    }

    /// The device ID currently being tested (`None` means Windows Default Input).
    pub fn device_id(&self) -> Option<&str> {
        self.run.as_ref()?.device_id.as_deref()
    }

    /// Reads the latest smoothed meter levels and status.
    pub fn snapshot(&self) -> MicTestSnapshot {
        let Some(run) = self.run.as_ref() else {
            return MicTestSnapshot::default();
        };
        let mut st = run.state.lock().unwrap();
        st.tick(Instant::now());
        let error = st.error.clone();
        MicTestSnapshot {
            active: error.is_none(),
            level_db: st.level_db,
            peak_db: st.peak_db,
            heard_signal: st.heard_signal,
            error,
        }
    }
}

impl Drop for MicTester {
    fn drop(&mut self) {
        self.stop();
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

        // Very quiet room noise stays below the heard threshold.
        state.push_db(-55.0, t0 + Duration::from_millis(20));
        assert!(!state.heard_signal);
        assert!((state.level_db - (-55.0)).abs() < 0.01);

        // Speaking lifts both level and peak and latches heard_signal.
        state.push_db(-18.0, t0 + Duration::from_millis(40));
        assert!(state.heard_signal);
        assert!((state.level_db - (-18.0)).abs() < 0.01);
        assert!((state.peak_db - (-18.0)).abs() < 0.01);

        // 500 ms later: level decays smoothly while peak hold stays pinned.
        state.tick(t0 + Duration::from_millis(540));
        assert!(state.level_db < -25.0);
        assert!((state.peak_db - (-18.0)).abs() < 0.01);

        // After peak hold expires, peak also decays.
        state.tick(t0 + Duration::from_millis(1500));
        assert!(state.peak_db < -18.5);
        assert!(state.heard_signal, "heard_signal stays latched for the test run");
    }

    #[test]
    fn missing_wasapi_device_id_reports_error_cleanly() {
        let mut tester = MicTester::new();
        tester.start(Some(
            "{0.0.1.00000000}.{00000000-0000-0000-0000-000000000000}".into(),
        ));
        let deadline = Instant::now() + Duration::from_secs(3);
        let snap = loop {
            let s = tester.snapshot();
            if s.error.is_some() || Instant::now() >= deadline {
                break s;
            }
            thread::sleep(Duration::from_millis(20));
        };
        assert!(!snap.active);
        assert!(
            snap.error.as_deref().is_some_and(|e| !e.is_empty()),
            "expected error for missing mic ID, got {snap:?}"
        );
        assert!(!tester.is_running());
    }
}
