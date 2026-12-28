use chrono::Utc;
use metal_core::models::ClipMetadata;
use metal_ui::theme::{format_buffer_length, format_bytes, format_duration, format_when};
use metal_ui::views::library::{filter_clips, ClipTypeFilter, LibraryFilterState};
use metal_ui::widgets::elide_middle;
use std::path::PathBuf;

fn sample_clip(id: &str, game: &str, title: &str, is_session: bool) -> ClipMetadata {
    ClipMetadata {
        id: id.into(),
        title: title.into(),
        game: game.into(),
        created_at: Utc::now(),
        duration_secs: 60.0,
        width: 1920,
        height: 1080,
        fps: 60,
        size_bytes: 10 * 1024 * 1024,
        file_path: PathBuf::from("clip.mp4"),
        thumbnail_path: None,
        is_full_recording: is_session,
        made_by_us: true,
        ..ClipMetadata::default()
    }
}

#[test]
fn library_filter_by_type_game_and_search() {
    let clips = vec![
        sample_clip("1", "VALORANT", "Ace on Ascent", false),
        sample_clip("2", "Counter-Strike 2", "Mirage Clutch", false),
        sample_clip("3", "VALORANT", "Ranked Session", true),
    ];

    let mut f = LibraryFilterState::default();
    assert_eq!(filter_clips(&clips, &f, None).len(), 3);

    f.clip_type = ClipTypeFilter::Sessions;
    assert_eq!(filter_clips(&clips, &f, None).len(), 1);
    assert_eq!(filter_clips(&clips, &f, None)[0].id, "3");

    f.clip_type = ClipTypeFilter::Clips;
    f.selected_game = Some("VALORANT".into());
    assert_eq!(filter_clips(&clips, &f, None).len(), 1);
    assert_eq!(filter_clips(&clips, &f, None)[0].id, "1");

    f.selected_game = None;
    f.search_query = "mirage".into();
    assert_eq!(filter_clips(&clips, &f, None).len(), 1);
    assert_eq!(filter_clips(&clips, &f, None)[0].id, "2");
}

#[test]
fn format_helpers_display_cleanly() {
    assert_eq!(format_duration(125.0), "2:05");
    assert_eq!(format_bytes(512), "512 B");
    assert_eq!(format_bytes(1024 * 1024 * 15), "15.0 MB");
}

#[test]
fn clip_times_are_local_and_relative() {
    use chrono::{Duration, Local, TimeZone};
    let now = Local.with_ymd_and_hms(2026, 6, 15, 20, 0, 0).unwrap();
    let at = |t: chrono::DateTime<Local>| format_when(t.with_timezone(&Utc), now);
    assert_eq!(at(now - Duration::hours(2)), "Today 18:00");
    assert_eq!(at(now - Duration::hours(23)), "Yesterday 21:00");
    assert_eq!(at(now - Duration::days(5)), "Jun 10 20:00");
    assert_eq!(at(now - Duration::days(400)), "May 11, 2025");
}

#[test]
fn long_paths_keep_their_drive_and_file_name() {
    let path = r"C:\Users\Someone\Videos\A Very Long Folder Name\Metal TV\clip_01.mp4";
    let short = elide_middle(path, 40);
    assert_eq!(short.chars().count(), 40);
    assert!(short.starts_with(r"C:\Users"));
    assert!(short.ends_with("clip_01.mp4"));
    assert_eq!(elide_middle("clip.mp4", 40), "clip.mp4");
    assert_eq!(format_buffer_length(30), "last 30 seconds");
    assert_eq!(format_buffer_length(120), "last 2 minutes");
    assert_eq!(format_buffer_length(210), "last 3 min 30 s");
}

#[test]
fn size_estimate_does_not_promise_the_limit() {
    use metal_core::models::ExportTarget;
    use metal_ui::views::viewer::size_estimate;
    let clip = sample_clip("1", "VALORANT", "Ace", false); // 60 s, 10 MB
    assert_eq!(size_estimate(&clip, 10.0, ExportTarget::Discord20Mb), "Up to 20 MB");
    assert_eq!(size_estimate(&clip, 30.0, ExportTarget::Original), "About 5.0 MB");
}

#[test]
fn status_says_when_the_app_to_record_is_not_open() {
    use metal_core::models::CaptureStatus;
    let status = CaptureStatus {
        clip_hotkey_ok: true,
        waiting_for: Some("Discord to open".into()),
        ..CaptureStatus::default()
    };
    let (_, text) = metal_ui::views::titlebar::format_status_pill(&status, true, "F8");
    assert_eq!(text, "Waiting for Discord to open");
}

#[test]
fn reloading_the_library_finds_new_clips_and_keeps_known_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = metal_ui::app::MetalApp::new(Some(dir.path().to_path_buf()));
    std::fs::write(dir.path().join("a.mp4"), b"x").unwrap();
    app.refresh_library();
    let id = app.clips[0].id.clone();
    std::fs::write(dir.path().join("b.mp4"), b"x").unwrap();
    app.refresh_library();
    assert_eq!(app.clips.len(), 2);
    assert!(app.clips.iter().any(|c| c.id == id));
}

#[test]
fn background_reload_shows_new_clips_and_counts_only_ours_against_the_limit() {
    use metal_core::library::FsLibraryStore;
    use metal_core::traits::LibraryStore;
    let dir = tempfile::tempdir().unwrap();
    let mut app = metal_ui::app::MetalApp::new(Some(dir.path().to_path_buf()));
    assert!(app.clips.is_empty());

    std::fs::write(dir.path().join("someone_elses.mp4"), vec![0u8; 500]).unwrap();
    let ours = ClipMetadata {
        file_path: dir.path().join("ours.mp4"),
        ..sample_clip("ours", "VALORANT", "Ace", false)
    };
    std::fs::write(&ours.file_path, vec![0u8; 300]).unwrap();
    FsLibraryStore::new(dir.path().to_path_buf())
        .save_sidecar(&ours)
        .unwrap();

    app.reload_library();
    let ctx = egui::Context::default();
    metal_ui::theme::apply_theme(&ctx);
    let started = std::time::Instant::now();
    while app.clips.len() < 2 && started.elapsed().as_secs() < 5 {
        let _ = ctx.run(egui::RawInput::default(), |c| app.render_ui(c));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(app.clips.len(), 2);
    assert_eq!((app.used_bytes, app.capped_bytes), (800, 300));
}
