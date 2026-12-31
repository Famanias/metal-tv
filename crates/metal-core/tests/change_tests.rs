use chrono::{DateTime, Duration, Utc};
use metal_core::changes::{DeleteFrom, PhoneBookmark, PhoneChange};
use metal_core::edit::{BlurBox, BlurStyle, Crop, CropShape, EditList, Segment, TrackVolume};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, SessionEvent, TrackKind};
use metal_core::traits::LibraryStore;
use std::path::PathBuf;
use tempfile::TempDir;

struct Rig {
    _dir: TempDir,
    store: FsLibraryStore,
    clip: PathBuf,
}

fn event(kind: &str, at_ms: u64, label: &str) -> SessionEvent {
    SessionEvent { at_ms, kind: kind.into(), source: "hotkey".into(), label: label.into() }
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    let clip = dir.path().join("Game_2026-12-30.mp4");
    std::fs::write(&clip, "video").unwrap();
    let details = ClipMetadata {
        id: "clip".into(),
        title: "Game_2026-12-30".into(),
        file_path: clip.clone(),
        duration_secs: 30.0,
        tags: vec!["Ranked".into(), "ace".into()],
        events: vec![event("bookmark", 2000, ""), event("kill", 5000, "Triple Kill")],
        ..ClipMetadata::default()
    };
    store.save_sidecar(&details).unwrap();
    Rig { _dir: dir, store, clip }
}

impl Rig {
    fn apply(&self, change: PhoneChange) -> bool {
        self.store.apply_phone_change(&self.clip, &change).unwrap()
    }

    fn saved(&self) -> ClipMetadata {
        FsLibraryStore::saved_details(&self.clip).unwrap()
    }
}

fn at(minutes: i64) -> DateTime<Utc> {
    Utc::now() + Duration::minutes(minutes)
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_string()).collect()
}

#[test]
fn a_change_from_the_phone_only_touches_what_is_in_it() {
    let rig = rig();
    let change = PhoneChange {
        at: at(0),
        title: Some("  Last\nalive  ".into()),
        remove_tags: words(&["RANKED"]),
        add_tags: words(&["#Best  clutches", "Ace"]),
        bookmarks: vec![
            PhoneBookmark { at_ms: 3000, label: "Peek".into() },
            PhoneBookmark { at_ms: 2000, label: "Start".into() },
            PhoneBookmark { at_ms: 31_000, label: "After the end".into() },
        ],
        ..PhoneChange::default()
    };
    assert!(rig.apply(change.clone()));
    let clip = rig.saved();
    assert_eq!((clip.title.as_str(), clip.note.as_str(), clip.favorite), ("Last alive", "", false));
    assert_eq!(clip.tags, ["ace", "Best clutches"]);
    let peek = SessionEvent { source: "phone".into(), ..event("bookmark", 3000, "Peek") };
    assert_eq!(clip.events, [event("bookmark", 2000, "Start"), peek, event("kill", 5000, "Triple Kill")]);
    assert!(clip.rename_file && rig.clip.exists(), "the app renames the file");

    assert!(!rig.apply(change), "twice is the same as once");
    assert_eq!(rig.saved(), clip);

    // The app does it by giving the clip the title it already has.
    let renamed = rig.store.rename_clip(&clip, &clip.title).unwrap();
    assert!(renamed.file_path.ends_with("Last alive.mp4") && !renamed.rename_file);
    assert_eq!(renamed.changed["title"], clip.changed["title"], "that isn't a change of the title");
}

#[test]
fn the_newest_change_of_each_detail_wins() {
    let rig = rig();
    rig.store
        .update_clip(&rig.clip, |c| {
            c.note = "From the PC".into();
            c.tags.retain(|t| t != "ace");
            c.events.remove(0);
        })
        .unwrap();
    let change = |minutes| PhoneChange {
        at: at(minutes),
        note: Some("From the phone".into()),
        favorite: Some(true),
        add_tags: words(&["ACE"]),
        bookmarks: vec![PhoneBookmark { at_ms: 2000, label: "Named".into() }],
        ..PhoneChange::default()
    };
    assert!(rig.apply(change(-5)));
    let clip = rig.saved();
    assert!(clip.favorite, "nobody changed that here");
    assert_eq!((clip.note.as_str(), clip.tags), ("From the PC", words(&["Ranked"])));
    assert_eq!(clip.events, [event("kill", 5000, "Triple Kill")], "it stays deleted");

    assert!(rig.apply(change(5)));
    let clip = rig.saved();
    assert_eq!((clip.note.as_str(), clip.tags), ("From the phone", words(&["Ranked", "ACE"])));
    assert_eq!(clip.events.len(), 2);

    // Later still, on the PC. It was made at the PC's own time, before the phone's.
    let old = PhoneChange { at: at(1), favorite: Some(false), remove_bookmarks: vec![2000], ..PhoneChange::default() };
    assert!(!rig.apply(old));
    let gone = PhoneChange { at: at(6), remove_bookmarks: vec![2000, 5000], ..PhoneChange::default() };
    assert!(rig.apply(gone));
    assert_eq!(rig.saved().events, [event("kill", 5000, "Triple Kill")], "only bookmarks can be removed");
}

#[test]
fn a_change_reads_what_the_phone_writes_and_limits_it() {
    let json = br#"{"version":1,"at":"2026-12-30T09:00:00.5Z","clips":["a"],"renamed_album":"Best","new":1,
        "remove_tags":["Best"],"add_tags":["best"],"delete":"drive_and_pc"}"#;
    let arrived = "2026-12-30T08:00:00Z".parse().unwrap();
    let change = PhoneChange::read(json, arrived).unwrap();
    assert_eq!(change.at, arrived, "its clock was ahead");
    assert_eq!(change.delete, Some(DeleteFrom::DriveAndPc));
    assert!(change.is_for("a", &[]) && change.is_for("b", &words(&["BEST"])) && !change.is_for("b", &[]));
    assert!(PhoneChange::read(b"{ half", arrived).is_none());

    let rig = rig();
    let long = "x".repeat(20_000);
    let change = PhoneChange { at: at(0), title: Some(long.clone()), note: Some(long), ..PhoneChange::default() };
    assert!(rig.apply(change));
    assert_eq!((rig.saved().title.len(), rig.saved().note.len()), (200, 10_000));
    assert!(!rig.apply(PhoneChange { at: at(1), title: Some(" \n".into()), ..PhoneChange::default() }));
}

#[test]
fn another_spelling_of_an_album_is_kept() {
    let rig = rig();
    let change = PhoneChange {
        at: at(0),
        renamed_album: Some("ranked".into()),
        remove_tags: words(&["ranked"]),
        add_tags: words(&["RANKED"]),
        ..PhoneChange::default()
    };
    assert!(rig.apply(change));
    assert_eq!(rig.saved().tags, ["ace", "RANKED"]);
}

const HERE: BlurBox = BlurBox::new(0.1, 0.1, 0.2, 0.2, BlurStyle::Solid);

/// An edit as the phone writes it.
fn phone_edit(at: DateTime<Utc>, parts: &str) -> PhoneChange {
    let json = format!(
        r#"{{"version":2,"at":"{}","clips":["clip"],"edit":{{"parts":[{parts}],
        "blur":[{{"x":0.5,"y":0.5,"w":0.25,"h":0.25,"during":[2.0,4.5],"phone":true}}],
        "volumes":[{{"kind":"game","gain":1.0,"muted":true,"phone":true}},{{"kind":"mic","gain":2.0,"muted":false,"phone":true}}],
        "trim":null,"crop":{{"shape":"tall","at":0.25}}}}}}"#,
        at.to_rfc3339()
    );
    PhoneChange::read(json.as_bytes(), Utc::now() + Duration::days(1)).unwrap()
}

#[test]
fn an_edit_from_the_phone_keeps_what_this_pc_hides_and_mutes() {
    let rig = rig();
    let old = EditList {
        blur: vec![HERE],
        volumes: vec![TrackVolume::new(TrackKind::Mic, 1.0, true)],
        trim: Some((1.0, 9.0)),
        thumbnail_at: Some(3.0),
        ..EditList::default()
    };
    rig.store.save_edit(&rig.clip, "clip", &old).unwrap();
    let parts = r#"{"clip":"clip","start":1.0,"end":3.0},{"clip":"clip","start":5.0,"end":8.0}"#;
    assert!(rig.apply(phone_edit(at(1), parts)));
    let edit = EditList::load(&rig.clip).unwrap();
    assert_eq!(edit.segments, [Segment::new(&rig.clip, 1.0, 3.0), Segment::new(&rig.clip, 5.0, 8.0)]);
    assert_eq!((edit.trim, edit.thumbnail_at), (None, Some(3.0)));
    assert_eq!(edit.crop, Some(Crop { shape: CropShape::Tall, at: 0.25 }));
    let phones = BlurBox { during: Some((2.0, 4.5)), phone: true, ..BlurBox::new(0.5, 0.5, 0.25, 0.25, BlurStyle::default()) };
    let mut kinds = edit.silent();
    assert_eq!(edit.blur, [HERE, phones]);
    kinds.sort_by_key(|k| *k as u8);
    let mut both = vec![TrackKind::Game, TrackKind::Mic];
    both.sort_by_key(|k| *k as u8);
    assert_eq!(kinds, both);

    // What the phone hid and muted, it can bring back.
    let mut change = phone_edit(at(2), "");
    let new = change.edit.as_mut().unwrap();
    new.blur.clear();
    new.volumes.clear();
    assert!(rig.apply(change));
    let edit = EditList::load(&rig.clip).unwrap();
    assert_eq!((&edit.blur, edit.silent()), (&vec![HERE], vec![TrackKind::Mic]));
    assert!(edit.segments.is_empty());
}

#[test]
fn the_newest_edit_wins() {
    let rig = rig();
    let here = EditList { trim: Some((1.0, 2.0)), ..EditList::default() };
    rig.store.save_edit(&rig.clip, "clip", &here).unwrap();
    assert!(!rig.apply(phone_edit(at(-1), "")));
    assert_eq!(EditList::load(&rig.clip).unwrap(), here);

    // Another picture for the library isn't an edit of the clip.
    let other = self::rig();
    let picture = EditList { thumbnail_at: Some(1.0), ..EditList::default() };
    other.store.save_edit(&other.clip, "clip", &picture).unwrap();
    assert!(other.saved().changed.is_empty());
    assert!(other.apply(phone_edit(at(-1), "")));
    assert_eq!(EditList::load(&other.clip).unwrap().thumbnail_at, Some(1.0));
}

#[test]
fn an_edit_from_the_phone_finds_the_clips_it_joins() {
    let rig = rig();
    let other = rig.clip.with_file_name("Other.mp4");
    std::fs::write(&other, "video").unwrap();
    rig.store.save_sidecar(&ClipMetadata { id: "other".into(), file_path: other.clone(), ..ClipMetadata::default() }).unwrap();
    let parts = r#"{"clip":"clip","start":0.0,"end":3.0},{"clip":"other","start":5.0,"end":8.0}"#;
    assert!(rig.apply(phone_edit(at(1), parts)));
    let joined = EditList::load(&rig.clip).unwrap().segments;
    assert_eq!(joined, [Segment::new(&rig.clip, 0.0, 3.0), Segment::new(&other, 5.0, 8.0)]);

    // Without one of them, the parts stay and the rest is done.
    let mut change = phone_edit(at(2), &parts.replace("other", "gone"));
    change.edit.as_mut().unwrap().crop = None;
    assert!(rig.apply(change));
    let edit = EditList::load(&rig.clip).unwrap();
    assert_eq!((edit.segments, edit.crop), (joined, None));
}

#[test]
fn an_edit_that_cannot_be_read_or_used_replaces_nothing() {
    let rig = rig();
    let backwards = r#"{"clip":"clip","start":3.0,"end":1.0}"#;
    assert!(!rig.apply(phone_edit(at(1), backwards)));
    assert_eq!(EditList::load(&rig.clip).unwrap(), EditList::default());
    std::fs::write(EditList::path_for(&rig.clip), "{ half").unwrap();
    assert!(!rig.apply(phone_edit(at(1), "")));
    assert_eq!(std::fs::read_to_string(EditList::path_for(&rig.clip)).unwrap(), "{ half");
}
