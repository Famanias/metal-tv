use chrono::{Duration, Utc};
use metal_core::library::{protected_bytes, CapOutcome, FsLibraryStore, COMPANION_SUFFIXES};
use metal_core::models::ClipMetadata;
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
