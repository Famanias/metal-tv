use metal_core::edit::{
    load_blur_presets, locate, original_is_shareable, save_blur_presets, total_duration, BlurBox,
    BlurPreset, BlurStyle, EditList, Segment, TrackVolume,
};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, TrackKind};
use metal_core::sanitize::resolve_unique_path;
use metal_core::traits::LibraryStore;
use tempfile::tempdir;

const BOX: BlurBox = BlurBox::new(0.1, 0.2, 0.3, 0.1, BlurStyle::Solid);

#[test]
fn splitting_lands_on_a_frame_and_keeps_the_total() {
    let mut edit = EditList {
        segments: vec![Segment::new("a.mp4", 10.0, 20.0), Segment::new("b.mp4", 0.0, 5.0)],
        ..EditList::default()
    };
    assert!(edit.split(12.004, 60), "12 s in is 2 s into the second part");
    assert_eq!(edit.segments.len(), 3);
    assert_eq!(edit.segments[1], Segment::new("b.mp4", 0.0, 2.0));
    assert_eq!(edit.segments[2], Segment::new("b.mp4", 2.0, 5.0));
    assert!((total_duration(&edit.segments) - 15.0).abs() < 1e-9);
    assert!(!edit.split(12.0, 60), "there's already a cut there");
    assert_eq!(locate(&edit.segments, 10.0), Some((1, 10.0)), "a cut belongs to the part after it");
    assert_eq!(locate(&edit.segments, 99.0), Some((2, 12.0)));
}

#[test]
fn a_blurred_clip_is_never_shareable_and_stays_so_after_a_rename() {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().to_path_buf());
    let video = dir.path().join("clip.mp4");
    std::fs::write(&video, b"x").unwrap();
    assert!(original_is_shareable(&video));

    let edit = EditList {
        segments: vec![Segment::new(&video, 1.0, 2.0), Segment::new("other.mp4", 0.0, 1.0)],
        blur: vec![BOX],
        ..EditList::default()
    };
    edit.save(&video).unwrap();
    assert_eq!(EditList::load(&video).unwrap(), edit);
    assert!(!original_is_shareable(&video));

    let clip = ClipMetadata {
        file_path: video.clone(),
        ..ClipMetadata::default()
    };
    let renamed = store.rename_clip(&clip, "ace").unwrap();
    assert!(!original_is_shareable(&renamed.file_path));
    let moved = EditList::load(&renamed.file_path).unwrap();
    assert_eq!(moved.segments[0].source, renamed.file_path, "its own parts follow it");

    // An unreadable edit may have been hiding something.
    std::fs::write(EditList::path_for(&renamed.file_path), "{").unwrap();
    assert!(!original_is_shareable(&renamed.file_path));

    // Restoring only the video from the Recycle Bin must not show what was hidden.
    store.delete_clip(&renamed, &|f| std::fs::remove_file(f)).unwrap();
    assert!(!renamed.file_path.exists());
    assert!(!original_is_shareable(&renamed.file_path));
    // A new clip doesn't take over the deleted one's name, and with it the hidden parts.
    assert!(resolve_unique_path(dir.path(), "ace", "mp4").ends_with("ace (2).mp4"));

    // Nothing left to remember means no file.
    edit.save(&video).unwrap();
    EditList::default().save(&video).unwrap();
    assert!(!EditList::path_for(&video).exists());
}

#[test]
fn blur_presets_round_trip() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("blur-presets.json");
    assert_eq!(load_blur_presets(&path).unwrap(), []);
    let presets = [BlurPreset {
        name: "Chat".into(),
        game: Some("VALORANT".into()),
        boxes: vec![BOX],
    }];
    save_blur_presets(&path, &presets).unwrap();
    assert_eq!(load_blur_presets(&path).unwrap(), presets);
}

#[test]
fn volumes_trim_and_thumbnail_are_kept_and_older_edits_still_open() {
    let dir = tempdir().unwrap();
    let video = dir.path().join("clip.mp4");
    let volume = |kind, gain, muted| TrackVolume::new(kind, gain, muted);
    let edit = EditList {
        volumes: vec![
            volume(TrackKind::Game, 0.5, false),
            volume(TrackKind::Voice, 0.0, false),
            volume(TrackKind::Mic, 1.0, true),
        ],
        trim: Some((1.5, 4.0)),
        thumbnail_at: Some(2.0),
        ..EditList::default()
    };
    edit.save(&video).unwrap();
    assert_eq!(EditList::load(&video).unwrap(), edit);
    assert_eq!(edit.silent(), [TrackKind::Voice, TrackKind::Mic]);

    std::fs::write(EditList::path_for(&video), r#"{"segments":[],"blur":[]}"#).unwrap();
    assert_eq!(EditList::load(&video).unwrap(), EditList::default());
}

#[test]
fn a_clip_with_muted_sound_is_never_shareable_and_a_restored_one_neither() {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().to_path_buf());
    let save = |name: &str, kind, gain, muted| {
        let video = dir.path().join(name);
        std::fs::write(&video, b"x").unwrap();
        let edit = EditList { volumes: vec![TrackVolume::new(kind, gain, muted)], ..EditList::default() };
        edit.save(&video).unwrap();
        video
    };
    assert!(original_is_shareable(&save("quiet.mp4", TrackKind::Mic, 0.01, false)));
    // 0.4% is shown as 0%.
    for (gain, muted) in [(1.0, true), (0.0, false), (0.004, false)] {
        let video = save("clip.mp4", TrackKind::Mic, gain, muted);
        assert!(!original_is_shareable(&video), "{gain} {muted}");
        let clip = ClipMetadata { file_path: video.clone(), ..ClipMetadata::default() };
        store.delete_clip(&clip, &|f| std::fs::remove_file(f)).unwrap();
        assert!(!video.exists() && EditList::path_for(&video).exists());
        assert!(!original_is_shareable(&video));
    }
}

#[test]
fn a_crop_keeps_the_chosen_part_of_the_picture() {
    use metal_core::edit::{Crop, CropShape};
    let near = |a: (f32, f32, f32, f32), b: [f32; 4]| {
        assert!([a.0, a.1, a.2, a.3].iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001), "{a:?} {b:?}");
    };
    let tall = 81.0 / 256.0;
    let crop = |shape, at| Crop { shape, at };
    near(crop(CropShape::Tall, 0.5).area((1920, 1080)), [(1.0 - tall) / 2.0, 0.0, tall, 1.0]);
    near(crop(CropShape::Tall, 1.0).area((1920, 1080)), [1.0 - tall, 0.0, tall, 1.0]);
    near(crop(CropShape::Square, 0.0).area((1080, 1920)), [0.0, 0.0, 1.0, 0.5625]);
    near(crop(CropShape::Square, f32::NAN).area((100, 100)), [0.0, 0.0, 1.0, 1.0]);
}
