use metal_cloud::details::ClipDetails;
use metal_core::changes::{PhoneBookmark, PhoneChange};
use metal_core::edit::{EditList, Segment};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipKind, ClipMetadata, SessionEvent};
use metal_core::traits::LibraryStore;

#[test]
fn details_name_clips_by_id_and_say_when_an_edit_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    let event = |kind: &str| SessionEvent {
        at_ms: 5,
        kind: kind.into(),
        source: "hotkey".into(),
        label: String::new(),
    };
    let [clip, joined] = ["clip", "joined"].map(|id| {
        let clip = ClipMetadata {
            id: id.into(),
            title: "Ace".into(),
            map: "Mirage".into(),
            file_path: dir.path().join(format!("{id}.mp4")),
            events: vec![event("bookmark"), event("kill")],
            ..ClipMetadata::default()
        };
        store.save_sidecar(&clip).unwrap();
        clip
    });
    let part = |path| Segment::new(path, 1.0, 2.0);
    let edit = EditList {
        segments: vec![
            part(clip.file_path.clone()),
            part(joined.file_path),
            part(dir.path().join("deleted.mp4")),
        ],
        ..EditList::default()
    };
    edit.save(&clip.file_path).unwrap();

    let details = ClipDetails::new(&clip, "video-id".into(), None);
    let parts = &details.edit.as_ref().unwrap().parts;
    let parts: Vec<_> = parts.iter().map(|p| p.clip.as_deref()).collect();
    assert_eq!(parts, [Some("clip"), Some("joined"), None]);
    assert_eq!(details.bookmarks, [event("bookmark")]);
    assert_eq!(details.events, clip.events, "kills as well");
    assert_eq!(details.map, "Mirage");
    assert!(!details.edit_unreadable);
    let json = serde_json::to_string(&details).unwrap();
    let folder = dir.path().file_name().unwrap().to_str().unwrap();
    assert!(!json.contains(folder) && !json.contains(".mp4"), "{json}");
    assert_eq!(serde_json::from_str::<ClipDetails>(&json).unwrap(), details);

    std::fs::write(EditList::path_for(&clip.file_path), "{ half").unwrap();
    let details = ClipDetails::new(&clip, "video-id".into(), None);
    assert!(details.edit_unreadable && details.edit.is_none());
}

#[test]
fn details_say_what_kind_of_clip_it_is() {
    let kind = |path: &str, is_full_recording| {
        let clip = ClipMetadata { file_path: path.into(), is_full_recording, ..ClipMetadata::default() };
        serde_json::to_value(ClipDetails::new(&clip, String::new(), None)).unwrap()
    };
    assert_eq!(kind("clips/a.mp4", false)["kind"], "clip");
    assert_eq!(kind("clips/a.mp4", true)["kind"], "session");
    let mut details = kind("clips/exports/a.mp4", false);
    assert_eq!(details["kind"], "export");
    let read = |json| serde_json::from_value::<ClipDetails>(json).unwrap().kind;
    assert_eq!(read(details.clone()), Some(ClipKind::Export));
    details.as_object_mut().unwrap().remove("kind");
    details.as_object_mut().unwrap().remove("map");
    assert_eq!(read(details), None, "from before it was added");
}

#[test]
fn details_of_a_clip_that_left_this_pc_can_still_be_changed() {
    let clip = ClipMetadata { title: "Old".into(), tags: vec!["best".into()], ..ClipMetadata::default() };
    let mut details = ClipDetails::new(&clip, "video-id".into(), None);
    // As older versions wrote them.
    let mark = SessionEvent { at_ms: 5, kind: "bookmark".into(), source: "hotkey".into(), label: String::new() };
    details.bookmarks = vec![mark.clone()];
    let first = PhoneChange {
        at: "2026-12-30T09:00:00Z".parse().unwrap(),
        title: Some("First".into()),
        remove_tags: vec!["Best".into()],
        bookmarks: vec![PhoneBookmark { at_ms: 9, label: "Ace".into() }],
        ..PhoneChange::default()
    };
    let second = PhoneChange {
        at: "2026-12-30T09:01:00Z".parse().unwrap(),
        title: Some("Second".into()),
        ..PhoneChange::default()
    };
    details.apply([&first, &second]);
    assert_eq!((details.title.as_str(), details.tags.len()), ("Second", 0));
    let new = SessionEvent { at_ms: 9, source: "phone".into(), label: "Ace".into(), ..mark.clone() };
    assert_eq!(details.events, [mark, new]);
    assert_eq!(details.bookmarks, details.events);
}
