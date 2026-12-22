use chrono::{Duration, Utc};
use metal_core::bitrate::{compute_target_bitrate_kbps, estimate_size_mb};
use metal_core::brand::{
    APPDATA_DIR_NAME, APP_NAME, DAEMON_MUTEX_NAME, IPC_PIPE_NAME, SAVE_DIR_NAME,
};
use metal_core::config::AppConfig;
use metal_core::games::GameDetector;
use metal_core::ipc::{decode_ndjson, encode_ndjson, IpcRequest, IpcResponse};
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioMix, CaptureStatus, ClipMetadata, EncoderKind, ResolutionPreset};
use metal_core::sanitize::{build_clip_filename, resolve_unique_path, sanitize_filename_segment};
use metal_core::traits::LibraryStore;
use std::collections::HashMap;
use tempfile::tempdir;

#[test]
fn brand_constants_are_non_empty() {
    assert_eq!(APP_NAME, "Metal TV");
    assert_eq!(SAVE_DIR_NAME, "Metal TV");
    assert!(IPC_PIPE_NAME.starts_with(r"\\.\pipe\"));
    assert!(!DAEMON_MUTEX_NAME.is_empty());
    assert!(!APPDATA_DIR_NAME.is_empty());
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
        status: CaptureStatus::default(),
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
        has_mic_track: true,
        is_full_recording: false,
        audio_mix: AudioMix::default(),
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
        has_mic_track: true,
        is_full_recording: false,
        audio_mix: AudioMix::default(),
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
    assert_eq!(evicted, 1);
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
