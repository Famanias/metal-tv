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
use metal_daemon::wasapi::WasapiAudioCapture;
use metal_daemon::wgc::WgcCapture;
use metal_daemon::win_events::{DaemonEvent, WinEventLoopHandle};
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::job_object::{JobObject, CREATE_NO_WINDOW};
use metal_ffmpeg::pipeline::CaptureOutputMode;
use metal_ffmpeg::probe::{pick_best_encoder, probe_media};
use metal_ffmpeg::thumbnail::generate_thumbnail;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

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

    fn start_ring_if_needed(&mut self) {
        if self.ring_session.is_some() {
            return;
        }
        let Some(paths) = &self.ffmpeg else {
            self.status.state = CaptureState::Error;
            self.status.last_error = Some("ffmpeg.exe not found".into());
            return;
        };
        let video = Box::new(WgcCapture::new(self.config.fps));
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
            }
            Err(e) => {
                self.status.state = CaptureState::Error;
                self.status.last_error = Some(e.to_string());
            }
        }
    }
}

fn spawn_toast(game: &str, duration_secs: f64, hotkey: &str) {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("metal-toast.exe")));
    let Some(toast_exe) = exe.filter(|p| p.is_file()) else {
        return;
    };
    let mins = (duration_secs as u64) / 60;
    let secs = (duration_secs as u64) % 60;
    let subtitle = format!("{mins}:{secs:02} • {game}");
    let _ = Command::new(toast_exe)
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
        .spawn();
}

fn main() {
    let mut pipe_name = IPC_PIPE_NAME.to_string();
    let mut skip_mutex = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg.as_str() == "--pipe" {
            if let Some(v) = args.next() {
                pipe_name = v;
                skip_mutex = true;
            }
        }
    }

    let mutex_handle = if !skip_mutex {
        let wide: Vec<u16> = DAEMON_MUTEX_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let h = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return;
        }
        h.ok()
    } else {
        None
    };

    let cfg_path = default_config_path();
    let config = AppConfig::load_or_default(&cfg_path).unwrap_or_default();
    let ffmpeg = discover_ffmpeg().ok();
    let encoder = ffmpeg
        .as_ref()
        .map(|p| pick_best_encoder(p, config.encoder_override))
        .unwrap_or(EncoderKind::CpuX264);

    let status = CaptureStatus {
        state: CaptureState::Idle,
        active_game: None,
        active_exe: None,
        encoder,
        buffer_seconds: config.buffer_seconds,
        fps: config.fps,
        resolution: config.resolution,
        recording_elapsed_secs: 0,
        last_error: None,
    };

    let detector = GameDetector::from_embedded(&config.custom_game_exes);
    let state = Arc::new(Mutex::new(DaemonState {
        config: config.clone(),
        status,
        ffmpeg,
        detector,
        ring_session: None,
        record_session: None,
    }));

    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let mut event_loop = WinEventLoopHandle::spawn(
        ev_tx,
        config.clip_hotkey.clone(),
        config.record_hotkey.clone(),
    );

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
                        st.status.active_game = Some(game);
                        st.status.active_exe = Some(exe);
                        if st.config.auto_capture_games {
                            st.start_ring_if_needed();
                        }
                    }
                }
                DaemonEvent::HotkeySaveClip => {
                    let _ = st.save_clip(None);
                }
                DaemonEvent::HotkeyToggleRecord => {}
                DaemonEvent::Tick => {
                    if let Some((_, _, _, started)) = &st.record_session {
                        st.status.recording_elapsed_secs = started.elapsed().as_secs();
                    }
                }
            }
        }
    });

    let state_ipc = Arc::clone(&state);
    run_ipc_server(&pipe_name, Arc::clone(&stop), move |req| {
        let mut st = state_ipc.lock().unwrap();
        match req {
            IpcRequest::Ping => IpcResponse::Pong {
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            IpcRequest::GetStatus => IpcResponse::Status {
                status: st.status.clone(),
            },
            IpcRequest::SaveClip { game_override } => match st.save_clip(game_override) {
                Ok(clip) => IpcResponse::ClipSaved {
                    clip: Box::new(clip),
                },
                Err(message) => IpcResponse::Error { message },
            },
            IpcRequest::StartRecording { game_override } => {
                let game = game_override
                    .or_else(|| st.status.active_game.clone())
                    .unwrap_or_else(|| "Desktop".to_string());
                let dest = st
                    .config
                    .clips_dir
                    .join(sanitize_filename_segment(&game))
                    .join(build_clip_filename(&game, chrono::Local::now()));
                if let Some(paths) = st.ffmpeg.clone() {
                    let video = Box::new(WgcCapture::new(st.config.fps));
                    let game_audio = Box::new(WasapiAudioCapture::new_loopback(48_000));
                    let mic_audio: Option<Box<dyn metal_core::traits::AudioBackend>> =
                        if st.config.mic_enabled {
                            Some(Box::new(WasapiAudioCapture::new_microphone(48_000)))
                        } else {
                            None
                        };
                    match CaptureSession::start(
                        &paths,
                        video,
                        game_audio,
                        mic_audio,
                        st.status.encoder,
                        st.config.resolution,
                        st.config.video_bitrate_kbps,
                        st.config.buffer_seconds,
                        CaptureOutputMode::DirectFile(dest.clone()),
                    ) {
                        Ok(session) => {
                            let path_str = dest.to_string_lossy().into_owned();
                            st.record_session =
                                Some((session, dest, game, std::time::Instant::now()));
                            st.status.state = CaptureState::Recording;
                            st.status.recording_elapsed_secs = 0;
                            IpcResponse::RecordingStarted { path: path_str }
                        }
                        Err(e) => IpcResponse::Error {
                            message: e.to_string(),
                        },
                    }
                } else {
                    IpcResponse::Error {
                        message: "ffmpeg.exe not found".into(),
                    }
                }
            }
            IpcRequest::StopRecording => {
                if let Some((session, dest, game, started)) = st.record_session.take() {
                    session.stop();
                    st.status.state = if st.ring_session.is_some() {
                        CaptureState::Buffering
                    } else {
                        CaptureState::Idle
                    };
                    st.status.recording_elapsed_secs = 0;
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
                        fps: st.config.fps,
                        size_bytes,
                        file_path: dest,
                        thumbnail_path: None,
                        has_mic_track: st.config.mic_enabled,
                        is_full_recording: true,
                        audio_mix: AudioMix::default(),
                    };
                    let store = FsLibraryStore::new(st.config.clips_dir.clone());
                    let _ = store.save_sidecar(&clip);
                    IpcResponse::RecordingStopped {
                        clip: Box::new(clip),
                    }
                } else {
                    IpcResponse::Error {
                        message: "No active recording".into(),
                    }
                }
            }
            IpcRequest::UpdateConfig { config } => {
                st.detector = GameDetector::from_embedded(&config.custom_game_exes);
                st.status.buffer_seconds = config.buffer_seconds;
                st.status.fps = config.fps;
                st.status.resolution = config.resolution;
                st.config = *config;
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

    event_loop.stop();
    let _ = ev_thread.join();
    if let Some(h) = mutex_handle {
        unsafe {
            let _ = CloseHandle(h);
        }
    }
}
