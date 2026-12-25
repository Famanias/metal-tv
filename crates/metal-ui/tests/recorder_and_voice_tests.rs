use metal_core::config::{AppConfig, GameAudio};
use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::models::{
    AudioDeviceTarget, CaptureState, CaptureStatus, CaptureTargets, VoiceAppTarget, VoiceStatus,
};
use metal_daemon::ipc_server::run_ipc_server;
use metal_ui::ipc_client::{replace_other_version, shut_down_recorder, DaemonIpcClient};
use metal_ui::theme::apply_theme;
use metal_ui::views::ingame_settings::show_mic_card;
use metal_ui::views::settings::{
    selected_mic_label, selected_voice_app_label, voice_state_label, AUTO_DETECT_VOICE_LABEL,
    DEFAULT_MIC_LABEL,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Runs a pretend recorder until it's asked to shut down.
fn recorder(pipe: &str, version: &'static str, recording: &Arc<AtomicBool>) {
    let (pipe, recording) = (pipe.to_string(), Arc::clone(recording));
    std::thread::spawn(move || {
        run_ipc_server(&pipe, Arc::default(), |req| match req {
            IpcRequest::Ping => IpcResponse::Pong {
                version: version.into(),
            },
            IpcRequest::GetStatus => IpcResponse::Status {
                status: Box::new(CaptureStatus {
                    state: if recording.load(Ordering::SeqCst) {
                        CaptureState::Recording
                    } else {
                        CaptureState::Buffering
                    },
                    ..CaptureStatus::default()
                }),
            },
            _ => IpcResponse::Ok,
        });
    });
}

#[test]
fn recorder_from_another_version_is_replaced_once_it_stops_recording() {
    let pipe = format!(r"\\.\pipe\metal-tv-test-{}", uuid::Uuid::new_v4().simple());
    let client = DaemonIpcClient::new(pipe.clone());
    let version = || match client.send(&IpcRequest::Ping) {
        Ok(IpcResponse::Pong { version }) => version,
        other => panic!("{other:?}"),
    };
    let recording = Arc::new(AtomicBool::new(true));
    let started = AtomicUsize::new(0);
    let start = || {
        started.fetch_add(1, Ordering::SeqCst);
        recorder(&pipe, env!("CARGO_PKG_VERSION"), &recording);
        Ok(())
    };
    let replace = || replace_other_version(&client, start);
    assert!(!replace(), "nothing running yet");

    recorder(&pipe, "0.0.1", &recording);
    assert_eq!(version(), "0.0.1");
    assert!(!replace());
    assert_eq!(version(), "0.0.1", "a recording is left alone");

    recording.store(false, Ordering::SeqCst);
    assert!(replace());
    assert_eq!(version(), env!("CARGO_PKG_VERSION"));

    assert!(replace(), "nothing left to do");
    assert_eq!(started.load(Ordering::SeqCst), 1);
}

#[test]
fn closing_the_app_does_not_wait_for_a_long_recording_to_be_saved() {
    let pipe = format!(r"\\.\pipe\metal-tv-test-{}", uuid::Uuid::new_v4().simple());
    let saved = Arc::new(AtomicBool::new(false));
    let (name, done) = (pipe.clone(), Arc::clone(&saved));
    let server = std::thread::spawn(move || {
        run_ipc_server(&name, Arc::default(), |req| {
            if req == IpcRequest::Shutdown {
                std::thread::sleep(Duration::from_secs(1));
                done.store(true, Ordering::SeqCst);
            }
            IpcResponse::Ok
        });
    });
    let started = Instant::now();
    shut_down_recorder(DaemonIpcClient::new(pipe), Duration::from_millis(300));
    assert!(started.elapsed() < Duration::from_millis(900));
    assert!(!saved.load(Ordering::SeqCst), "still saving");
    server.join().unwrap();
    assert!(saved.load(Ordering::SeqCst), "saved after the app stopped waiting");
}

#[test]
fn voice_track_says_what_it_is_doing() {
    let mut config = AppConfig::default();
    let label = |config: &AppConfig, voice, online| {
        let status = CaptureStatus {
            voice,
            ..CaptureStatus::default()
        };
        voice_state_label(config, &status, online)
    };
    let running = || VoiceStatus::Running("TeamSpeak".into());
    assert_eq!(label(&config, VoiceStatus::NotRunning, true), "Starts when a voice app opens");
    assert_eq!(label(&config, running(), true), "TeamSpeak is running");
    assert_eq!(label(&config, VoiceStatus::Unsupported, true), "Needs Windows 11");
    assert_eq!(label(&config, running(), false), "Recorder is offline");

    config.voice_app = Some("Zoom.exe".into());
    assert_eq!(label(&config, VoiceStatus::NotRunning, true), "Starts when Zoom opens");
    assert_eq!(
        label(&config, VoiceStatus::Running("Zoom".into()), true),
        "Zoom is running"
    );

    config.voice_track = false;
    assert_eq!(label(&config, running(), true), "Stays in the game track");
    config.game_audio = GameAudio::OnlyGame;
    assert_eq!(label(&config, running(), true), "Not recorded");
}

#[test]
fn audio_picker_labels_handle_default_active_and_disconnected_selections() {
    let targets = CaptureTargets {
        microphones: vec![
            AudioDeviceTarget {
                id: "mic-1".into(),
                name: "Blue Yeti".into(),
                is_default: true,
            },
            AudioDeviceTarget {
                id: "mic-2".into(),
                name: "Headset Mic".into(),
                is_default: false,
            },
        ],
        voice_apps: vec![
            VoiceAppTarget {
                exe: "Discord.exe".into(),
                label: "Discord".into(),
                running: true,
            },
            VoiceAppTarget {
                exe: "Zoom.exe".into(),
                label: "Zoom".into(),
                running: false,
            },
        ],
        ..CaptureTargets::default()
    };

    let mut config = AppConfig::default();
    assert_eq!(selected_voice_app_label(&config, &targets), AUTO_DETECT_VOICE_LABEL);
    assert_eq!(selected_mic_label(&config, &targets), DEFAULT_MIC_LABEL);

    config.voice_app = Some("zoom.exe".into());
    assert_eq!(selected_voice_app_label(&config, &targets), "Zoom");

    // Still formats cleanly when daemon is offline and targets are empty.
    assert_eq!(
        selected_voice_app_label(&config, &CaptureTargets::default()),
        "Zoom"
    );
    config.voice_app = Some("brave.exe".into());
    assert_eq!(
        selected_voice_app_label(&config, &CaptureTargets::default()),
        "Brave"
    );

    config.mic_device_id = Some("mic-2".into());
    config.mic_device_name = Some("Headset Mic".into());
    assert_eq!(selected_mic_label(&config, &targets), "Headset Mic");

    // Unplugged / missing device shows saved friendly name with (Disconnected).
    config.mic_device_id = Some("mic-unplugged".into());
    config.mic_device_name = Some("Shure SM7B".into());
    assert_eq!(selected_mic_label(&config, &targets), "Shure SM7B (Disconnected)");

    config.mic_device_name = None;
    assert_eq!(selected_mic_label(&config, &targets), "Saved Microphone (Disconnected)");
}

#[test]
fn voice_command_says_why_it_cannot_listen() {
    let error = "English speech recognition isn't installed in Windows";
    let status = CaptureStatus {
        voice_clip_error: Some(error.into()),
        ..CaptureStatus::default()
    };
    let shown = |config: &mut AppConfig| {
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let drawn = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| show_mic_card(ui, config, &status, true));
        });
        let text = drawn.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        });
        text.collect::<Vec<_>>().join("\n")
    };
    let mut config = AppConfig::default();
    assert!(!config.voice_clip, "it listens all the time, so it's off until chosen");
    assert!(!shown(&mut config).contains(error), "nothing to report while it's off");
    config.voice_clip = true;
    assert!(shown(&mut config).contains(error));

    config.mic_enabled = false;
    let text = shown(&mut config);
    assert!(text.contains("Turn on the Microphone track to use this.") && !text.contains(error));
    assert!(config.voice_clip, "the choice is kept for when the microphone is back on");
}
