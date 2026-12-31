#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use metal_cloud::secrets::SecretStore;
use metal_core::brand::{DAEMON_MUTEX_NAME, IPC_PIPE_NAME};
use metal_core::config::{default_config_path, AppConfig};
use metal_core::games::GameDetector;
use metal_core::hotkeys::HotkeyAction;
use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::models::{CaptureStatus, DriveActivity, DriveStatus, EncoderKind};
use metal_core::sounds::{self, Sound};
use metal_daemon::discord::{self, Poster};
use metal_daemon::engine::{recover_recordings, notify, Engine, SaveJob};
use metal_daemon::game_events::{watch_screen, GameEvents};
use metal_daemon::hud::Hud;
use metal_daemon::ipc_server::run_ipc_server;
use metal_daemon::recorder::find_unfinished_recordings;
use metal_daemon::targets::{enumerate_targets, is_current_process_elevated};
use metal_daemon::uploader::{game_or_full_screen, google_drive, News, Setup, Uploader};
use metal_daemon::win_events::{DaemonEvent, WinEventLoopHandle};
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ffmpeg::probe::pick_best_encoder;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS,
};
use windows::Win32::System::Threading::CreateMutexW;

fn init_logging(config_path: &Path) {
    let log_path = config_path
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

static SAVES: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());

/// Runs a save on its own thread and reports back through the event loop.
fn save_in_background(job: SaveJob, tx: &std::sync::mpsc::Sender<DaemonEvent>) {
    let replay = job.is_replay();
    in_background(replay, tx, move || job.run().err());
}

fn in_background(
    replay: bool,
    tx: &std::sync::mpsc::Sender<DaemonEvent>,
    work: impl FnOnce() -> Option<String> + Send + 'static,
) {
    let tx = tx.clone();
    let save = std::thread::spawn(move || {
        let error = work();
        let _ = tx.send(DaemonEvent::SaveFinished { replay, error });
    });
    let mut saves = SAVES.lock().unwrap();
    saves.retain(|s| !s.is_finished());
    saves.push(save);
}

fn listen_for_command(engine: &Engine, tx: &std::sync::mpsc::Sender<DaemonEvent>) {
    let tx = tx.clone();
    engine.voice_clip.configure(&engine.config, move || {
        let _ = tx.send(DaemonEvent::VoiceClip);
    });
}

/// Why uploads have to wait, completing "Waiting …".
fn playing_or_recording(is_recording: &AtomicBool, detector: &GameDetector) -> Option<String> {
    if is_recording.load(Ordering::SeqCst) {
        return Some("until your recording ends".into());
    }
    game_or_full_screen(detector)
}

fn hotkeys(config: &AppConfig) -> [String; HotkeyAction::ALL.len()] {
    HotkeyAction::ALL.map(|a| a.key(config).to_string())
}

fn main() {
    let mut cfg_path = default_config_path();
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
            // Keeps a test recorder away from the real settings, clips and log.
            "--config" => {
                if let Some(v) = args.next() {
                    cfg_path = PathBuf::from(v);
                }
            }
            // Logs how long each step of capturing a frame takes. See docs/capture-timing.md.
            "--time-capture" => metal_daemon::capture_timing::enable(),
            "--list-targets" => {
                list_targets_only = true;
            }
            _ => {}
        }
    }

    init_logging(&cfg_path);
    let (config, unreadable) = AppConfig::load_or_recover(&cfg_path);

    if list_targets_only {
        let detector = GameDetector::from_embedded(&config.custom_game_exes);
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
        match h {
            Ok(handle) if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS => {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                tracing::info!("metal-daemon already running; exiting");
                return;
            }
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                tracing::info!("metal-daemon already running as Administrator; exiting");
                return;
            }
            Ok(handle) => Some(handle),
            Err(_) => None,
        }
    } else {
        None
    };

    let daemon_elevated = is_current_process_elevated();
    tracing::info!(
        "metal-daemon v{} starting on pipe {pipe_name} ({})",
        env!("CARGO_PKG_VERSION"),
        if daemon_elevated { "Administrator" } else { "standard user" }
    );

    if let Some(backup) = unreadable {
        tracing::warn!("Settings unreadable, using defaults. Kept a copy at {}", backup.display());
    }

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
        daemon_elevated,
        ..CaptureStatus::default()
    };

    let unfinished = find_unfinished_recordings(&config.clips_dir);
    let recovery = ffmpeg.clone().filter(|_| !unfinished.is_empty());

    let state_path = metal_cloud::state::state_path(&cfg_path);
    let mut engine = Engine::new(config.clone(), status, ffmpeg.clone());
    engine.cloud_state = Some(state_path.clone());
    let recording = Arc::clone(&engine.is_recording);
    let poster = Poster::start(discord::Setup {
        config_path: cfg_path.clone(),
        config: config.clone(),
        ffmpeg: ffmpeg.clone(),
        secrets: SecretStore::for_config(&cfg_path),
        busy: Box::new(move |detector| playing_or_recording(&recording, detector)),
        check_every: std::time::Duration::from_secs(5),
        announce: Box::new(|config, title, why| notify(config, Sound::Failed, title, why, "")),
    });
    engine.discord = Some(poster.new_clips());
    engine.voice_clip.set_print_path(metal_core::voice_match::print_path(&cfg_path));
    let is_recording = Arc::clone(&engine.is_recording);
    let webcam = Arc::clone(&engine.webcam);
    let state = Arc::new(Mutex::new(engine));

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
    listen_for_command(&state.lock().unwrap(), &ev_tx);
    let event_loop = Arc::new(Mutex::new(WinEventLoopHandle::spawn(
        ev_tx.clone(),
        hotkeys(&config),
    )));

    let game_tx = ev_tx.clone();
    let maps = Arc::clone(&state.lock().unwrap().maps);
    let game_events = GameEvents::new(maps, move |event| {
        let _ = game_tx.send(DaemonEvent::Game(event));
    });
    game_events.configure(&config.auto_clip);
    let (sighting, sight_tx) = (Arc::clone(&state.lock().unwrap().sighting), ev_tx.clone());
    std::thread::spawn(move || {
        watch_screen(&sighting, &|event| {
            let _ = sight_tx.send(DaemonEvent::Game(event));
        })
    });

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
                DaemonEvent::ForegroundChanged { exe, pid, elevated } => {
                    st.foreground_changed_with_elevation(exe, pid, elevated);
                }
                DaemonEvent::HotkeyRegistration(errors) => {
                    let error = |action| {
                        errors.iter().find(|(a, _)| *a == action).map(|(_, e)| e.clone())
                    };
                    st.status.clip_hotkey_error = error(HotkeyAction::SaveClip);
                    st.status.clip_hotkey_ok = st.status.clip_hotkey_error.is_none();
                    st.status.record_hotkey_error = error(HotkeyAction::ToggleRecording);
                    st.status.record_hotkey_ok = st.status.record_hotkey_error.is_none();
                    st.status.hotkey_errors = errors;
                }
                DaemonEvent::Hotkey(HotkeyAction::Bookmark) => {
                    let result = st.add_event("bookmark", "hotkey", "");
                    let key = &st.config.bookmark_hotkey;
                    match result {
                        Ok(at) => {
                            let detail = match at.map(|at| at.as_secs()) {
                                Some(secs) => {
                                    let n = st.status.bookmarks;
                                    format!("Bookmark {n} at {}:{:02}", secs / 60, secs % 60)
                                }
                                None => "Marked for your next clip".to_string(),
                            };
                            tracing::info!("{detail}");
                            notify(&st.config, Sound::Bookmark, "Bookmark Added", &detail, key);
                        }
                        Err(e) => {
                            tracing::info!("Bookmark not added: {e}");
                            notify(&st.config, Sound::Failed, "Nothing to Bookmark", &e, key);
                        }
                    }
                }
                DaemonEvent::Hotkey(HotkeyAction::Screenshot) => match st.take_screenshot() {
                    Ok(shot) => {
                        std::thread::spawn(move || shot.save());
                    }
                    Err(e) => {
                        tracing::error!("Screenshot not saved: {e}");
                        let key = &st.config.screenshot_hotkey;
                        notify(&st.config, Sound::Failed, "Screenshot Not Saved", &e, key);
                    }
                },
                DaemonEvent::Hotkey(HotkeyAction::SaveGif) => {
                    tracing::info!("GIF hotkey pressed ({})", st.config.gif_hotkey);
                    if st.is_saving() {
                        continue;
                    }
                    match st.begin_gif() {
                        Ok(job) => in_background(true, &ev_tx_jobs, move || job.run().err()),
                        Err(e) => {
                            tracing::error!("GIF not saved: {e}");
                            let key = &st.config.gif_hotkey;
                            notify(&st.config, Sound::Failed, "GIF Not Saved", &e, key);
                        }
                    }
                }
                DaemonEvent::Hotkey(HotkeyAction::SaveClip) | DaemonEvent::VoiceClip => {
                    if let DaemonEvent::Hotkey(_) = ev {
                        tracing::info!("Clip hotkey pressed ({})", st.config.clip_hotkey);
                    }
                    if st.is_saving() {
                        continue;
                    }
                    if let DaemonEvent::VoiceClip = ev {
                        sounds::play(&st.config.sounds, Sound::VoiceHeard);
                    }
                    match st.begin_save(None) {
                        Ok(job) => save_in_background(job, &ev_tx_jobs),
                        Err(e) => {
                            tracing::error!("Clip not saved: {e}");
                            let key = &st.config.clip_hotkey;
                            notify(&st.config, Sound::Failed, "Clip Not Saved", &e, key);
                        }
                    }
                }
                DaemonEvent::Hotkey(HotkeyAction::ToggleRecording) => {
                    tracing::info!("Record hotkey pressed ({})", st.config.record_hotkey);
                    if let Some(job) = st.end_recording() {
                        save_in_background(job, &ev_tx_jobs);
                    } else if let Err(e) = st.start_recording(None) {
                        tracing::error!("Recording didn't start: {e}");
                        let key = &st.config.record_hotkey;
                        notify(&st.config, Sound::Failed, "Recording Didn't Start", &e, key);
                    }
                }
                DaemonEvent::Hotkey(HotkeyAction::ToggleWebcam) => {
                    let on = st.webcam.toggle_pause();
                    let (sound, title, detail) = match on {
                        Some(true) => (Sound::WebcamOn, "Webcam On", "Your webcam is recorded again"),
                        Some(false) => (Sound::WebcamOff, "Webcam Off", "Your webcam isn't recorded"),
                        None => (Sound::Failed, "Webcam Is Off", "Turn it on in Settings first"),
                    };
                    tracing::info!("{title}");
                    let key = &st.config.webcam_hotkey;
                    notify(&st.config, sound, title, detail, key);
                }
                DaemonEvent::SaveFinished { replay, error } => {
                    st.finish_save(replay, error);
                    st.sync_state();
                }
                DaemonEvent::Game(event) => st.game_event(&event),
                DaemonEvent::Tick => {
                    if let Some(job) = st.tick() {
                        save_in_background(job, &ev_tx_jobs);
                    }
                    for job in st.take_highlights() {
                        // Not as a replay: that would end a save by hotkey that's still going on.
                        in_background(false, &ev_tx_jobs, move || job.run().err());
                    }
                    if st.voice_clip.needs_restart() {
                        listen_for_command(&st, &ev_tx_jobs);
                    }
                }
            }
        }
    });

    let uploader = Uploader::start(Setup {
        state_path,
        config: config.clone(),
        ffmpeg,
        connect: google_drive(&cfg_path),
        busy: Box::new(move |detector| playing_or_recording(&is_recording, detector)),
        check_every: std::time::Duration::from_secs(5),
        recycle: metal_core::recycle::recycle,
    });
    let (uploads, posts) = (&uploader, &poster);
    let mut drive = DriveStatus::default();

    let state_ipc = Arc::clone(&state);
    let event_loop_ipc = Arc::clone(&event_loop);
    let ev_tx_ipc = ev_tx;
    let mut hud = Hud::new(pipe_name.clone());
    hud.sync(&config);
    run_ipc_server(&pipe_name, Arc::clone(&stop), move |req| {
        let mut st = state_ipc.lock().unwrap();
        match req {
            IpcRequest::Ping => IpcResponse::Pong {
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            IpcRequest::GetStatus => {
                drive = uploads.status().unwrap_or_else(|| drive.clone());
                let current = st.current_status();
                let status = CaptureStatus {
                    // The app looks through the library again when this changes.
                    library_version: current.library_version + drive.arrived,
                    drive: drive.clone(),
                    discord: posts.status(),
                    auto_clip_error: game_events.error(),
                    ..current
                };
                IpcResponse::Status { status: Box::new(status) }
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
                    || st.config.mic_enabled != config.mic_enabled
                    || st.config.mic_device_id != config.mic_device_id
                    || st.config.voice_track != config.voice_track
                    || st.config.voice_app != config.voice_app
                    || st.config.voice_apps != config.voice_apps
                    || st.config.game_audio != config.game_audio;
                let keys = hotkeys(&config);
                let needs_restart_hotkeys = hotkeys(&st.config) != keys;

                st.detector = GameDetector::from_embedded(&config.custom_game_exes);
                st.status.buffer_seconds = config.buffer_seconds;
                st.status.fps = config.fps;
                st.status.resolution = config.resolution;
                st.config = *config;
                st.mic.configure(&st.config);
                st.webcam.configure(&st.config);
                listen_for_command(&st, &ev_tx_ipc);
                hud.sync(&st.config);
                game_events.configure(&st.config.auto_clip);
                uploads.tell(News::Settings(Box::new(st.config.clone())));
                posts.configure(&st.config);

                if encoder_changed {
                    if let Some(paths) = st.ffmpeg.clone() {
                        st.status.encoder =
                            pick_best_encoder(&paths, st.config.encoder_override);
                    }
                }
                if needs_restart_replay {
                    st.restart_replay();
                } else {
                    st.watch_voice_app();
                }
                if needs_restart_hotkeys {
                    drop(st);
                    if let Ok(mut el) = event_loop_ipc.lock() {
                        el.stop();
                        *el = WinEventLoopHandle::spawn(ev_tx_ipc.clone(), keys);
                    }
                }
                IpcResponse::Ok
            }
            IpcRequest::DriveChanged => {
                uploads.tell(News::SignIn);
                IpcResponse::Ok
            }
            IpcRequest::UploadClip { path } => {
                drive = uploads.status().unwrap_or_else(|| drive.clone());
                if drive.activity == DriveActivity::Off {
                    return IpcResponse::Error { message: "Google Drive isn't connected".into() };
                }
                uploads.tell(News::Upload(path));
                IpcResponse::Ok
            }
            IpcRequest::Shutdown => {
                uploads.ask_to_stop();
                posts.ask_to_stop();
                let job = st.shut_down();
                let highlights = st.take_highlights();
                drop(st);
                for highlight in highlights {
                    let _ = highlight.run();
                }
                if let Some(job) = job {
                    let _ = job.run();
                }
                IpcResponse::Ok
            }
        }
    });

    webcam.shut_down();
    uploader.finish();
    poster.finish();
    if let Ok(mut el) = event_loop.lock() {
        el.stop();
    }
    let _ = ev_thread.join();
    // The updater replaces our files once the mutex is gone, so finish writing clips first.
    for save in std::mem::take(&mut *SAVES.lock().unwrap()) {
        let _ = save.join();
    }
    if let Some(h) = mutex_handle {
        unsafe {
            let _ = CloseHandle(h);
        }
    }
}
