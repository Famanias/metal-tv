use chrono::{Duration, Utc};
use metal_core::bitrate::{compute_target_bitrate_kbps, estimate_size_mb};
use metal_core::brand::{
    APPDATA_DIR_NAME, APP_NAME, DAEMON_MUTEX_NAME, IPC_PIPE_NAME, OLD_APP_NAME, SAVE_DIR_NAME,
};
use metal_core::config::{clips_dir_in, AppConfig};
use metal_core::games::GameDetector;
use metal_core::ipc::{decode_ndjson, encode_ndjson, IpcRequest, IpcResponse};
use metal_core::library::{CapOutcome, FsLibraryStore};
use metal_core::models::{ClipMetadata, DriveActivity, DriveStatus, EncoderKind, ResolutionPreset};
use metal_core::sanitize::{build_clip_filename, resolve_unique_path, sanitize_filename_segment};
use metal_core::traits::LibraryStore;
use std::collections::HashMap;
use tempfile::tempdir;

#[test]
fn brand_constants_are_non_empty() {
    assert_eq!(APP_NAME, "Metal");
    assert_eq!(SAVE_DIR_NAME, "Metal");
    assert!(IPC_PIPE_NAME.starts_with(r"\\.\pipe\"));
    assert!(!DAEMON_MUTEX_NAME.is_empty());
    assert!(!APPDATA_DIR_NAME.is_empty());
}

#[test]
fn a_clips_folder_from_before_the_new_name_is_still_used() {
    let videos = tempdir().unwrap();
    assert_eq!(clips_dir_in(videos.path()), videos.path().join(SAVE_DIR_NAME));
    std::fs::create_dir(videos.path().join(OLD_APP_NAME)).unwrap();
    assert_eq!(clips_dir_in(videos.path()), videos.path().join(OLD_APP_NAME));
}

#[test]
fn sanitize_handles_reserved_and_forbidden_chars() {
    assert_eq!(sanitize_filename_segment("CON"), "CON_");
    assert_eq!(sanitize_filename_segment("lpt1"), "lpt1_");
    assert_eq!(
        sanitize_filename_segment("CS2: Ace <1v5> / Mirage?"),
        "CS2_ Ace _1v5_ _ Mirage_"
    );
    assert_eq!(sanitize_filename_segment("   ...  "), "Untitled");

    let fname = build_clip_filename("VALORANT", chrono::Local::now());
    assert!(fname.starts_with("VALORANT_"));
    assert!(fname.ends_with(".mp4"));
}

#[test]
fn resolve_unique_path_increments_suffix() {
    let dir = tempdir().unwrap();
    let p1 = resolve_unique_path(dir.path(), "clutch", "mp4");
    std::fs::write(&p1, b"a").unwrap();
    let p2 = resolve_unique_path(dir.path(), "clutch", "mp4");
    assert!(p2.file_name().unwrap().to_string_lossy().contains("(2)"));
}

#[test]
fn config_roundtrip_atomic() {
    let dir = tempdir().unwrap();
    let cfg_path = dir.path().join("config.toml");
    let cfg = AppConfig {
        fps: 30,
        resolution: ResolutionPreset::P1440,
        encoder_override: Some(EncoderKind::Nvenc),
        ..Default::default()
    };
    cfg.save_atomic(&cfg_path).unwrap();

    let loaded = AppConfig::load_or_default(&cfg_path).unwrap();
    assert_eq!(loaded, cfg);
}

#[test]
fn game_detector_loads_embedded_and_custom() {
    let mut custom = HashMap::new();
    custom.insert("myindie.exe".to_string(), "My Indie Game".to_string());
    let detector = GameDetector::from_embedded(&custom);
    assert!(detector.game_count() >= 150);
    assert_eq!(
        detector.lookup_exe(r"C:\Riot Games\VALORANT\VALORANT-Win64-Shipping.exe"),
        Some("VALORANT")
    );
    assert_eq!(
        detector.lookup_exe(
            r"C:\Program Files (x86)\Steam\steamapps\common\MarvelRivals\MarvelGame\Marvel\Binaries\Win64\Marvel-Win64-Shipping.exe"
        ),
        Some("Marvel Rivals")
    );
    assert_eq!(
        detector.lookup_exe("  Marvel-Win64-Shipping.exe  "),
        Some("Marvel Rivals")
    );
    assert_eq!(detector.lookup_exe("CS2.EXE"), Some("Counter-Strike 2"));
    assert_eq!(detector.lookup_exe("myindie.exe"), Some("My Indie Game"));
    assert_eq!(detector.lookup_exe("notepad.exe"), None);
}

#[test]
fn bitrate_math_stays_within_target_budget() {
    let kbps = compute_target_bitrate_kbps(30.0, 10.0, 128).unwrap();
    let est = estimate_size_mb(30.0, kbps, 128);
    assert!(est <= 10.1, "estimated {est} MB exceeded 10 MB target");
    assert!(compute_target_bitrate_kbps(0.0, 10.0, 128).is_none());
}

#[test]
fn ipc_ndjson_roundtrip() {
    let req = IpcRequest::SaveClip {
        game_override: Some("VALORANT".to_string()),
    };
    let line = encode_ndjson(&req).unwrap();
    assert!(line.ends_with('\n'));
    let back: IpcRequest = decode_ndjson(&line).unwrap();
    assert_eq!(back, req);

    let resp = IpcResponse::Status {
        status: Box::default(),
    };
    let rline = encode_ndjson(&resp).unwrap();
    let rback: IpcResponse = decode_ndjson(&rline).unwrap();
    assert_eq!(rback, resp);
}

#[test]
fn library_store_scan_rename_delete_and_cap() {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().to_path_buf());
    let game_dir = dir.path().join("VALORANT");
    std::fs::create_dir_all(&game_dir).unwrap();

    let clip1_path = game_dir.join("clip1.mp4");
    let clip2_path = game_dir.join("clip2.mp4");
    std::fs::write(&clip1_path, vec![0u8; 2048]).unwrap();
    std::fs::write(&clip2_path, vec![0u8; 2048]).unwrap();

    let meta1 = ClipMetadata {
        id: "id-1".into(),
        title: "Old Clutch".into(),
        game: "VALORANT".into(),
        created_at: Utc::now() - Duration::hours(2),
        duration_secs: 15.0,
        width: 1920,
        height: 1080,
        fps: 60,
        size_bytes: 2048,
        file_path: clip1_path.clone(),
        thumbnail_path: None,
        is_full_recording: false,
        made_by_us: true,
        ..ClipMetadata::default()
    };
    let meta2 = ClipMetadata {
        id: "id-2".into(),
        title: "New Ace".into(),
        game: "VALORANT".into(),
        created_at: Utc::now(),
        duration_secs: 20.0,
        width: 1920,
        height: 1080,
        fps: 60,
        size_bytes: 2048,
        file_path: clip2_path.clone(),
        thumbnail_path: None,
        is_full_recording: false,
        made_by_us: true,
        ..ClipMetadata::default()
    };
    store.save_sidecar(&meta1).unwrap();
    store.save_sidecar(&meta2).unwrap();

    let listed = store.list_clips().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, "id-2");
    assert_eq!(store.storage_usage_bytes().unwrap(), 4096);

    let renamed = store.rename_clip(&listed[0], "Clean Ace").unwrap();
    assert_eq!(renamed.title, "Clean Ace");
    assert!(renamed.file_path.exists());

    // Enforce cap of 2500 bytes -> should evict oldest clip (id-1)
    let evicted = store.enforce_storage_cap(2500).unwrap();
    assert_eq!(evicted, CapOutcome::Deleted(1));
    assert_eq!(store.list_clips().unwrap().len(), 1);
}

#[test]
fn exports_are_listed_under_their_game() {
    use metal_core::library::FsLibraryStore;
    use metal_core::traits::LibraryStore;
    let dir = tempfile::tempdir().unwrap();
    let exports = dir.path().join("exports");
    std::fs::create_dir_all(&exports).unwrap();
    for name in [
        "Counter-Strike 2_2026-12-22_03-23-27_export.mp4",
        "my_montage.mp4",
    ] {
        std::fs::write(exports.join(name), b"x").unwrap();
    }
    let clips = FsLibraryStore::new(dir.path().to_path_buf())
        .list_clips()
        .unwrap();
    let mut games: Vec<&str> = clips.iter().map(|c| c.game.as_str()).collect();
    games.sort_unstable();
    assert_eq!(games, ["Counter-Strike 2", "exports"]);
    assert!(clips.iter().all(|c| FsLibraryStore::is_export(&c.file_path)));
}

#[test]
fn storage_cap_never_deletes_videos_metal_tv_did_not_make() {
    use metal_core::library::FsLibraryStore;
    use metal_core::traits::LibraryStore;
    use std::time::{Duration, SystemTime};
    let dir = tempfile::tempdir().unwrap();
    let add = |name: &str, age_secs: u64| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![0u8; 1000]).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age_secs))
            .unwrap();
        path
    };
    let wedding = add("Family/wedding.mp4", 9000);
    let holiday = add("holiday.mp4", 8000);
    let (old, mid, new) = (add("Game/a.mp4", 300), add("Game/b.mp4", 200), add("Game/c.mp4", 100));

    let store = FsLibraryStore::new(dir.path().to_path_buf());
    for mut clip in store.list_clips().unwrap() {
        // Listing a video can give it a sidecar, so having one must not mark it as ours.
        clip.made_by_us = clip.file_path != wedding && clip.file_path != holiday;
        if clip.file_path != holiday {
            store.save_sidecar(&clip).unwrap();
        }
    }

    let outcome = store.enforce_storage_cap(2500).unwrap();
    assert_eq!(outcome, CapOutcome::Deleted(1), "3000 bytes of ours");
    assert!(!old.exists() && mid.exists() && new.exists());
    // A limit only the newest clip fits in keeps that one and everything that isn't ours.
    store.enforce_storage_cap(1000).unwrap();
    assert!(!mid.exists() && new.exists() && wedding.exists() && holiday.exists());
}

#[test]
fn missing_or_broken_settings_never_wipe_the_file_silently() {
    use metal_core::config::AppConfig;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let config = AppConfig {
        clip_hotkey: "F6".into(),
        ..AppConfig::default()
    };
    config.save_atomic(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();

    // Written by an older version: one setting isn't there yet.
    let older: String = text
        .lines()
        .filter(|l| !l.starts_with("mic_enabled"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&path, older).unwrap();
    assert_eq!(AppConfig::load_or_recover(&path), (config, None));

    // Broken by hand: defaults, with the original kept.
    let broken = text.replace("F6", "F6\" oops");
    std::fs::write(&path, &broken).unwrap();
    let (loaded, backup) = AppConfig::load_or_recover(&path);
    assert_eq!(loaded, AppConfig::default());
    assert_eq!(std::fs::read_to_string(backup.unwrap()).unwrap(), broken);
}

#[test]
fn tracks_are_recognised_from_the_file_or_a_v1_sidecar() {
    use metal_core::library::FsLibraryStore;
    use metal_core::models::{AudioTrack, TrackKind};
    use metal_core::traits::LibraryStore;
    let found = |names: &[&str]| -> Vec<(TrackKind, u32)> {
        AudioTrack::from_names(names)
            .iter()
            .map(|t| (t.kind, t.stream))
            .collect()
    };
    use TrackKind::{Game, Mic, Mix, Voice};
    assert_eq!(
        found(&["Full Mix", "Game Audio", "Voice Chat", "Microphone"]),
        [(Game, 1), (Voice, 2), (Mic, 3)]
    );
    assert_eq!(found(&["Full Mix"]), [(Mix, 0)], "an export");
    assert_eq!(found(&["SoundHandler", "SoundHandler"]), [(Game, 0), (Mic, 1)], "v1");
    assert_eq!(found(&["a", "b", "c"]), [(Game, 0)], "not ours");
    assert_eq!(found(&[]), []);

    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("old.mp4");
    std::fs::write(&video, b"x").unwrap();
    let v1 = r#"{"id":"1","title":"Old","game":"VALORANT","created_at":"2026-12-22T03:23:27Z",
        "duration_secs":60.0,"width":1920,"height":1080,"fps":60,"size_bytes":1,"file_path":"old.mp4",
        "thumbnail_path":null,"has_mic_track":true,"is_full_recording":false,
        "audio_mix":{"game_gain":1.0,"mic_gain":1.0,"game_muted":false,"mic_muted":false}}"#;
    std::fs::write(FsLibraryStore::sidecar_path_for(&video), v1).unwrap();
    let clip = &FsLibraryStore::new(dir.path().to_path_buf()).list_clips().unwrap()[0];
    assert_eq!(clip.title, "Old");
    let kinds: Vec<TrackKind> = clip.tracks.iter().map(|t| t.kind).collect();
    assert_eq!(kinds, [Game, Mic]);
}

#[test]
fn hotkeys_are_read_strictly_and_never_shared() {
    use metal_core::config::AppConfig;
    use metal_core::hotkeys::{key_problem, parse_hotkey, parse_talk_key, MOD_CTRL, MOD_SHIFT};
    assert_eq!(parse_hotkey("F8"), Some((0, 0x77)));
    assert_eq!(parse_hotkey("ctrl + Shift+f9"), Some((MOD_CTRL | MOD_SHIFT, 0x78)));
    for bad in ["", "Ctrl", "Ctrl+", "F25", "Banana+F8", "A+B"] {
        assert_eq!(parse_hotkey(bad), None, "{bad}");
    }
    assert_eq!(parse_talk_key("Mouse4"), Some(5));
    assert_eq!(parse_talk_key("v"), Some(0x56));

    let with = |change: fn(&mut AppConfig)| {
        let mut config = AppConfig::default();
        change(&mut config);
        key_problem(&config)
    };
    assert_eq!(with(|_| {}), None, "the defaults don't clash");
    assert_eq!(with(|c| c.gif_hotkey.clear()), None, "empty is off");
    assert_eq!(
        with(|c| c.bookmark_hotkey = "f8".into()).as_deref(),
        Some("f8 is used for both Save Instant Replay and Add Bookmark.")
    );
    assert!(with(|c| c.gif_hotkey = "Banana".into()).is_some());
    assert!(with(|c| c.push_to_talk = true).is_some(), "no key chosen");
    let talk_on_f8 = |c: &mut AppConfig| {
        c.push_to_talk = true;
        c.push_to_talk_key = "F8".into();
    };
    assert!(with(talk_on_f8).is_some());
}

#[test]
fn screenshots_are_never_listed_counted_or_deleted() {
    use metal_core::library::FsLibraryStore;
    use metal_core::traits::LibraryStore;
    let dir = tempfile::tempdir().unwrap();
    let shots = dir.path().join("Screenshots");
    std::fs::create_dir(&shots).unwrap();
    let png = shots.join("Game_2026-12-22_10-00-00.png");
    std::fs::write(&png, vec![0u8; 5000]).unwrap();
    let store = FsLibraryStore::new(dir.path().to_path_buf());
    assert!(store.list_clips().unwrap().is_empty());
    assert_eq!(store.storage_usage_bytes().unwrap(), 0);
    store.enforce_storage_cap(0).unwrap();
    assert!(png.exists());
}

#[test]
fn settings_and_status_without_the_newer_drive_fields_still_open() {
    let config = toml::to_string(&AppConfig { drive_videos_only: true, ..AppConfig::default() }).unwrap();
    let older: String = config.lines().filter(|l| !l.starts_with("drive_favorites_only")).map(|l| format!("{l}\n")).collect();
    assert_ne!(older.lines().count(), config.lines().count());
    let read: AppConfig = toml::from_str(&older).unwrap();
    assert!(read.drive_videos_only && !read.drive_favorites_only);

    let older = r#"{"email":"player@example.com","activity":{"state":"uploading","title":"Ace","percent":5},"left":1,"version":3}"#;
    let status: DriveStatus = serde_json::from_str(older).unwrap();
    let activity = DriveActivity::Uploading { title: "Ace".into(), percent: 5, clip: String::new() };
    assert_eq!((status.activity, status.used_bytes, status.limit_bytes), (activity, None, None));
}

#[test]
fn audio_picker_settings_and_targets_are_backwards_compatible() {
    use metal_core::config::{voice_app_label, voice_app_name};
    use metal_core::models::CaptureTargets;

    // Older config.toml without voice_app, mic_device_id, mic_device_name still loads cleanly.
    let raw = toml::to_string(&AppConfig {
        fps: 30,
        voice_app: Some("Zoom.exe".into()),
        mic_device_id: Some("{0.0.1.00000000}.{abc}".into()),
        mic_device_name: Some("Blue Yeti".into()),
        ..AppConfig::default()
    })
    .unwrap();
    let roundtrip: AppConfig = toml::from_str(&raw).unwrap();
    assert_eq!(roundtrip.voice_app.as_deref(), Some("Zoom.exe"));
    assert_eq!(roundtrip.mic_device_id.as_deref(), Some("{0.0.1.00000000}.{abc}"));
    assert_eq!(roundtrip.mic_device_name.as_deref(), Some("Blue Yeti"));

    let older_toml: String = raw
        .lines()
        .filter(|l| {
            !l.starts_with("voice_app ")
                && !l.starts_with("voice_app=")
                && !l.starts_with("mic_device_id")
                && !l.starts_with("mic_device_name")
        })
        .map(|l| format!("{l}\n"))
        .collect();
    let loaded: AppConfig = toml::from_str(&older_toml).unwrap();
    assert_eq!(loaded.fps, 30);
    assert_eq!(loaded.voice_app, None);
    assert_eq!(loaded.mic_device_id, None);
    assert_eq!(loaded.mic_device_name, None);

    // Older IPC CaptureTargets JSON without microphones / voice_apps still deserializes.
    let older_targets = r#"{"windows":[],"displays":[]}"#;
    let targets: CaptureTargets = serde_json::from_str(older_targets).unwrap();
    assert!(targets.microphones.is_empty());
    assert!(targets.voice_apps.is_empty());

    // Friendly names for known and unknown voice apps.
    assert_eq!(voice_app_name("Discord.exe"), "Discord");
    assert_eq!(voice_app_name("DiscordPTB.exe"), "Discord PTB");
    assert_eq!(voice_app_name("DiscordCanary.exe"), "Discord Canary");
    assert_eq!(voice_app_name("TeamSpeak.exe"), "TeamSpeak");
    assert_eq!(voice_app_name("ts3client_win64.exe"), "TeamSpeak 3");
    assert_eq!(voice_app_name("Mumble.exe"), "Mumble");
    assert_eq!(voice_app_name("Guilded.exe"), "Guilded");
    assert_eq!(voice_app_name("Zoom.exe"), "Zoom");
    assert_eq!(voice_app_name("Slack.exe"), "Slack");
    assert_eq!(voice_app_name("Telegram.exe"), "Telegram");
    assert_eq!(voice_app_name("WhatsApp.exe"), "WhatsApp");
    assert_eq!(voice_app_name("Steam.exe"), "Steam");
    assert_eq!(voice_app_name("ms-teams.exe"), "Microsoft Teams");
    assert_eq!(voice_app_name("Skype.exe"), "Skype");
    assert_eq!(voice_app_name("Element.exe"), "Element");
    assert_eq!(voice_app_name("CustomVoip.exe"), "CustomVoip");
    assert_eq!(voice_app_label("brave.exe"), "Brave");
}

#[test]
fn capture_status_elevation_fields_are_backwards_compatible() {
    use metal_core::models::CaptureStatus;

    let older_json = r#"{
        "state": "buffering",
        "active_game": "Marvel Rivals",
        "active_exe": "Marvel-Win64-Shipping.exe",
        "encoder": "nvenc",
        "buffer_seconds": 60,
        "fps": 60,
        "resolution": "p1080",
        "recording_elapsed_secs": 0,
        "last_error": null
    }"#;
    let parsed: CaptureStatus = serde_json::from_str(older_json).unwrap();
    assert!(!parsed.daemon_elevated);
    assert_eq!(parsed.elevated_target, None);

    let elevated = CaptureStatus {
        daemon_elevated: false,
        elevated_target: Some("Marvel Rivals".into()),
        ..CaptureStatus::default()
    };
    let wire = serde_json::to_string(&elevated).unwrap();
    let decoded: CaptureStatus = serde_json::from_str(&wire).unwrap();
    assert!(!decoded.daemon_elevated);
    assert_eq!(decoded.elevated_target.as_deref(), Some("Marvel Rivals"));
}

#[test]
fn the_webcam_always_fits_on_the_picture() {
    use metal_core::webcam::WebcamSpot;
    let hd = (1920, 1080);
    let cam = (1280, 720);
    assert_eq!(WebcamSpot::default().place(hd, cam), (1440, 810, 480, 270));
    let spot = |x, y, width| WebcamSpot { x, y, width };
    assert_eq!(spot(0.0, 0.0, 0.25).place(hd, cam), (0, 0, 480, 270));
    assert_eq!(spot(0.5, 0.5, 0.25).place(hd, cam), (720, 405, 480, 270));
    assert_eq!(spot(0.0, 1.0, 0.25).place(hd, (640, 480)), (0, 720, 480, 360), "keeps its shape");
    for bad in [spot(-3.0, 9.0, 50.0), spot(f32::NAN, f32::INFINITY, f32::NAN)] {
        for frame in [hd, (160, 90), (1080, 1920), (64, 2000), (1, 1)] {
            for cam in [cam, (480, 640), (0, 0)] {
                let (x, y, w, h) = bad.place(frame, cam);
                assert!(w > 0 && h > 0 && x + w <= frame.0 && y + h <= frame.1);
            }
        }
    }
    // Settings from before the webcam.
    let old: AppConfig = toml::from_str("fps = 30").unwrap();
    assert!(!old.webcam_enabled && !old.webcam_in_screenshots);
}
