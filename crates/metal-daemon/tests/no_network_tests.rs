//! In its own process, so no other test's requests are counted.

use metal_cloud::http::requests_sent;
use metal_core::config::AppConfig;
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, DriveActivity};
use metal_core::traits::LibraryStore;
use metal_daemon::uploader::{google_drive, News, Setup, Uploader};
use std::time::Duration;

#[test]
fn the_recorder_requests_nothing_while_drive_is_not_connected() {
    let dir = tempfile::tempdir().unwrap();
    let clip = ClipMetadata {
        id: "clip".into(),
        created_at: chrono::Utc::now() + chrono::Duration::hours(1),
        file_path: dir.path().join("clip.mp4"),
        made_by_us: true,
        ..ClipMetadata::default()
    };
    std::fs::write(&clip.file_path, "video").unwrap();
    FsLibraryStore::new(dir.path().into()).save_sidecar(&clip).unwrap();
    let state_path = dir.path().join("cloud.json");
    let config = AppConfig { clips_dir: dir.path().into(), ..AppConfig::default() };
    // The real Drive, with settings of its own, so it never finds the user's sign-in.
    let uploader = Uploader::start(Setup {
        state_path: state_path.clone(),
        config: config.clone(),
        ffmpeg: None,
        connect: google_drive(&dir.path().join("config.toml")),
        busy: Box::new(|_| None),
        check_every: Duration::ZERO,
    });
    for news in [News::SignIn, News::Upload(clip.file_path), News::Settings(Box::new(config))] {
        uploader.tell(news);
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(uploader.status().unwrap().activity, DriveActivity::Off);
    uploader.finish();
    assert_eq!(requests_sent(), 0);
    assert!(!state_path.exists(), "and nothing is kept");
}
