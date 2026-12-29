use metal_core::config::{AppConfig, GameAudio};
use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::models::{
    AudioDeviceTarget, CaptureState, CaptureStatus, CaptureTargets, VoiceAppTarget, VoiceStatus,
};
use metal_daemon::ipc_server::run_ipc_server;
use metal_ui::ipc_client::{
    replace_mismatched_recorder, replace_other_version, shut_down_recorder, BackgroundDaemonClient,
    DaemonIpcClient,
};
use metal_ui::theme::{apply_theme, ACCENT_AMBER, STATUS_DANGER, STATUS_LIVE};
use metal_ui::views::elevation_bar::show_elevation_bar;
use metal_ui::views::ingame_settings::{show_auto_clip_card, show_hotkeys_card, show_mic_card};
use metal_ui::views::settings::{SettingsAction, SettingsUiState};
use metal_ui::views::settings::{
    selected_mic_label, selected_voice_app_label, voice_state_label, AUTO_DETECT_VOICE_LABEL,
    DEFAULT_MIC_LABEL,
};
use metal_ui::views::titlebar::format_status_pill;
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
            egui::CentralPanel::default().show(ctx, |ui| {
                let state = SettingsUiState::default();
                show_mic_card(ui, config, &state, &status, true, &mut SettingsAction::None);
            });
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

#[test]
fn elevated_ui_replaces_standard_recorder_once_recording_stops() {
    let pipe = format!(r"\\.\pipe\metal-tv-elev-test-{}", uuid::Uuid::new_v4().simple());
    let client = DaemonIpcClient::new(pipe.clone());
    let recording = Arc::new(AtomicBool::new(true));
    let spawn_fake = |elevated: bool| {
        let (pipe, recording) = (pipe.clone(), Arc::clone(&recording));
        std::thread::spawn(move || {
            run_ipc_server(&pipe, Arc::default(), |req| match req {
                IpcRequest::Ping => IpcResponse::Pong {
                    version: env!("CARGO_PKG_VERSION").into(),
                },
                IpcRequest::GetStatus => IpcResponse::Status {
                    status: Box::new(CaptureStatus {
                        state: if recording.load(Ordering::SeqCst) {
                            CaptureState::Recording
                        } else {
                            CaptureState::Buffering
                        },
                        daemon_elevated: elevated,
                        ..CaptureStatus::default()
                    }),
                },
                _ => IpcResponse::Ok,
            });
        });
    };

    let started = AtomicUsize::new(0);
    let start_elevated = || {
        started.fetch_add(1, Ordering::SeqCst);
        spawn_fake(true);
        Ok(())
    };
    let is_elevated = || match client.send(&IpcRequest::GetStatus) {
        Ok(IpcResponse::Status { status }) => status.daemon_elevated,
        other => panic!("{other:?}"),
    };

    // Start a non-elevated recorder of the SAME version while recording.
    spawn_fake(false);
    assert!(!is_elevated());
    assert!(!replace_mismatched_recorder(&client, true, start_elevated));
    assert!(!is_elevated(), "never interrupts an active recording");

    // Once recording stops, the elevated UI replaces it with an elevated recorder.
    recording.store(false, Ordering::SeqCst);
    assert!(replace_mismatched_recorder(&client, true, start_elevated));
    assert!(is_elevated());

    // Subsequent check succeeds without restarting again.
    assert!(replace_mismatched_recorder(&client, true, start_elevated));
    assert_eq!(started.load(Ordering::SeqCst), 1);
}

#[test]
fn admin_game_warning_appears_in_status_pill_banner_and_hotkeys_card() {
    let blocked = CaptureStatus {
        state: CaptureState::Buffering,
        clip_hotkey_ok: true,
        daemon_elevated: false,
        elevated_target: Some("Marvel Rivals".into()),
        active_source_label: Some("Marvel Rivals".into()),
        ..CaptureStatus::default()
    };
    let (color, text) = format_status_pill(&blocked, true, "F8");
    assert_eq!(color, ACCENT_AMBER);
    assert_eq!(text, "Hotkeys Blocked • Marvel Rivals (Admin)");

    // Recording pill still stays red so an active recording is never hidden.
    let recording_blocked = CaptureStatus {
        state: CaptureState::Recording,
        recording_elapsed_secs: 75,
        ..blocked.clone()
    };
    let (rec_color, rec_text) = format_status_pill(&recording_blocked, true, "F8");
    assert_eq!(rec_color, STATUS_DANGER);
    assert!(rec_text.contains("Recording • 01:15"));

    // Once elevated, the status pill returns to live green Replay Active.
    let elevated = CaptureStatus {
        daemon_elevated: true,
        elevated_target: None,
        ..blocked.clone()
    };
    let (live_color, live_text) = format_status_pill(&elevated, true, "F8");
    assert_eq!(live_color, STATUS_LIVE);
    assert!(live_text.contains("Replay Active • F8"));

    let collect_text = |output: egui::FullOutput| -> String {
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    // Hotkeys card + elevation bar show actionable Administrator warning when blocked.
    let mut config = AppConfig::default();
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    let out = ctx.run(egui::RawInput::default(), |ctx| {
        show_elevation_bar(ctx, &blocked, true, "F8", None, false, None, None);
        egui::CentralPanel::default().show(ctx, |ui| {
            show_hotkeys_card(ui, &mut config, &blocked, true, false, None, None);
        });
    });
    let rendered = collect_text(out);
    assert!(rendered.contains("Marvel Rivals"));
    assert!(rendered.contains("Restart as Administrator"));

    // When elevated, the banner stays hidden and Hotkeys card shows Administrator badge.
    let out_elev = ctx.run(egui::RawInput::default(), |ctx| {
        show_elevation_bar(ctx, &elevated, true, "F8", None, false, None, None);
        egui::CentralPanel::default().show(ctx, |ui| {
            show_hotkeys_card(ui, &mut config, &elevated, true, false, None, None);
        });
    });
    let rendered_elev = collect_text(out_elev);
    assert!(rendered_elev.contains("Administrator • Works in Admin games"));
    assert!(!rendered_elev.contains("Restart as Administrator"));
}

#[test]
fn teaching_a_voice_ends_with_something_to_save() {
    use metal_core::voice_match::{print_path, Lesson, VoicePrint};
    use metal_ui::mic_test::{MicTestPhase, MicTester};
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    // Pretend words, as in the tests of `voice_match`.
    let word = |tones: [f32; 4]| -> Vec<f32> {
        let tone = |hz: f32| {
            (0..9600).map(move |i| {
                let t = i as f32 / 48_000.0;
                (1..8).map(|h| (std::f32::consts::TAU * hz * h as f32 * t).sin() / h as f32).sum::<f32>() * 0.1
            })
        };
        tones.into_iter().flat_map(tone).chain(std::iter::repeat_n(0.0, 48_000)).collect()
    };
    let (phrase, talk) = (word([300.0, 900.0, 450.0, 1500.0]), word([700.0, 200.0, 1200.0, 350.0]));
    let mut tester = MicTester::with_workers(
        Arc::new(move |_, stop, state| {
            let (phrase, talk) = (phrase.clone(), talk.clone());
            std::thread::spawn(move || {
                let sound = std::iter::repeat_n(phrase, 5).chain(std::iter::repeat_n(talk, 40));
                for word in sound {
                    for block in word.chunks(960) {
                        let over = state.lock().unwrap().push_recorded(48_000, block, Instant::now());
                        if over || stop.load(Ordering::Relaxed) {
                            state.lock().unwrap().mark_finished();
                            return;
                        }
                    }
                }
            })
        }),
        Arc::new(|_, _, _| unreachable!("there's nothing to play back")),
    );
    tester.start_teaching(None);
    assert_eq!(tester.phase(), MicTestPhase::Teaching);
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    let mut lesson = None;
    // Done can show a moment before the microphone has stopped, and the voice comes after that.
    while lesson != Some(Lesson::Done) || tester.phase() == MicTestPhase::Teaching {
        assert!(Instant::now() < deadline, "stuck at {lesson:?}");
        lesson = tester.poll_snapshot().lesson;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!tester.has_recording(), "no sound is kept");

    let dir = tempfile::tempdir().unwrap();
    let path = print_path(&dir.path().join("config.toml"));
    assert_eq!(VoicePrint::load(&path).unwrap(), None);
    let voice = tester.take_learned().unwrap();
    voice.save(&path).unwrap();
    assert_eq!(VoicePrint::load(&path).unwrap(), Some(voice));
    tester.reset();
    assert_eq!(tester.poll_snapshot().lesson, None);
}

#[test]
fn a_new_clip_wakes_the_window_at_once() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let pipe = format!(r"\\.\pipe\metal-tv-test-{}", uuid::Uuid::new_v4().simple());
    let clips = Arc::new(AtomicU64::new(0));
    let (name, saved) = (pipe.clone(), Arc::clone(&clips));
    std::thread::spawn(move || {
        run_ipc_server(&name, Arc::default(), |req| match req {
            IpcRequest::Ping => IpcResponse::Pong { version: env!("CARGO_PKG_VERSION").into() },
            _ => IpcResponse::Status {
                status: Box::new(CaptureStatus {
                    library_version: saved.load(Ordering::SeqCst),
                    // Run as Administrator, the app swaps a recorder that isn't.
                    daemon_elevated: true,
                    ..CaptureStatus::default()
                }),
            },
        })
    });
    let window = egui::Context::default();
    let (woken, wakes) = std::sync::mpsc::channel();
    window.set_request_repaint_callback(move |_| {
        let _ = woken.send(());
    });
    let ipc = BackgroundDaemonClient::spawn(pipe, || Ok(()));
    ipc.wake(&window);
    let start = Instant::now();
    while !ipc.snapshot().0 {
        assert!(start.elapsed().as_secs() < 10, "never connected");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(700));
    assert!(wakes.try_recv().is_err(), "nothing new, so the window sleeps");

    clips.store(1, Ordering::SeqCst);
    let saved_at = Instant::now();
    wakes.recv_timeout(Duration::from_secs(5)).expect("the window was never woken");
    println!("woken after {} ms", saved_at.elapsed().as_millis());
    assert_eq!(ipc.snapshot().1.library_version, 1);
    assert!(saved_at.elapsed() < Duration::from_millis(1500));
}

#[test]
fn automatic_clips_explain_themselves_only_once_turned_on() {
    let error = "Counter-Strike 2 and Dota 2 can't report kills.";
    let status = CaptureStatus { auto_clip_error: Some(error.into()), ..CaptureStatus::default() };
    let shown = |config: &mut AppConfig| {
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let drawn = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| show_auto_clip_card(ui, config, &status, true));
        });
        let text = drawn.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        });
        text.collect::<Vec<_>>().join("\n")
    };
    let mut config = AppConfig::default();
    let before = config.clone();
    let text = shown(&mut config);
    assert!(!text.contains("Save From") && !text.contains(error));
    config.auto_clip.enabled = true;
    let text = shown(&mut config);
    assert!(text.contains("Save From") && text.contains(error) && text.contains("-gamestateintegration"));
    assert!(!text.contains("Your replay is short"));
    config.buffer_seconds = 30;
    assert!(shown(&mut config).contains("Your replay is short"));
    assert_eq!(config.auto_clip.min_kills, before.auto_clip.min_kills, "showing it changes nothing");
}
