#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::Utc;
use metal_core::brand::{DAEMON_MUTEX_NAME, IPC_PIPE_NAME};
use metal_core::config::{default_config_path, AppConfig};
use metal_core::games::GameDetector;
use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioMix, CaptureState, CaptureStatus, ClipMetadata, EncoderKind};
use metal_core::sanitize::{build_clip_filename, sanitize_filename_segment};
use metal_core::traits::LibraryStore;
use metal_daemon::ipc_server::run_ipc_server;
use metal_daemon::recorder::CaptureSession;
use metal_daemon::targets::{enumerate_targets, resolve_capture_source};
use metal_daemon::wasapi::WasapiAudioCapture;
use metal_daemon::wgc::WgcCapture;
use metal_daemon::win_events::{DaemonEvent, WinEventLoopHandle};
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::job_object::{JobObject, CREATE_NO_WINDOW};
use metal_ffmpeg::pipeline::CaptureOutputMode;
use metal_ffmpeg::probe::{pick_best_encoder, probe_media};
use metal_ffmpeg::thumbnail::generate_thumbnail;
use std::fs::OpenOptions;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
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

struct DaemonState {
    config: AppConfig,
    status: CaptureStatus,
    ffmpeg: Option<FfmpegPaths>,
    detector: GameDetector,
    ring_session: Option<CaptureSession>,
    record_session: Option<(CaptureSession, PathBuf, String, std::time::Instant)>,
}

impl DaemonState {
    fn save_clip(&mut self, game_override: Option<String>) -> Result<ClipMetadata, String> {
        let session = self
            .ring_session
            .as_ref()
            .ok_or_else(|| "Replay buffer is not active".to_string())?;
        let game = game_override
            .or_else(|| self.status.active_game.clone())
            .unwrap_or_else(|| "Desktop".to_string());
        let game_dir = self
            .config
            .clips_dir
            .join(sanitize_filename_segment(&game));
        let filename = build_clip_filename(&game, chrono::Local::now());
        let dest = game_dir.join(&filename);
        let size_bytes = session.flush_clip(&dest).map_err(|e| e.to_string())?;
        tracing::info!("Saved replay clip: {} ({} bytes)", dest.display(), size_bytes);

        let mut duration_secs = f64::from(self.config.buffer_seconds);
        let mut width = 1920;
        let mut height = 1080;
        let mut fps = self.config.fps;
        let mut has_mic_track = self.config.mic_enabled;
        let mut thumb_path = None;

        if let Some(paths) = &self.ffmpeg {
            if let Ok(probe) = probe_media(paths, &dest) {
                duration_secs = probe.duration_secs;
                width = probe.width;
                height = probe.height;
                fps = probe.fps;
                has_mic_track = probe.audio_streams >= 2;
            }
            if let Ok(job) = JobObject::new() {
                let t = FsLibraryStore::thumbnail_path_for(&dest);
                if generate_thumbnail(paths, &job, &dest, &t, (duration_secs * 0.1).min(2.0)).is_ok()
                {
                    thumb_path = Some(t);
                }
            }
        }

        let clip = ClipMetadata {
            id: uuid::Uuid::new_v4().to_string(),
            title: dest
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Clip")
                .to_string(),
            game: game.clone(),
            created_at: Utc::now(),
            duration_secs,
            width,
            height,
            fps,
            size_bytes,
            file_path: dest,
            thumbnail_path: thumb_path,
            has_mic_track,
            is_full_recording: false,
            audio_mix: AudioMix::default(),
        };

        let store = FsLibraryStore::new(self.config.clips_dir.clone());
        let _ = store.save_sidecar(&clip);
        if let Some(cap_gb) = self.config.storage_cap_gb {
            let _ = store.enforce_storage_cap(u64::from(cap_gb) * 1024 * 1024 * 1024);
        }

        if self.config.toast_enabled {
            spawn_toast(&game, duration_secs, &self.config.clip_hotkey);
        }

        Ok(clip)
    }

    fn restart_ring(&mut self) {
        if let Some(old) = self.ring_session.take() {
            old.stop();
        }
        self.status.buffer_fragments = 0;
        self.start_ring_if_needed();
    }

    fn start_ring_if_needed(&mut self) {
        if self.ring_session.is_some() {
            return;
        }
        let Some(paths) = &self.ffmpeg else {
            self.status.state = CaptureState::Error;
            self.status.last_error = Some("ffmpeg.exe not found".into());
            tracing::error!("Cannot start replay buffer: ffmpeg.exe not found");
            return;
        };

        let (target, source_label, resolved_game) = resolve_capture_source(
            &self.config.capture_source,
            &self.detector,
            self.status.active_game.as_deref(),
        );
        self.status.active_source_label = Some(source_label.clone());
        if self.status.active_game.is_none() {
            self.status.active_game = Some(resolved_game);
        }
        tracing::info!(
            "Starting replay ring buffer: target={target:?} ({source_label}), encoder={:?}, {}fps, {}s",
            self.status.encoder,
            self.config.fps,
            self.config.buffer_seconds
        );

        let video = Box::new(WgcCapture::for_target(target, self.config.fps));
        let game_audio = Box::new(WasapiAudioCapture::new_loopback(48_000));
        let mic_audio: Option<Box<dyn metal_core::traits::AudioBackend>> = if self.config.mic_enabled
        {
            Some(Box::new(WasapiAudioCapture::new_microphone(48_000)))
        } else {
            None
        };
        match CaptureSession::start(
            paths,
            video,
            game_audio,
            mic_audio,
            self.status.encoder,
            self.config.resolution,
            self.config.video_bitrate_kbps,
            self.config.buffer_seconds,
            CaptureOutputMode::FragmentedStdout,
        ) {
            Ok(session) => {
                self.ring_session = Some(session);
                self.status.state = CaptureState::Buffering;
                self.status.last_error = None;
                tracing::info!("Replay ring buffer started successfully");
            }
            Err(e) => {
                let msg = e.to_string();
                tracing::error!("Failed to start replay ring buffer: {msg}");
                self.status.state = CaptureState::Error;
                self.status.last_error = Some(msg);
            }
        }
    }

    fn toggle_recording(&mut self) -> Result<IpcResponse, String> {
        if let Some((session, dest, game, started)) = self.record_session.take() {
            session.stop();
            self.status.state = if self.ring_session.is_some() {
                CaptureState::Buffering
            } else {
                CaptureState::Idle
            };
            self.status.recording_elapsed_secs = 0;
            let size_bytes = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
            let clip = ClipMetadata {
                id: uuid::Uuid::new_v4().to_string(),
                title: dest
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Recording")
                    .to_string(),
                game,
                created_at: Utc::now(),
                duration_secs: started.elapsed().as_secs_f64(),
                width: 1920,
                height: 1080,
                fps: self.config.fps,
                size_bytes,
                file_path: dest,
                thumbnail_path: None,
                has_mic_track: self.config.mic_enabled,
                is_full_recording: true,
                audio_mix: AudioMix::default(),
            };
            let store = FsLibraryStore::new(self.config.clips_dir.clone());
            let _ = store.save_sidecar(&clip);
            Ok(IpcResponse::RecordingStopped {
                clip: Box::new(clip),
            })
        } else {
            self.start_recording(None)
        }
    }

    fn start_recording(&mut self, game_override: Option<String>) -> Result<IpcResponse, String> {
        let (target, source_label, resolved_game) = resolve_capture_source(
            &self.config.capture_source,
            &self.detector,
            self.status.active_game.as_deref(),
        );
        self.status.active_source_label = Some(source_label);
        let game = game_override.unwrap_or(resolved_game);
        let dest = self
            .config
            .clips_dir
            .join(sanitize_filename_segment(&game))
            .join(build_clip_filename(&game, chrono::Local::now()));
        let paths = self
            .ffmpeg
            .clone()
            .ok_or_else(|| "ffmpeg.exe not found".to_string())?;
        let video = Box::new(WgcCapture::for_target(target, self.config.fps));
        let game_audio = Box::new(WasapiAudioCapture::new_loopback(48_000));
        let mic_audio: Option<Box<dyn metal_core::traits::AudioBackend>> = if self.config.mic_enabled
        {
            Some(Box::new(WasapiAudioCapture::new_microphone(48_000)))
        } else {
            None
        };
        let session = CaptureSession::start(
            &paths,
            video,
            game_audio,
            mic_audio,
            self.status.encoder,
            self.config.resolution,
            self.config.video_bitrate_kbps,
            self.config.buffer_seconds,
            CaptureOutputMode::DirectFile(dest.clone()),
        )
        .map_err(|e| e.to_string())?;
        let path_str = dest.to_string_lossy().into_owned();
        self.record_session = Some((session, dest, game, std::time::Instant::now()));
        self.status.state = CaptureState::Recording;
        self.status.recording_elapsed_secs = 0;
        Ok(IpcResponse::RecordingStarted { path: path_str })
    }
}

fn spawn_toast(game: &str, duration_secs: f64, hotkey: &str) {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("metal-toast.exe")));
    let Some(toast_exe) = exe.filter(|p| p.is_file()) else {
        tracing::warn!("metal-toast.exe not found alongside metal-daemon.exe");
        return;
    };
    let mins = (duration_secs as u64) / 60;
    let secs = (duration_secs as u64) % 60;
    let subtitle = format!("{mins}:{secs:02} • {game}");
    match Command::new(toast_exe)
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "--title",
            "Clip Saved",
            "--subtitle",
            &subtitle,
            "--hotkey",
            hotkey,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => tracing::info!("Spawned toast notification: {subtitle}"),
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
        state: CaptureState::Idle,
        active_game: None,
        active_exe: None,
        active_source_label: None,
        encoder,
        buffer_seconds: config.buffer_seconds,
        buffer_fragments: 0,
        fps: config.fps,
        resolution: config.resolution,
        recording_elapsed_secs: 0,
        clip_hotkey_ok: false,
        clip_hotkey_error: None,
        record_hotkey_ok: false,
        record_hotkey_error: None,
        last_error: None,
    };

    let state = Arc::new(Mutex::new(DaemonState {
        config: config.clone(),
        status,
        ffmpeg,
        detector,
        ring_session: None,
        record_session: None,
    }));

    // Start the replay ring buffer immediately so F8 works as soon as daemon launches.
    {
        let mut st = state.lock().unwrap();
        st.start_ring_if_needed();
    }

    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let event_loop = Arc::new(Mutex::new(WinEventLoopHandle::spawn(
        ev_tx.clone(),
        config.clip_hotkey.clone(),
        config.record_hotkey.clone(),
    )));

    let stop = Arc::new(AtomicBool::new(false));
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
                    if let Some(game) = st.detector.lookup_exe(&exe).map(str::to_string) {
                        let changed = st.status.active_exe.as_deref() != Some(exe.as_str());
                        st.status.active_game = Some(game);
                        st.status.active_exe = Some(exe);
                        if st.config.auto_capture_games && (st.ring_session.is_none() || changed) {
                            st.start_ring_if_needed();
                        }
                    }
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
                    if let Err(err) = st.save_clip(None) {
                        tracing::error!("Clip hotkey save failed: {err}");
                        st.status.last_error = Some(err);
                    }
                }
                DaemonEvent::HotkeyToggleRecord => {
                    tracing::info!("Record hotkey pressed ({})", st.config.record_hotkey);
                    if let Err(err) = st.toggle_recording() {
                        tracing::error!("Record hotkey toggle failed: {err}");
                        st.status.last_error = Some(err);
                    }
                }
                DaemonEvent::Tick => {
                    if let Some(ref s) = st.ring_session {
                        st.status.buffer_fragments = s.fragment_count();
                    }
                    if let Some((_, _, _, started)) = &st.record_session {
                        st.status.recording_elapsed_secs = started.elapsed().as_secs();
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
                if let Some(ref s) = st.ring_session {
                    st.status.buffer_fragments = s.fragment_count();
                }
                IpcResponse::Status {
                    status: st.status.clone(),
                }
            }
            IpcRequest::ListTargets => IpcResponse::Targets {
                targets: enumerate_targets(&st.detector),
            },
            IpcRequest::SaveClip { game_override } => match st.save_clip(game_override) {
                Ok(clip) => IpcResponse::ClipSaved {
                    clip: Box::new(clip),
                },
                Err(message) => {
                    tracing::error!("IPC SaveClip failed: {message}");
                    st.status.last_error = Some(message.clone());
                    IpcResponse::Error { message }
                }
            },
            IpcRequest::StartRecording { game_override } => match st.start_recording(game_override)
            {
                Ok(resp) => resp,
                Err(message) => IpcResponse::Error { message },
            },
            IpcRequest::StopRecording => {
                if st.record_session.is_some() {
                    match st.toggle_recording() {
                        Ok(resp) => resp,
                        Err(message) => IpcResponse::Error { message },
                    }
                } else {
                    IpcResponse::Error {
                        message: "No active recording".into(),
                    }
                }
            }
            IpcRequest::UpdateConfig { config } => {
                let needs_restart_ring = st.config.capture_source != config.capture_source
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

                if needs_restart_ring {
                    st.restart_ring();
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
                if let Some(session) = st.ring_session.take() {
                    session.stop();
                }
                if let Some((session, _, _, _)) = st.record_session.take() {
                    session.stop();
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
