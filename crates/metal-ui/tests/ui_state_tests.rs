use chrono::Utc;
use metal_core::models::{AudioMix, ClipMetadata};
use metal_ui::theme::{format_bytes, format_duration};
use metal_ui::views::library::{filter_clips, ClipTypeFilter, LibraryFilterState};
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
        has_mic_track: true,
        is_full_recording: is_session,
        audio_mix: AudioMix::default(),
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
    assert_eq!(filter_clips(&clips, &f).len(), 3);

    f.clip_type = ClipTypeFilter::Sessions;
    assert_eq!(filter_clips(&clips, &f).len(), 1);
    assert_eq!(filter_clips(&clips, &f)[0].id, "3");

    f.clip_type = ClipTypeFilter::Clips;
    f.selected_game = Some("VALORANT".into());
    assert_eq!(filter_clips(&clips, &f).len(), 1);
    assert_eq!(filter_clips(&clips, &f)[0].id, "1");

    f.selected_game = None;
    f.search_query = "mirage".into();
    assert_eq!(filter_clips(&clips, &f).len(), 1);
    assert_eq!(filter_clips(&clips, &f)[0].id, "2");
}

#[test]
fn format_helpers_display_cleanly() {
    assert_eq!(format_duration(125.0), "02:05");
    assert_eq!(format_bytes(512), "512 B");
    assert_eq!(format_bytes(1024 * 1024 * 15), "15.0 MB");
}
