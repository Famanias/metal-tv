use chrono::{DateTime, Duration, Utc};
use metal_core::changes::{DeleteFrom, PhoneBookmark, PhoneChange};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, SessionEvent};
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
