use metal_core::config::{AppConfig, GameAudio};
use metal_core::models::{CaptureStatus, TrackKind, VoiceStatus};
use metal_daemon::engine::Engine;
use metal_daemon::voice_app::{find_voice_app, root_process, running_processes, Process};
use metal_daemon::wasapi::AudioSource;
use metal_daemon::wgc::CaptureTarget;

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
