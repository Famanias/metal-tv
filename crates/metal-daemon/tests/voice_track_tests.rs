use metal_core::config::{AppConfig, GameAudio};
use metal_core::models::{CaptureStatus, TrackKind, VoiceStatus, WindowTarget};
use metal_daemon::engine::Engine;
use metal_daemon::process_loopback;
use metal_daemon::voice_app::{
    collect_voice_apps, find_voice_app, root_process, running_processes, Process,
};
use metal_daemon::wasapi::{enumerate_microphones, AudioSource};
use metal_daemon::wgc::CaptureTarget;
use std::collections::HashSet;

fn process(pid: u32, parent: u32, exe: &str) -> Process {
    Process {
        pid,
        parent,
        exe: exe.into(),
    }
}

#[test]
fn voice_app_is_the_top_process_of_the_first_program_listed() {
    let running = [
        process(4, 0, "System"),
        process(31, 30, "TeamSpeak.exe"),
        // The child that plays the sound comes first in the list.
        process(12, 11, "Discord.exe"),
        process(11, 10, "Discord.exe"),
        process(10, 4, "explorer.exe"),
    ];
    let apps = ["discord.exe", "TeamSpeak.exe"].map(String::from);
    assert_eq!(find_voice_app(&running, &apps), Some((11, "discord.exe")));
    assert_eq!(find_voice_app(&running[..2], &apps), Some((31, "TeamSpeak.exe")));
    assert_eq!(find_voice_app(&running[..1], &apps), None);
}

#[test]
fn reused_process_ids_cannot_loop_forever() {
    let running = [process(1, 2, "a.exe"), process(2, 1, "a.exe"), process(3, 3, "a.exe")];
    root_process(&running, 1);
    assert_eq!(root_process(&running, 3), 3);
}

#[test]
fn this_process_is_listed() {
    let me = std::process::id();
    assert!(running_processes().iter().any(|p| p.pid == me && p.exe.ends_with(".exe")));
}

#[test]
fn tracks_follow_the_settings() {
    let tracks = |voice_track, voice, game_audio| {
        let config = AppConfig {
            voice_track,
            game_audio,
            voice_apps: vec!["no-such-voice-app.exe".into()],
            ..AppConfig::default()
        };
        let mut engine = Engine::new(config, CaptureStatus::default(), None);
        engine.status.voice = voice;
        engine.audio_sources(CaptureTarget::Display(0))
    };
    let kinds = |t: &[(TrackKind, AudioSource)]| t.iter().map(|(k, _)| *k).collect::<Vec<_>>();
    use TrackKind::{Game, Mic, Voice};

    // Recorded even before the voice app opens, so it can join in later.
    let split = tracks(true, VoiceStatus::NotRunning, GameAudio::OnlyGame);
    assert_eq!(kinds(&split), [Game, Voice, Mic]);
    assert!(matches!(split[0].1, AudioSource::ExceptVoice(_)), "a display has no program");

    for (wanted, voice) in [
        (false, VoiceStatus::Running("Discord".into())),
        (true, VoiceStatus::Unsupported),
    ] {
        let joined = tracks(wanted, voice, GameAudio::Everything);
        assert_eq!(kinds(&joined), [Game, Mic]);
        assert!(matches!(joined[0].1, AudioSource::Speakers), "voice stays in the game track");
    }
}

#[test]
fn engine_respects_chosen_voice_app_and_microphone_device_id() {
    let running = [
        process(10, 4, "explorer.exe"),
        process(20, 10, "Discord.exe"),
        process(30, 10, "Zoom.exe"),
        process(31, 30, "Zoom.exe"),
    ];

    // Specific voice app chosen: ignores Discord even though it is earlier in auto-detect list.
    let mut engine = Engine::new(
        AppConfig {
            voice_app: Some("Zoom.exe".into()),
            mic_device_id: Some("{0.0.1.00000000}.{mic-123}".into()),
            ..AppConfig::default()
        },
        CaptureStatus::default(),
        None,
    );
    engine.watch_voice_app_in(&running);
    if process_loopback::is_supported() {
        assert_eq!(engine.status.voice, VoiceStatus::Running("Zoom".into()));
    } else {
        assert_eq!(engine.status.voice, VoiceStatus::Unsupported);
    }

    // When chosen voice app is not running, does not fall back to Discord.
    engine.watch_voice_app_in(&running[..2]);
    if process_loopback::is_supported() {
        assert_eq!(engine.status.voice, VoiceStatus::NotRunning);
    }

    // Switching back to Auto-Detect picks up Discord.
    engine.config.voice_app = None;
    engine.watch_voice_app_in(&running[..2]);
    if process_loopback::is_supported() {
        assert_eq!(engine.status.voice, VoiceStatus::Running("Discord".into()));
    }

    // Microphone AudioSource carries the chosen endpoint ID, or None for Windows Default Input.
    let sources = engine.audio_sources(CaptureTarget::Display(0));
    let mic = sources.iter().find(|(k, _)| *k == TrackKind::Mic).unwrap();
    assert!(matches!(
        &mic.1,
        AudioSource::Microphone(Some(id)) if id == "{0.0.1.00000000}.{mic-123}"
    ));

    engine.config.mic_device_id = None;
    let sources = engine.audio_sources(CaptureTarget::Display(0));
    let mic = sources.iter().find(|(k, _)| *k == TrackKind::Mic).unwrap();
    assert!(matches!(&mic.1, AudioSource::Microphone(None)));

    // Whitespace-only mic_device_id is normalized to Windows Default Input.
    engine.config.mic_device_id = Some("   ".into());
    let sources = engine.audio_sources(CaptureTarget::Display(0));
    let mic = sources.iter().find(|(k, _)| *k == TrackKind::Mic).unwrap();
    assert!(matches!(&mic.1, AudioSource::Microphone(None)));
}

#[test]
fn collect_voice_apps_deduplicates_filters_noise_and_includes_common_apps() {
    let win = |exe: &str| WindowTarget {
        hwnd: 1,
        title: "Window".into(),
        exe: exe.into(),
        display_label: format!("Window — {exe}"),
        is_known_game: false,
    };
    let windows = [
        win("brave.exe"),
        win("BRAVE.EXE"),
        win("explorer.exe"),
        win("svchost.exe"),
        win("ApplicationFrameHost.exe"),
        win("TextInputHost.exe"),
        win("metal-ui.exe"),
        win("Discord.exe"),
    ];
    // TeamSpeak is minimized to tray (in processes, not in windows).
    let processes = [
        process(10, 4, "Discord.exe"),
        process(20, 4, "ts3client_win64.exe"),
        process(30, 4, "brave.exe"),
    ];

    let apps = collect_voice_apps(&windows, &processes);
    let running: Vec<&str> = apps
        .iter()
        .filter(|a| a.running)
        .map(|a| a.exe.as_str())
        .collect();
    assert_eq!(running, ["Discord.exe", "ts3client_win64.exe", "brave.exe"]);

    let exes_lower: Vec<String> = apps.iter().map(|a| a.exe.to_ascii_lowercase()).collect();
    let unique: HashSet<&String> = exes_lower.iter().collect();
    assert_eq!(exes_lower.len(), unique.len(), "voice apps must be deduplicated");
    for noise in [
        "explorer.exe",
        "svchost.exe",
        "applicationframehost.exe",
        "textinputhost.exe",
        "metal-ui.exe",
    ] {
        assert!(!exes_lower.contains(&noise.to_string()), "{noise} should be excluded");
    }

    let zoom = apps
        .iter()
        .find(|a| a.exe.eq_ignore_ascii_case("Zoom.exe"))
        .expect("common voice app Zoom should be offered even when not running");
    assert!(!zoom.running);
    assert_eq!(zoom.label, "Zoom");
}

#[test]
fn enumerate_microphones_returns_valid_endpoints_with_at_most_one_default() {
    let mics = enumerate_microphones();
    let mut ids = HashSet::new();
    let mut default_count = 0usize;
    for mic in &mics {
        assert!(!mic.id.trim().is_empty(), "microphone ID must be non-empty");
        assert!(!mic.name.trim().is_empty(), "microphone name must be non-empty");
        assert!(ids.insert(mic.id.clone()), "microphone IDs must be unique");
        if mic.is_default {
            default_count += 1;
        }
    }
    assert!(default_count <= 1, "at most one microphone can be default");
    if default_count == 1 {
        assert!(mics[0].is_default, "default microphone must sort first");
    }
}
