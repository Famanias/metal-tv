#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::Utc;
use metal_core::brand::{DAEMON_MUTEX_NAME, IPC_PIPE_NAME};
use metal_core::config::{default_config_path, AppConfig};
use metal_core::games::GameDetector;
use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::library::FsLibraryStore;
use metal_core::models::{
    AudioMix, CaptureSource, CaptureState, CaptureStatus, ClipMetadata, EncoderKind,
};
use metal_core::sanitize::{build_clip_filename, resolve_unique_path, sanitize_filename_segment};
use metal_core::traits::LibraryStore;
use metal_daemon::ipc_server::run_ipc_server;
use metal_daemon::recorder::{
    finalize_recording, find_unfinished_recordings, recording_work_path, CaptureSession,
    ReplayHandle,
};
use metal_daemon::targets::{
    enumerate_targets, is_window_minimized, resolve_capture_source, Resolution,
    ResolvedSource,
};
use metal_daemon::wasapi::WasapiAudioCapture;
use metal_daemon::wgc::{CaptureTarget, SourceSize, WgcCapture};
use metal_daemon::win_events::{DaemonEvent, WinEventLoopHandle};
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::job_object::{JobObject, CREATE_NO_WINDOW};
use metal_ffmpeg::pipeline::CaptureOutputMode;
use metal_ffmpeg::probe::{pick_best_encoder, probe_media};
use metal_ffmpeg::thumbnail::generate_thumbnail;
use std::fs::OpenOptions;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

fn init_logging() {
    let log_path = default_config_path()
        .parent()
        .map(|p| p.join("daemon.log"))
        .unwrap_or_else(|| PathBuf::from("daemon.log"));
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();

    if let Some(file) = log_file {
        let file = Mutex::new(file);
        let _ = tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
            )
            .with_ansi(false)
            .with_writer(move || -> Box<dyn std::io::Write + Send> {
                if let Ok(f) = file.lock() {
                    if let Ok(dup) = f.try_clone() {
                        return Box::new(dup);
                    }
                }
                Box::new(std::io::stderr())
            })
            .try_init();
    } else {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
            )
            .try_init();
    }
}

/// Wait before trying again after capture fails, so a broken encoder isn't restarted nonstop.
const RETRY_DELAY: Duration = Duration::from_secs(5);
/// How long a new window size has to last before the replay restarts at that size.
const RESIZE_SETTLE: Duration = Duration::from_secs(3);

struct Replay {
    session: CaptureSession,
    source: ResolvedSource,
    started_size: (u32, u32),
    size: SourceSize,
    resized: Option<((u32, u32), Instant)>,
}

struct Recording {
    session: CaptureSession,
    dest: PathBuf,
    game: String,
    started: Instant,
}

struct DaemonState {
    config: AppConfig,
    status: CaptureStatus,
    ffmpeg: Option<FfmpegPaths>,
    detector: GameDetector,
    replay: Option<Replay>,
    recording: Option<Recording>,
    retry_at: Option<Instant>,
    saving: bool,
}

/// Everything needed to save a clip or recording without holding the daemon's lock: writing files
/// can take a while, and hotkeys and the app must keep working meanwhile.
struct SaveJob {
    source: SaveSource,
    dest: PathBuf,
    game: String,
    config: AppConfig,
    ffmpeg: FfmpegPaths,
}

enum SaveSource {
    Replay(ReplayHandle),
    Recording(CaptureSession, Duration),
}

impl SaveJob {
    fn run(self) -> Result<ClipMetadata, String> {
        let is_recording = matches!(self.source, SaveSource::Recording(..));
        let (what, saved) = if is_recording {
            ("Recording", "Recording Saved")
        } else {
            ("Clip", "Clip Saved")
        };
        let toast = self.config.toast_enabled;
        let hotkey = if is_recording {
            self.config.record_hotkey.clone()
        } else {
            self.config.clip_hotkey.clone()
        };
        let result = self.write();
        match &result {
            Ok(clip) => {
                tracing::info!(
                    "{saved}: {} ({} bytes)",
                    clip.file_path.display(),
                    clip.size_bytes
                );
                if toast {
                    let secs = clip.duration_secs as u64;
                    let detail = format!("{}:{:02} • {}", secs / 60, secs % 60, clip.game);
                    spawn_toast(saved, &detail, &hotkey, false);
                }
            }
            Err(e) => {
                tracing::error!("{what} not saved: {e}");
                if toast {
                    spawn_toast(&format!("{what} Not Saved"), e, &hotkey, true);
                }
            }
        }
        result
    }

    fn write(self) -> Result<ClipMetadata, String> {
        let mut duration_secs = f64::from(self.config.buffer_seconds);
        let is_full_recording = matches!(self.source, SaveSource::Recording(..));
        let size_bytes = match self.source {
            SaveSource::Replay(replay) => {
                replay.flush_clip(&self.dest).map_err(|e| e.to_string())?
            }
            SaveSource::Recording(session, elapsed) => {
                duration_secs = elapsed.as_secs_f64();
                let failure = session.encoder_failure().filter(|_| !session.source_closed());
                session.finish();
                let raw = recording_work_path(&self.dest);
                finalize_recording(&self.ffmpeg.ffmpeg, &raw, &self.dest)
                    .map_err(|e| failure.unwrap_or_else(|| e.to_string()))?
            }
        };

        let mut clip = ClipMetadata {
            id: uuid::Uuid::new_v4().to_string(),
            title: self
                .dest
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Clip")
                .to_string(),
            game: self.game,
            created_at: Utc::now(),
            duration_secs,
            width: 1920,
            height: 1080,
            fps: self.config.fps,
            size_bytes,
            file_path: self.dest,
            thumbnail_path: None,
            has_mic_track: self.config.mic_enabled,
            is_full_recording,
            audio_mix: AudioMix::default(),
        };
        describe_clip(&mut clip, &self.ffmpeg);

        let store = FsLibraryStore::new(self.config.clips_dir.clone());
        if let Err(e) = store.save_sidecar(&clip) {
            tracing::warn!("Couldn't write clip details: {e}");
        }
        if let Some(cap_gb) = self.config.storage_cap_gb {
            let _ = store.enforce_storage_cap(u64::from(cap_gb) * 1024 * 1024 * 1024);
        }
        Ok(clip)
    }
}

/// Fills in what the finished file says about itself, and makes its thumbnail.
fn describe_clip(clip: &mut ClipMetadata, paths: &FfmpegPaths) {
    if let Ok(probe) = probe_media(paths, &clip.file_path) {
        clip.duration_secs = probe.duration_secs;
        clip.width = probe.width;
        clip.height = probe.height;
        clip.fps = probe.fps;
        clip.has_mic_track = probe.audio_streams >= 2;
    }
    if let Ok(job) = JobObject::new() {
        let thumb = FsLibraryStore::thumbnail_path_for(&clip.file_path);
        let at = (clip.duration_secs * 0.1).min(2.0);
        if generate_thumbnail(paths, &job, &clip.file_path, &thumb, at).is_ok() {
            clip.thumbnail_path = Some(thumb);
        }
    }
}

impl DaemonState {
    /// Name to file a clip of `source` under. A display is named after the game in front, if any.
    fn game_for(&self, source: &ResolvedSource) -> String {
        source
            .game
            .clone()
            .or_else(|| self.status.active_game.clone())
            .unwrap_or_else(|| "Desktop".to_string())
    }

    fn clip_path(&self, game: &str) -> PathBuf {
        let dir = self.config.clips_dir.join(sanitize_filename_segment(game));
        let name = build_clip_filename(game, chrono::Local::now());
        resolve_unique_path(&dir, name.trim_end_matches(".mp4"), "mp4")
    }

    fn begin_save(&mut self, game_override: Option<String>) -> Result<SaveJob, String> {
        let Some(replay) = &self.replay else {
            return Err(match (&self.status.waiting_for, &self.status.last_error) {
                (Some(app), _) => format!("Waiting for {app}"),
                (None, Some(e)) => e.clone(),
                (None, None) => "Replay buffer is not active".to_string(),
            });
        };
        let ffmpeg = self.ffmpeg.clone().ok_or("ffmpeg.exe not found")?;
        let game = game_override.unwrap_or_else(|| self.game_for(&replay.source));
        let job = SaveJob {
            source: SaveSource::Replay(replay.session.replay_handle()),
            dest: self.clip_path(&game),
            game,
            config: self.config.clone(),
            ffmpeg,
        };
        self.saving = true;
        Ok(job)
    }

    fn finish_save(&mut self, replay: bool, error: Option<String>) {
        if replay {
            self.saving = false;
        }
        match error {
            None => self.status.library_version += 1,
            Some(e) => self.status.last_error = Some(e),
        }
    }

    /// Keeps the reported state in line with what's actually running.
    fn sync_state(&mut self) {
        self.status.state = if self.recording.is_some() {
            CaptureState::Recording
        } else if self.replay.is_some() {
            CaptureState::Buffering
        } else if self.status.waiting_for.is_none() && self.status.last_error.is_some() {
            CaptureState::Error
        } else {
            CaptureState::Idle
        };
        if self.recording.is_none() {
            self.status.recording_elapsed_secs = 0;
        }
    }

    fn open_session(
        &self,
        source: &ResolvedSource,
        mode: CaptureOutputMode,
    ) -> Result<(CaptureSession, SourceSize), String> {
        let paths = self.ffmpeg.as_ref().ok_or("ffmpeg.exe not found")?;
        let video = WgcCapture::for_target(source.target, self.config.fps)
            .map_err(|e| format!("Couldn't capture {}: {}", source.label, e.message()))?;
        let size = video.source_size();
        let mic: Option<Box<dyn metal_core::traits::AudioBackend>> = if self.config.mic_enabled {
            Some(Box::new(WasapiAudioCapture::new_microphone(48_000)))
        } else {
            None
        };
        let session = CaptureSession::start(
            paths,
            Box::new(video),
            Box::new(WasapiAudioCapture::new_loopback(48_000)),
            mic,
            self.status.encoder,
            self.config.resolution,
            self.config.video_bitrate_kbps,
            self.config.buffer_seconds,
            mode,
        )
        .map_err(|e| e.to_string())?;
        Ok((session, size))
    }

    fn restart_replay(&mut self) {
        if let Some(old) = self.replay.take() {
            old.session.stop();
        }
        self.status.buffer_fragments = 0;
        self.retry_at = None;
        self.start_replay();
    }

    fn start_replay(&mut self) {
        if self.replay.is_some() {
            return;
        }
        let auto_off = self.config.capture_source == CaptureSource::Auto
            && !self.config.auto_capture_games;
        let resolution = if auto_off {
            Resolution::Waiting("Auto-Capture to be turned on".into())
        } else {
            resolve_capture_source(&self.config.capture_source, &self.detector)
        };
        let source = match resolution {
            Resolution::Ready(source) => source,
            Resolution::Waiting(app) => {
                if self.status.waiting_for.as_ref() != Some(&app) {
                    tracing::info!("Replay is waiting for {app}");
                }
                self.status.active_source_label = None;
                self.status.waiting_for = Some(app);
                self.sync_state();
                return;
            }
        };
        self.status.waiting_for = None;
        self.status.active_source_label = Some(source.label.clone());
        tracing::info!(
            "Starting replay buffer: {:?} ({}), encoder={:?}, {}fps, {}s",
            source.target,
            source.label,
            self.status.encoder,
            self.config.fps,
            self.config.buffer_seconds
        );
        match self.open_session(&source, CaptureOutputMode::FragmentedStdout) {
            Ok((session, size)) => {
                self.replay = Some(Replay {
                    session,
                    source,
                    started_size: size.get(),
                    size,
                    resized: None,
                });
                self.status.last_error = None;
                self.retry_at = None;
            }
            Err(e) => {
                tracing::error!("Replay buffer failed to start: {e}");
                self.status.last_error = Some(e);
                self.retry_at = Some(Instant::now() + RETRY_DELAY);
            }
        }
        self.sync_state();
    }

    /// Once a second: follow the source as windows open, close and change size.
    fn maintain_replay(&mut self) {
        let Some(replay) = self.replay.as_mut() else {
            if self.ffmpeg.is_some() && self.retry_at.is_none_or(|at| Instant::now() >= at) {
                self.start_replay();
            }
            return;
        };
        self.status.buffer_fragments = replay.session.fragment_count();

        if replay.session.source_closed() {
            tracing::info!("{} closed", replay.source.label);
            self.restart_replay();
            return;
        }
        if let Some(log) = replay.session.encoder_failure() {
            tracing::error!("Replay encoder stopped: {log}");
            if let Some(old) = self.replay.take() {
                old.session.stop();
            }
            self.status.last_error = Some(format!("Replay stopped: {log}"));
            self.retry_at = Some(Instant::now() + RETRY_DELAY);
            self.sync_state();
            return;
        }

        // A resized source is scaled to fit. If it stays that way, start over at its real size.
        let size = replay.size.get();
        if size == replay.started_size {
            replay.resized = None;
        } else {
            match replay.resized {
                Some((seen, since)) if seen == size => {
                    let minimized = matches!(
                        replay.source.target,
                        CaptureTarget::Window(hwnd) if is_window_minimized(hwnd)
                    );
                    if since.elapsed() >= RESIZE_SETTLE && !self.saving && !minimized {
                        tracing::info!("Source is now {}x{}; restarting replay", size.0, size.1);
                        self.restart_replay();
                    }
                }
                _ => replay.resized = Some((size, Instant::now())),
            }
        }
    }

    fn start_recording(&mut self, game_override: Option<String>) -> Result<IpcResponse, String> {
        if self.recording.is_some() {
            return Err("Already recording".into());
        }
        let source = match resolve_capture_source(&self.config.capture_source, &self.detector) {
            Resolution::Ready(source) => source,
            Resolution::Waiting(app) => return Err(format!("Waiting for {app}")),
        };
        let game = game_override.unwrap_or_else(|| self.game_for(&source));
        let dest = self.clip_path(&game);
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
        }
        let mode = CaptureOutputMode::DirectFile(recording_work_path(&dest));
        let (session, _) = self.open_session(&source, mode)?;
        tracing::info!("Recording {} to {}", source.label, dest.display());
        let path = dest.to_string_lossy().into_owned();
        self.recording = Some(Recording {
            session,
            dest,
            game,
            started: Instant::now(),
        });
        self.sync_state();
        Ok(IpcResponse::RecordingStarted { path })
    }

    fn end_recording(&mut self) -> Option<SaveJob> {
        let ffmpeg = self.ffmpeg.clone()?;
        let rec = self.recording.take()?;
        self.sync_state();
        Some(SaveJob {
            source: SaveSource::Recording(rec.session, rec.started.elapsed()),
            dest: rec.dest,
            game: rec.game,
            config: self.config.clone(),
            ffmpeg,
        })
    }
}

/// Runs a save on its own thread and reports back through the event loop.
fn save_in_background(job: SaveJob, tx: &std::sync::mpsc::Sender<DaemonEvent>) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        let replay = matches!(job.source, SaveSource::Replay(_));
        let error = job.run().err();
        let _ = tx.send(DaemonEvent::SaveFinished { replay, error });
    });
}

/// Finishes recordings that a crash or shutdown interrupted.
fn recover_recordings(found: Vec<PathBuf>, clips_dir: &Path, ffmpeg: &FfmpegPaths, fps: u32) {
    for raw in found {
        let stem = raw.file_stem().and_then(|s| s.to_str()).unwrap_or("Recording");
        let dir = raw.parent().unwrap_or(clips_dir);
        let dest = resolve_unique_path(dir, stem, "mp4");
        if let Err(e) = finalize_recording(&ffmpeg.ffmpeg, &raw, &dest) {
            tracing::warn!("Couldn't recover {}: {e}", raw.display());
            continue;
        }
        let modified = std::fs::metadata(&dest).and_then(|m| m.modified());
        let mut clip = ClipMetadata {
            id: uuid::Uuid::new_v4().to_string(),
            title: stem.to_string(),
            game: dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Desktop")
                .to_string(),
            created_at: modified.map_or_else(|_| Utc::now(), Into::into),
            duration_secs: 0.0,
            width: 1920,
            height: 1080,
            fps,
            size_bytes: std::fs::metadata(&dest).map_or(0, |m| m.len()),
            file_path: dest,
            thumbnail_path: None,
            has_mic_track: false,
            is_full_recording: true,
            audio_mix: AudioMix::default(),
        };
        describe_clip(&mut clip, ffmpeg);
        let _ = FsLibraryStore::new(clips_dir.to_path_buf()).save_sidecar(&clip);
        tracing::info!("Recovered recording {}", clip.file_path.display());
    }
}

fn spawn_toast(title: &str, subtitle: &str, hotkey: &str, failed: bool) {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("metal-toast.exe")));
    let Some(toast_exe) = exe.filter(|p| p.is_file()) else {
        tracing::warn!("metal-toast.exe not found alongside metal-daemon.exe");
        return;
    };
    match Command::new(toast_exe)
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "--title",
            title,
            "--subtitle",
            subtitle,
            "--hotkey",
            hotkey,
        ])
        .args(failed.then_some("--failed"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => tracing::info!("Spawned toast notification: {title}: {subtitle}"),
        Err(e) => tracing::warn!("Failed to spawn metal-toast.exe: {e}"),
    }
}

fn main() {
    init_logging();

    let mut pipe_name = IPC_PIPE_NAME.to_string();
    let mut skip_mutex = false;
    let mut list_targets_only = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--pipe" => {
                if let Some(v) = args.next() {
                    pipe_name = v;
                    skip_mutex = true;
                }
            }
            "--list-targets" => {
                list_targets_only = true;
            }
            _ => {}
        }
    }

    let cfg_path = default_config_path();
    let config = AppConfig::load_or_default(&cfg_path).unwrap_or_default();
    let detector = GameDetector::from_embedded(&config.custom_game_exes);

    if list_targets_only {
        let targets = enumerate_targets(&detector);
        if let Ok(json) = serde_json::to_string_pretty(&targets) {
            println!("{json}");
        }
        return;
    }

    let mutex_handle = if !skip_mutex {
        let wide: Vec<u16> = DAEMON_MUTEX_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let h = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            tracing::info!("metal-daemon already running; exiting");
            return;
        }
        h.ok()
    } else {
        None
    };

    tracing::info!(
        "metal-daemon v{} starting on pipe {pipe_name}",
        env!("CARGO_PKG_VERSION")
    );

    let ffmpeg = discover_ffmpeg().ok();
    if let Some(ref p) = ffmpeg {
        tracing::info!("Found ffmpeg at {}", p.ffmpeg.display());
    } else {
        tracing::error!("ffmpeg.exe not found!");
    }

    let encoder = ffmpeg
        .as_ref()
        .map(|p| pick_best_encoder(p, config.encoder_override))
        .unwrap_or(EncoderKind::CpuX264);

    let status = CaptureStatus {
        encoder,
        buffer_seconds: config.buffer_seconds,
        fps: config.fps,
        resolution: config.resolution,
        ..CaptureStatus::default()
    };

    let unfinished = find_unfinished_recordings(&config.clips_dir);
    let recovery = ffmpeg.clone().filter(|_| !unfinished.is_empty());

    let state = Arc::new(Mutex::new(DaemonState {
        config: config.clone(),
        status,
        ffmpeg,
        detector,
        replay: None,
        recording: None,
        retry_at: None,
        saving: false,
    }));

    // Start the replay buffer immediately so F8 works as soon as the daemon launches.
    {
        let mut st = state.lock().unwrap();
        if st.ffmpeg.is_none() {
            st.status.last_error = Some("ffmpeg.exe not found".into());
            st.sync_state();
        } else {
            st.start_replay();
        }
    }

    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let event_loop = Arc::new(Mutex::new(WinEventLoopHandle::spawn(
        ev_tx.clone(),
        config.clip_hotkey.clone(),
        config.record_hotkey.clone(),
    )));

    if let Some(paths) = recovery {
        let (dir, fps, tx) = (config.clips_dir.clone(), config.fps, ev_tx.clone());
        std::thread::spawn(move || {
            recover_recordings(unfinished, &dir, &paths, fps);
            let _ = tx.send(DaemonEvent::SaveFinished {
                replay: false,
                error: None,
            });
        });
    }

    let stop = Arc::new(AtomicBool::new(false));
    let ev_tx_jobs = ev_tx.clone();
    let state_ev = Arc::clone(&state);
    let stop_ev = Arc::clone(&stop);
    let ev_thread = std::thread::spawn(move || {
        while !stop_ev.load(Ordering::Relaxed) {
            let Ok(ev) = ev_rx.recv_timeout(std::time::Duration::from_millis(250)) else {
                continue;
            };
            let mut st = state_ev.lock().unwrap();
            match ev {
                DaemonEvent::ForegroundChanged { exe } => {
                    // Cleared when something else comes to the front, or later clips of the
                    // desktop would still be named after the game.
                    st.status.active_game = st.detector.lookup_exe(&exe).map(str::to_string);
                    st.status.active_exe = Some(exe);
                }
                DaemonEvent::HotkeyRegistration {
                    clip_ok,
                    clip_error,
                    record_ok,
                    record_error,
                } => {
                    st.status.clip_hotkey_ok = clip_ok;
                    st.status.clip_hotkey_error = clip_error;
                    st.status.record_hotkey_ok = record_ok;
                    st.status.record_hotkey_error = record_error;
                }
                DaemonEvent::HotkeySaveClip => {
                    tracing::info!("Clip hotkey pressed ({})", st.config.clip_hotkey);
                    if st.saving {
                        continue;
                    }
                    match st.begin_save(None) {
                        Ok(job) => save_in_background(job, &ev_tx_jobs),
                        Err(e) => {
                            tracing::error!("Clip not saved: {e}");
                            if st.config.toast_enabled {
                                spawn_toast("Clip Not Saved", &e, &st.config.clip_hotkey, true);
                            }
                        }
                    }
                }
                DaemonEvent::HotkeyToggleRecord => {
                    tracing::info!("Record hotkey pressed ({})", st.config.record_hotkey);
                    if let Some(job) = st.end_recording() {
                        save_in_background(job, &ev_tx_jobs);
                    } else if let Err(e) = st.start_recording(None) {
                        tracing::error!("Recording didn't start: {e}");
                        if st.config.toast_enabled {
                            spawn_toast("Recording Didn't Start", &e, &st.config.record_hotkey, true);
                        }
                    }
                }
                DaemonEvent::SaveFinished { replay, error } => {
                    st.finish_save(replay, error);
                    st.sync_state();
                }
                DaemonEvent::Tick => {
                    st.maintain_replay();
                    let ended = st.recording.as_ref().is_some_and(|r| {
                        r.session.source_closed() || r.session.encoder_failure().is_some()
                    });
                    if ended {
                        // Save what was recorded up to here.
                        if let Some(job) = st.end_recording() {
                            save_in_background(job, &ev_tx_jobs);
                        }
                    }
                    if let Some(rec) = &st.recording {
                        st.status.recording_elapsed_secs = rec.started.elapsed().as_secs();
                    }
                }
            }
        }
    });

    let state_ipc = Arc::clone(&state);
    let event_loop_ipc = Arc::clone(&event_loop);
    let ev_tx_ipc = ev_tx;
    run_ipc_server(&pipe_name, Arc::clone(&stop), move |req| {
        let mut st = state_ipc.lock().unwrap();
        match req {
            IpcRequest::Ping => IpcResponse::Pong {
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            IpcRequest::GetStatus => {
                if let Some(replay) = &st.replay {
                    st.status.buffer_fragments = replay.session.fragment_count();
                }
                IpcResponse::Status {
                    status: st.status.clone(),
                }
            }
            IpcRequest::ListTargets => IpcResponse::Targets {
                targets: enumerate_targets(&st.detector),
            },
            IpcRequest::SaveClip { game_override } => {
                let job = match st.begin_save(game_override) {
                    Ok(job) => job,
                    Err(message) => return IpcResponse::Error { message },
                };
                drop(st);
                let result = job.run();
                let mut st = state_ipc.lock().unwrap();
                st.finish_save(true, result.as_ref().err().cloned());
                match result {
                    Ok(clip) => IpcResponse::ClipSaved {
                        clip: Box::new(clip),
                    },
                    Err(message) => IpcResponse::Error { message },
                }
            }
            IpcRequest::StartRecording { game_override } => st
                .start_recording(game_override)
                .unwrap_or_else(|message| IpcResponse::Error { message }),
            IpcRequest::StopRecording => {
                let Some(job) = st.end_recording() else {
                    return IpcResponse::Error {
                        message: "No active recording".into(),
                    };
                };
                drop(st);
                let result = job.run();
                let mut st = state_ipc.lock().unwrap();
                st.finish_save(false, result.as_ref().err().cloned());
                match result {
                    Ok(clip) => IpcResponse::RecordingStopped {
                        clip: Box::new(clip),
                    },
                    Err(message) => IpcResponse::Error { message },
                }
            }
            IpcRequest::UpdateConfig { config } => {
                let encoder_changed = st.config.encoder_override != config.encoder_override;
                let needs_restart_replay = encoder_changed
                    || st.config.auto_capture_games != config.auto_capture_games
                    || st.config.capture_source != config.capture_source
                    || st.config.fps != config.fps
                    || st.config.resolution != config.resolution
                    || st.config.video_bitrate_kbps != config.video_bitrate_kbps
                    || st.config.buffer_seconds != config.buffer_seconds
                    || st.config.mic_enabled != config.mic_enabled;
                let needs_restart_hotkeys = st.config.clip_hotkey != config.clip_hotkey
                    || st.config.record_hotkey != config.record_hotkey;

                st.detector = GameDetector::from_embedded(&config.custom_game_exes);
                st.status.buffer_seconds = config.buffer_seconds;
                st.status.fps = config.fps;
                st.status.resolution = config.resolution;
                st.config = *config;

                if encoder_changed {
                    if let Some(paths) = st.ffmpeg.clone() {
                        st.status.encoder =
                            pick_best_encoder(&paths, st.config.encoder_override);
                    }
                }
                if needs_restart_replay {
                    st.restart_replay();
                }
                if needs_restart_hotkeys {
                    let clip_hk = st.config.clip_hotkey.clone();
                    let rec_hk = st.config.record_hotkey.clone();
                    drop(st);
                    if let Ok(mut el) = event_loop_ipc.lock() {
                        el.stop();
                        *el = WinEventLoopHandle::spawn(ev_tx_ipc.clone(), clip_hk, rec_hk);
                    }
                }
                IpcResponse::Ok
            }
            IpcRequest::Shutdown => {
                if let Some(replay) = st.replay.take() {
                    replay.session.stop();
                }
                let job = st.end_recording();
                drop(st);
                if let Some(job) = job {
                    let _ = job.run();
                }
                IpcResponse::Ok
            }
        }
    });

    if let Ok(mut el) = event_loop.lock() {
        el.stop();
    }
    let _ = ev_thread.join();
    if let Some(h) = mutex_handle {
        unsafe {
            let _ = CloseHandle(h);
        }
    }
}
