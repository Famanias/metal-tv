use chrono::{Duration, Utc};
use metal_core::edit::{BlurBox, BlurStyle, EditList, MadeFrom, Private, TrackVolume};
use metal_core::library::{protected_bytes, CapOutcome, FsLibraryStore, COMPANION_SUFFIXES};
use metal_core::models::{ClipMetadata, TrackKind};
use metal_core::traits::LibraryStore;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

/// A 1000-byte clip of ours, `age` hours old.
fn add(dir: &Path, name: &str, age: i64, change: impl FnOnce(&mut ClipMetadata)) -> PathBuf {
    let path = dir.join(format!("{name}.mp4"));
    std::fs::write(&path, vec![0u8; 1000]).unwrap();
    let mut clip = ClipMetadata {
        id: name.into(),
        title: name.into(),
        created_at: Utc::now() - Duration::hours(age),
        file_path: path.clone(),
        made_by_us: true,
        ..ClipMetadata::default()
    };
    change(&mut clip);
    FsLibraryStore::new(dir.into()).save_sidecar(&clip).unwrap();
    path
}

#[test]
fn storage_limit_never_deletes_favorites_the_newest_or_other_peoples_videos() {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    let favorite = add(dir.path(), "favorite", 9, |c| c.favorite = true);
    let others = add(dir.path(), "others", 8, |c| c.made_by_us = false);
    let old = add(dir.path(), "old", 7, |_| {});
    let mid = add(dir.path(), "mid", 6, |_| {});
    let new = add(dir.path(), "new", 1, |_| {});
    let left = || [&favorite, &others, &old, &mid, &new].map(|p| p.exists());

    assert_eq!(store.enforce_storage_cap(4000).unwrap(), CapOutcome::Deleted(0));
    assert_eq!(left(), [true; 5], "within the limit");
    // The favorite is the oldest and counts towards the limit, but the next oldest goes instead.
    assert_eq!(store.enforce_storage_cap(3000).unwrap(), CapOutcome::Deleted(1));
    assert_eq!(left(), [true, true, false, true, true]);

    // Favorite and newest need 2000 bytes: deleting the rest couldn't reach the limit.
    assert_eq!(protected_bytes(&store.list_clips().unwrap()), 2000);
    assert_eq!(store.enforce_storage_cap(1999).unwrap(), CapOutcome::ProtectedOverLimit);
    assert_eq!(left(), [true, true, false, true, true]);
    assert_eq!(store.enforce_storage_cap(2000).unwrap(), CapOutcome::Deleted(1));
    assert_eq!(left(), [true, true, false, false, true]);
}

#[test]
fn storage_limit_skips_a_clip_it_cannot_delete() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempdir().unwrap();
    let old = add(dir.path(), "old", 3, |_| {});
    let mid = add(dir.path(), "mid", 2, |_| {});
    add(dir.path(), "new", 1, |_| {});
    // Open without sharing, as a video player might have it.
    let open = std::fs::File::options().read(true).share_mode(0).open(&old).unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    assert_eq!(store.enforce_storage_cap(2000).unwrap(), CapOutcome::Deleted(1));
    assert!(old.exists() && !mid.exists());
    assert!(FsLibraryStore::sidecar_path_for(&old).exists(), "a kept clip keeps its details");
    drop(open);
}

#[test]
fn changes_from_several_threads_all_survive() {
    let dir = tempdir().unwrap();
    let path = add(dir.path(), "clip", 1, |_| {});
    std::thread::scope(|s| {
        for t in 0..4 {
            let (dir, path) = (dir.path(), &path);
            s.spawn(move || {
                let store = FsLibraryStore::new(dir.into());
                for i in 0..10 {
                    store.update_clip(path, |c| c.tags.push(format!("{t}-{i}"))).unwrap();
                }
            });
        }
    });
    let clip = &FsLibraryStore::new(dir.path().into()).list_clips().unwrap()[0];
    assert_eq!(clip.tags.len(), 40);
}

#[test]
fn an_unreadable_sidecar_is_never_overwritten() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempdir().unwrap();
    let path = add(dir.path(), "clip", 1, |c| c.tags.push("ace".into()));
    let sidecar = FsLibraryStore::sidecar_path_for(&path);
    let store = FsLibraryStore::new(dir.path().into());
    let busy = std::fs::File::options().read(true).share_mode(0).open(&sidecar).unwrap();
    assert!(store.update_clip(&path, |c| c.favorite = true).is_err());
    drop(busy);
    assert_eq!(store.list_clips().unwrap()[0].tags, ["ace"]);
}

#[test]
fn rename_and_delete_take_every_file_of_the_clip() {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    let path = add(dir.path(), "clip", 1, |_| {});
    for suffix in COMPANION_SUFFIXES.iter().filter(|s| **s != ".meta.json") {
        std::fs::write(FsLibraryStore::companion_path(&path, suffix), suffix).unwrap();
    }
    // An edit that hides nothing. One that can't be read would be kept, in case it does.
    std::fs::write(FsLibraryStore::companion_path(&path, ".edit.json"), r#"{"segments":[],"blur":[]}"#).unwrap();
    let listed = store.list_clips().unwrap()[0].clone();
    // Tagged after it was listed: renaming with the older copy must keep the tag.
    store.update_clip(&path, |c| c.tags.push("ace".into())).unwrap();

    let renamed = store.rename_clip(&listed, "1v5: Ace?").unwrap();
    assert_eq!((renamed.title.as_str(), renamed.id.as_str()), ("1v5: Ace?", "clip"));
    assert_eq!(renamed.tags, ["ace"]);
    assert!(renamed.file_path.ends_with("1v5_ Ace_.mp4"));
    let files = || std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(files(), 1 + COMPANION_SUFFIXES.len(), "nothing left under the old name");
    for suffix in COMPANION_SUFFIXES {
        assert!(FsLibraryStore::companion_path(&renamed.file_path, suffix).exists());
    }

    store.delete_clip(&renamed, &|f| std::fs::remove_file(f)).unwrap();
    assert_eq!(files(), 0);
}

#[test]
fn renaming_never_replaces_another_clip() {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    let ace = add(dir.path(), "Ace", 2, |c| c.favorite = true);
    add(dir.path(), "clip", 1, |_| {});
    let clip = store.list_clips().unwrap()[0].clone();
    let renamed = store.rename_clip(&clip, "Ace").unwrap();
    assert!(renamed.file_path.ends_with("Ace (2).mp4"));
    assert_eq!(renamed.title, "Ace");
    assert!(ace.exists());
    assert!(store.list_clips().unwrap().iter().any(|c| c.favorite));

    let recased = store.rename_clip(&renamed, "ace (2)").unwrap();
    assert!(recased.file_path.ends_with("ace (2).mp4"), "only the case changed");
}

#[test]
fn share_settings_survive_the_config_file() {
    use metal_core::config::AppConfig;
    use metal_core::share::{S3Config, ShareConfig, ShareService};
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    assert_eq!(AppConfig::default().share.service, ShareService::Off);
    let config = AppConfig {
        share: ShareConfig {
            service: ShareService::S3,
            http_url: "https://clips.example/upload".into(),
            discord_new_clips: true,
            s3: S3Config { bucket: "clips".into(), ..S3Config::default() },
        },
        ..AppConfig::default()
    };
    config.save_atomic(&path).unwrap();
    assert_eq!(AppConfig::load_or_default(&path).unwrap(), config);
}

#[test]
fn renaming_a_clip_keeps_it_in_the_edits_that_join_it() {
    use metal_core::edit::{EditList, Segment};
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    let (main, joined) = (dir.path().join("main.mp4"), dir.path().join("joined.mp4"));
    for video in [&main, &joined] {
        std::fs::write(video, b"video").unwrap();
    }
    let segments = vec![Segment::new(&main, 0.0, 2.0), Segment::new(&joined, 1.0, 3.0)];
    EditList { segments, ..EditList::default() }.save(&main).unwrap();

    let clip = store.list_clips().unwrap().into_iter().find(|c| c.file_path == joined).unwrap();
    let renamed = store.rename_clip(&clip, "ace").unwrap();
    let edit = EditList::load(&main).unwrap();
    assert_eq!(edit.segments[0].source, main);
    assert_eq!(edit.segments[1].source, renamed.file_path);
}

const BOX: BlurBox = BlurBox { x: 0.1, y: 0.1, w: 0.2, h: 0.2, style: BlurStyle::Solid };

fn muting(kind: TrackKind) -> EditList {
    let volumes = vec![TrackVolume { kind, gain: 1.0, muted: true }];
    EditList { volumes, ..EditList::default() }
}

#[test]
fn an_export_follows_what_its_clip_hides_or_mutes_later() {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    let clip = add(dir.path(), "clip", 2, |_| {});
    std::fs::create_dir(dir.path().join("exports")).unwrap();
    let heard = vec![TrackKind::Game, TrackKind::Mic];
    let export = add(&dir.path().join("exports"), "clip_export", 1, |c| {
        c.made_from = vec![MadeFrom { video: clip.clone(), hidden: vec![BOX], heard }];
    });
    let since = || FsLibraryStore::private_since(&export);
    assert_eq!(since(), None);
    EditList { blur: vec![BOX], ..muting(TrackKind::Voice) }.save(&clip).unwrap();
    assert_eq!(since(), None, "none of that is in the export");
    EditList { blur: vec![BlurBox { x: 0.5, ..BOX }], ..EditList::default() }.save(&clip).unwrap();
    assert_eq!(since(), Some(Private::Hidden));
    muting(TrackKind::Mic).save(&clip).unwrap();
    assert_eq!(since(), Some(Private::Muted));

    let listed = store.list_clips().unwrap().into_iter().find(|c| c.id == "clip").unwrap();
    let renamed = store.rename_clip(&listed, "ace").unwrap();
    assert_eq!(FsLibraryStore::made_from(&export)[0].video, renamed.file_path);
    assert_eq!(since(), Some(Private::Muted), "it lost its clip in the rename");

    // Nor when the storage limit takes the clip away. The export is newer, so it stays.
    store.enforce_storage_cap(1000).unwrap();
    assert!(!renamed.file_path.exists() && export.exists());
    assert_eq!(since(), Some(Private::Muted), "it forgot what was muted");
}

#[test]
fn exports_from_older_versions_are_linked_by_their_title() {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    let clip = add(dir.path(), "clip", 9, |_| {});
    let exports = dir.path().join("exports");
    std::fs::create_dir(&exports).unwrap();
    let export = |name: &str, age, title: &str| add(&exports, name, age, |c| c.title = title.into());
    let before = export("a", 5, "clip (export)");
    let after = export("b", 1, "clip (export)");
    let other = export("c", 5, "Something else");
    // Hidden three hours ago: the export from before that shows it, the one after doesn't.
    EditList { blur: vec![BOX], ..EditList::default() }.save(&clip).unwrap();
    let at = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 3600);
    let edit = std::fs::File::options().write(true).open(EditList::path_for(&clip)).unwrap();
    edit.set_modified(at).unwrap();

    store.link_old_exports(&store.list_clips().unwrap());
    assert_eq!(FsLibraryStore::private_since(&before), Some(Private::Hidden));
    assert_eq!(FsLibraryStore::private_since(&after), None);
    muting(TrackKind::Mic).save(&clip).unwrap();
    assert_eq!(FsLibraryStore::private_since(&after), Some(Private::Muted));
    assert_eq!(FsLibraryStore::made_from(&other), []);
    assert_eq!(FsLibraryStore::made_from(&clip), []);
}

#[test]
fn storage_limit_skips_clips_that_still_have_to_upload() {
    let dir = tempdir().unwrap();
    let old = add(dir.path(), "old", 3, |_| {});
    let mid = add(dir.path(), "mid", 2, |_| {});
    let new = add(dir.path(), "new", 1, |_| {});
    let store = FsLibraryStore::new(dir.path().into());
    let kept = store.enforce_storage_cap_except(2000, &|clip| clip.id == "old").unwrap();
    assert_eq!(kept, CapOutcome::Deleted(1));
    assert!(old.exists() && !mid.exists() && new.exists());
}

#[test]
fn a_damaged_sidecar_is_kept_and_its_export_stays_here() {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().into());
    let exports = dir.path().join(FsLibraryStore::EXPORTS_DIR);
    std::fs::create_dir(&exports).unwrap();
    let clip = add(dir.path(), "clip", 1, |_| {});
    let export = add(&exports, "export", 1, |_| {});
    assert_eq!(FsLibraryStore::private_since(&export), None);
    for video in [&clip, &export] {
        std::fs::write(FsLibraryStore::sidecar_path_for(video), "\0\0{\"tags\":[\"ace\"]").unwrap();
    }
    assert_eq!(FsLibraryStore::private_since(&export), Some(Private::Unreadable));
    assert_eq!(FsLibraryStore::private_since(&clip), None, "only an export depends on other clips");

    for video in [&clip, &export] {
        store.update_clip(video, |c| c.favorite = true).unwrap();
        let kept = FsLibraryStore::companion_path(video, ".meta.json.unreadable");
        assert!(std::fs::read_to_string(kept).unwrap().contains("ace"));
    }
    assert!(store.list_clips().unwrap().iter().all(|c| c.favorite), "and it works again");
    assert_eq!(FsLibraryStore::private_since(&export), Some(Private::Unreadable));
}

#[test]
fn exports_and_thumbnails_follow_a_library_that_was_moved() {
    let dir = tempdir().unwrap();
    let (old, new) = (dir.path().join("Videos").join("Metal"), dir.path().join("Clips"));
    let (game, exports) = (old.join("Game"), old.join(FsLibraryStore::EXPORTS_DIR));
    std::fs::create_dir_all(&game).unwrap();
    std::fs::create_dir_all(&exports).unwrap();
    let clip = add(&game, "clip", 2, |c| c.thumbnail_path = Some(game.join("clip.mp4.thumb.jpg")));
    std::fs::write(FsLibraryStore::thumbnail_path_for(&clip), "jpg").unwrap();
    add(&exports, "export", 1, |c| {
        c.made_from = vec![MadeFrom { video: clip.clone(), hidden: vec![], heard: vec![] }];
    });
    std::fs::rename(&old, &new).unwrap();

    let (clip, export) = (new.join("Game").join("clip.mp4"), new.join("exports").join("export.mp4"));
    let store = FsLibraryStore::new(new.clone());
    let listed = store.list_clips().unwrap();
    let thumb = listed.iter().find(|c| c.id == "clip").unwrap().thumbnail_path.clone();
    assert_eq!(thumb, Some(FsLibraryStore::thumbnail_path_for(&clip)));
    assert_eq!(FsLibraryStore::private_since(&export), None);

    let hidden = BlurBox { x: 0.1, y: 0.1, w: 0.2, h: 0.2, style: BlurStyle::Solid };
    EditList { blur: vec![hidden], ..EditList::default() }.save(&clip).unwrap();
    assert_eq!(FsLibraryStore::private_since(&export), Some(Private::Hidden));
    // Saving the export's details notes its new place, and mustn't lose the clip's.
    store.update_clip(&export, |c| c.favorite = true).unwrap();
    assert_eq!(FsLibraryStore::private_since(&export), Some(Private::Hidden));
}

#[test]
fn one_folder_that_cant_be_read_doesnt_empty_the_library() {
    let dir = tempdir().unwrap();
    add(dir.path(), "clip", 1, |_| {});
    let (locked, bin) = (dir.path().join("locked"), dir.path().join("$RECYCLE.BIN"));
    for folder in [&locked, &bin] {
        std::fs::create_dir(folder).unwrap();
        add(folder, "deleted", 2, |_| {});
    }
    let access = |change: &[&str]| {
        let done = std::process::Command::new("icacls").arg(&locked).args(change).output();
        done.is_ok_and(|o| o.status.success())
    };
    let user = std::env::var("USERNAME").unwrap_or_default();
    let denied = access(&["/deny", &format!("{user}:(RD)")]) && std::fs::read_dir(&locked).is_err();
    let listed = FsLibraryStore::new(dir.path().into()).list_clips();
    access(&["/remove:d", &user]);
    if !denied {
        println!("SKIPPED: this account's access to a folder can't be denied");
        std::fs::remove_dir_all(&locked).unwrap();
        assert_eq!(FsLibraryStore::new(dir.path().into()).list_clips().unwrap().len(), 1);
        return;
    }
    let ids: Vec<_> = listed.unwrap().into_iter().map(|c| c.id).collect();
    assert_eq!(ids, ["clip"]);
}

#[test]
fn an_automatic_clip_goes_by_what_happened_in_it() {
    let heading = |game: &str, title: &str| {
        let clip = ClipMetadata { game: game.into(), title: title.into(), ..ClipMetadata::default() };
        FsLibraryStore::heading(&clip).to_string()
    };
    assert_eq!(heading("VALORANT", "VALORANT Triple Kill_2026-12-29_21-14-05"), "VALORANT Triple Kill");
    assert_eq!(heading("A: B", "A_ B Ace_2026-12-29_21-14-05 (2)"), "A_ B Ace");
    assert_eq!(heading("VALORANT", "VALORANT_2026-12-29_21-14-05"), "VALORANT");
    // Another game whose name starts the same.
    assert_eq!(heading("VAL", "VALORANT_2026-12-29_21-14-05"), "VAL");
    assert_eq!(heading("VALORANT", "My best ace"), "My best ace");
}
