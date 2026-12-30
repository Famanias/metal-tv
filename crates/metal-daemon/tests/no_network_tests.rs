//! In its own process, so no other test's requests are counted.

use metal_cloud::http::requests_sent;
use metal_cloud::secrets::SecretStore;
use metal_core::config::AppConfig;
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, DriveActivity};
use metal_core::traits::LibraryStore;
use metal_daemon::discord::{self, Poster};
use metal_daemon::uploader::{google_drive, News, Setup, Uploader};
use std::time::Duration;

#[test]
fn the_recorder_requests_nothing_while_drive_and_discord_are_off() {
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
    let config_path = dir.path().join("config.toml");
    let poster = Poster::start(discord::Setup {
        config_path: config_path.clone(),
        config: config.clone(),
        ffmpeg: None,
        secrets: SecretStore::for_config(&config_path),
        busy: Box::new(|_| None),
        check_every: Duration::ZERO,
        announce: Box::new(|_, title, why| panic!("{title}: {why}")),
    });
    poster.new_clips().add(&clip);
    poster.configure(&config);
    let uploader = Uploader::start(Setup {
        state_path: state_path.clone(),
        config: config.clone(),
        ffmpeg: None,
        connect: google_drive(&config_path),
        busy: Box::new(|_| None),
        check_every: Duration::ZERO,
        recycle: |_| Err(std::io::Error::other("not in this test")),
    });
    for news in [News::SignIn, News::Upload(clip.file_path), News::Settings(Box::new(config))] {
        uploader.tell(news);
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(uploader.status().unwrap().activity, DriveActivity::Off);
    assert_eq!(poster.status().activity, DriveActivity::Off);
    uploader.finish();
    poster.finish();
    assert_eq!(requests_sent(), 0);
    assert!(!state_path.exists(), "and nothing is kept");
    assert!(!dir.path().join("discord.json").exists());
}
