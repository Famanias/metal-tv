use crate::changes::{note_changes, PhoneChange};
use crate::edit::{original_is_shareable, write_whole, EditList, MadeFrom, Private};
use crate::models::{AudioTrack, ClipKind, ClipMetadata, TrackKind};
use crate::sanitize::{resolve_unique_path, sanitize_filename_segment};
use crate::traits::{LibraryStore, StoreError};
use chrono::{DateTime, Utc};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

#[derive(Debug, Clone)]
pub struct FsLibraryStore {
    root: PathBuf,
}

const SIDECAR_SUFFIX: &str = ".meta.json";
const THUMBNAIL_SUFFIX: &str = ".thumb.jpg";
const WAVEFORM_SUFFIX: &str = ".peaks";
const EDIT_SUFFIX: &str = ".edit.json";
/// Where a sidecar goes that can't be read, before a new one takes its place.
const DAMAGED_SUFFIX: &str = ".meta.json.unreadable";

/// Folder for screenshots inside the clips folder. The library only looks at videos.
pub const SCREENSHOTS_DIR: &str = "Screenshots";

/// Files kept beside a clip, named `<clip>.mp4<suffix>`. Delete and rename both work from this
/// list, so a new kind of file only has to be added here.
pub const COMPANION_SUFFIXES: [&str; 6] =
    [SIDECAR_SUFFIX, THUMBNAIL_SUFFIX, ".events.jsonl", EDIT_SUFFIX, WAVEFORM_SUFFIX, DAMAGED_SUFFIX];

/// What enforcing the storage limit came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapOutcome {
    /// The library is within the limit after deleting this many clips, or as close as it gets.
    Deleted(usize),
    /// The clips that may not be deleted are over the limit by themselves, so nothing was.
    ProtectedOverLimit,
}

/// One change to a clip at a time: each reads the sidecar, edits it and writes it back.
fn lock_clips() -> ClipsLock {
    static CLIPS: Mutex<()> = Mutex::new(());
    let here = CLIPS.lock().unwrap_or_else(PoisonError::into_inner);
    ClipsLock { _between: BetweenPrograms::lock(), _here: here }
}

struct ClipsLock {
    // Let go of first.
    _between: Option<BetweenPrograms>,
    _here: MutexGuard<'static, ()>,
}

/// The app and the recorder both change clips. If Windows won't share the lock, as between a
/// recorder that runs as Administrator and an app that doesn't, it goes on without.
struct BetweenPrograms(HANDLE);

impl BetweenPrograms {
    fn lock() -> Option<Self> {
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\MetalTvClips")).ok()?;
            // A program that ended while it had the lock has let go of it.
            let ours = [WAIT_OBJECT_0, WAIT_ABANDONED].contains(&WaitForSingleObject(mutex, 5000));
            if !ours {
                let _ = CloseHandle(mutex);
            }
            ours.then_some(Self(mutex))
        }
    }
}

impl Drop for BetweenPrograms {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Repeats `op` for up to three seconds while another process has the file open. The preview's
/// FFmpeg needs a moment to let go after it's stopped, and a thumbnail may be being made.
fn wait_until_released(op: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    for _ in 0..60 {
        match op() {
            Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
    op()
}

/// Bytes of Metal TV's own clips that the storage limit may not delete: favorites, and the
/// newest clip.
pub fn protected_bytes(clips: &[ClipMetadata]) -> u64 {
    let ours = || clips.iter().filter(|c| c.made_by_us);
    let newest = ours().max_by_key(|c| c.created_at).map(|c| &c.file_path);
    ours()
        .filter(|c| c.favorite || Some(&c.file_path) == newest)
        .map(|c| c.size_bytes)
        .sum()
}

/// Reads a sidecar, including v1's, which only said whether there was a mic track.
fn parse_sidecar(json: &str) -> Option<ClipMetadata> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let v1_mic = value.get("has_mic_track").and_then(|v| v.as_bool());
    let mut clip: ClipMetadata = serde_json::from_value(value).ok()?;
    if let (true, Some(mic)) = (clip.tracks.is_empty(), v1_mic) {
        clip.tracks.push(AudioTrack::new(TrackKind::Game, 0));
        if mic {
            clip.tracks.push(AudioTrack::new(TrackKind::Mic, 1));
        }
    }
    Some(clip)
}

/// Finds the clips in an export again after the whole library was moved to another folder. How
/// the export's own place changed, from `clip.file_path` to `video_path`, tells where they went.
fn follow_moved_library(clip: &mut ClipMetadata, video_path: &Path) {
    let (mut was, mut is) = (clip.file_path.as_path(), video_path);
    while let (Some(a), Some(b)) = (was.file_name(), is.file_name()) {
        if a != b {
            break;
        }
        (was, is) = (was.parent().unwrap_or(was), is.parent().unwrap_or(is));
    }
    if was == is || was.as_os_str().is_empty() {
        return;
    }
    for made in &mut clip.made_from {
        let Ok(inside) = made.video.strip_prefix(was) else { continue };
        let moved = is.join(inside);
        if moved.exists() || EditList::path_for(&moved).exists() {
            made.video = moved;
        }
    }
}

impl FsLibraryStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Points edits that join parts of a renamed clip, and exports made from it, at its new name.
    fn relink(&self, old: &Path, new: &Path) {
        for mut clip in self.list_clips().unwrap_or_default() {
            if let Ok(mut edit) = EditList::load(&clip.file_path) {
                if edit.replace_source(old, new) {
                    let _ = edit.save(&clip.file_path);
                }
            }
            let mut found = false;
            for made in clip.made_from.iter_mut().filter(|m| m.video == old) {
                made.video = new.to_path_buf();
                found = true;
            }
            if found {
                let _ = self.save_sidecar(&clip);
            }
        }
    }

    /// Notes what older exports were made from, which versions before this didn't. Only the title
    /// tells: "<clip> (export)". What the clip hid or muted after that is taken to be in it.
    pub fn link_old_exports(&self, clips: &[ClipMetadata]) {
        for export in clips.iter().filter(|c| c.made_from.is_empty() && Self::is_export(&c.file_path)) {
            let Some(title) = export.title.strip_suffix(" (export)") else { continue };
            let from = |c: &&ClipMetadata| c.title == title && c.game == export.game && c.id != export.id;
            let made_from: Vec<MadeFrom> = clips
                .iter()
                .filter(from)
                .map(|clip| {
                    let edited = std::fs::metadata(EditList::path_for(&clip.file_path)).and_then(|m| m.modified());
                    let before = edited.is_ok_and(|at| DateTime::<Utc>::from(at) <= export.created_at);
                    let edit = EditList::load(&clip.file_path).ok().filter(|_| before).unwrap_or_default();
                    let silent = edit.silent();
                    let heard = TrackKind::ALL.into_iter().filter(|k| !silent.contains(k)).collect();
                    MadeFrom { video: clip.file_path.clone(), hidden: edit.blur, heard }
                })
                .collect();
            if !made_from.is_empty() {
                let _ = self.update_clip(&export.file_path, |c| c.made_from = made_from);
            }
        }
    }

    pub fn companion_path(video_path: &Path, suffix: &str) -> PathBuf {
        let mut s = video_path.as_os_str().to_os_string();
        s.push(suffix);
        PathBuf::from(s)
    }

    /// The tracks a clip is listed with. Empty when it has no saved details.
    pub fn listed_tracks(video_path: &Path) -> Vec<AudioTrack> {
        Self::saved_details(video_path).map(|clip| clip.tracks).unwrap_or_default()
    }

    /// The clips in an export. Empty for any other video.
    pub fn made_from(video_path: &Path) -> Vec<MadeFrom> {
        let Some(mut clip) = Self::saved_details(video_path) else { return Vec::new() };
        follow_moved_library(&mut clip, video_path);
        clip.made_from
    }

    /// Why an export may not leave this PC any more: a clip in it hides or mutes more than when it
    /// was made. `None` if it still may, and for any other video.
    pub fn private_since(video_path: &Path) -> Option<Private> {
        let damaged = Self::companion_path(video_path, DAMAGED_SUFFIX).exists()
            || match std::fs::read_to_string(Self::sidecar_path_for(video_path)) {
                Ok(json) => parse_sidecar(&json).is_none(),
                Err(e) => e.kind() != std::io::ErrorKind::NotFound,
            };
        if damaged && Self::is_export(video_path) {
            // What it was made from is lost, so there's no telling.
            return Some(Private::Unreadable);
        }
        Self::made_from(video_path).iter().find_map(MadeFrom::private_now)
    }

    /// A clip's saved details as they are, also with an old path in them. `None` without any.
    pub fn saved_details(video_path: &Path) -> Option<ClipMetadata> {
        let saved = std::fs::read_to_string(Self::sidecar_path_for(video_path)).ok()?;
        parse_sidecar(&saved)
    }

    pub fn sidecar_path_for(video_path: &Path) -> PathBuf {
        Self::companion_path(video_path, SIDECAR_SUFFIX)
    }

    pub fn thumbnail_path_for(video_path: &Path) -> PathBuf {
        Self::companion_path(video_path, THUMBNAIL_SUFFIX)
    }

    /// Loudness of each track over time, drawn on the timeline. Only a cache.
    pub fn waveform_path_for(video_path: &Path) -> PathBuf {
        Self::companion_path(video_path, WAVEFORM_SUFFIX)
    }

    /// Exported copies live in this folder inside the library.
    pub const EXPORTS_DIR: &'static str = "exports";

    /// Videos brought in from elsewhere. The library shows it like a game's folder.
    pub const IMPORTS_DIR: &'static str = "Imported";

    pub fn is_export(video_path: &Path) -> bool {
        video_path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|dir| dir.eq_ignore_ascii_case(Self::EXPORTS_DIR))
    }

    pub fn kind_of(clip: &ClipMetadata) -> ClipKind {
        if Self::is_export(&clip.file_path) {
            ClipKind::Export
        } else if clip.is_full_recording {
            ClipKind::Session
        } else {
            ClipKind::Clip
        }
    }

    /// Game an export came from, read from its `<Game>_YYYY-MM-DD_HH-MM-SS_export` file name.
    fn game_from_export_name(stem: &str) -> Option<&str> {
        let is_date = |s: &str| {
            s.len() == 10
                && s.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => b == b'-',
                    _ => b.is_ascii_digit(),
                })
        };
        stem.match_indices('_')
            .find(|(i, _)| stem.get(i + 1..i + 11).is_some_and(is_date))
            .map(|(i, _)| &stem[..i])
            .filter(|game| !game.is_empty())
    }

    /// Whether a title is the one a clip was saved with (`<Game>_YYYY-MM-DD…`), not the user's.
    pub fn is_auto_title(title: &str) -> bool {
        Self::game_from_export_name(title).is_some()
    }

    /// What a clip goes by: the user's title, or else the game with what happened in an automatic
    /// clip, such as `VALORANT Triple Kill`. The date in a file name is shown elsewhere.
    pub fn heading(clip: &ClipMetadata) -> &str {
        let Some(name) = Self::game_from_export_name(&clip.title) else { return &clip.title };
        let happened = name.strip_prefix(&*sanitize_filename_segment(&clip.game));
        if happened.is_some_and(|rest| rest.starts_with(' ')) { name } else { &clip.game }
    }

    fn collect_mp4s(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), StoreError> {
        if !dir.exists() {
            return Ok(());
        }
        for entry in std::fs::read_dir(dir)?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                // The library can be a whole drive, with Windows' own folders in it. One that may
                // not be read is left out, and deleted clips stay out of sight.
                if !entry.file_name().eq_ignore_ascii_case("$RECYCLE.BIN") {
                    let _ = Self::collect_mp4s(&path, out);
                }
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
            {
                out.push(path);
            }
        }
        Ok(())
    }

    fn infer_metadata(&self, video_path: &Path) -> Result<ClipMetadata, StoreError> {
        let fs_meta = std::fs::metadata(video_path)?;
        let modified: DateTime<Utc> = fs_meta
            .modified()
            .map(DateTime::<Utc>::from)
            .unwrap_or_else(|_| Utc::now());
        let stem = video_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Clip")
            .to_string();
        let game = video_path
            .parent()
            .and_then(|p| {
                if p == self.root {
                    None
                } else {
                    p.file_name().and_then(|n| n.to_str())
                }
            })
            .unwrap_or("Desktop")
            .to_string();
        let game = if Self::is_export(video_path) {
            Self::game_from_export_name(&stem).map_or(game, str::to_string)
        } else {
            game
        };
        let thumb = Self::thumbnail_path_for(video_path);
        Ok(ClipMetadata {
            id: uuid::Uuid::new_v4().to_string(),
            title: stem,
            game,
            created_at: modified,
            duration_secs: 0.0,
            width: 1920,
            height: 1080,
            fps: 60,
            size_bytes: fs_meta.len(),
            file_path: video_path.to_path_buf(),
            thumbnail_path: thumb.exists().then_some(thumb),
            is_full_recording: false,
            ..ClipMetadata::default()
        })
    }

    /// Reads one clip's details from its sidecar, or works them out from the file.
    fn load_clip(&self, video_path: &Path) -> Result<ClipMetadata, StoreError> {
        let saved = std::fs::read_to_string(Self::sidecar_path_for(video_path))
            .ok()
            .and_then(|s| parse_sidecar(&s));
        let Some(mut clip) = saved else {
            return self.infer_metadata(video_path);
        };
        follow_moved_library(&mut clip, video_path);
        clip.file_path = video_path.to_path_buf();
        clip.size_bytes = std::fs::metadata(video_path)?.len();
        // Not the saved path: that's out of date once the library was moved.
        let thumb = Self::thumbnail_path_for(video_path);
        clip.thumbnail_path = thumb.exists().then_some(thumb);
        if clip.title.trim().is_empty() {
            clip.title = video_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Clip")
                .to_string();
        }
        Ok(clip)
    }

    /// Reads a clip that's about to be saved again. Unlike `load_clip`, a sidecar that's there but
    /// can't be read is an error: carrying on would replace the user's tags with nothing. One with
    /// damaged contents is kept under another name first.
    fn load_for_change(&self, video_path: &Path) -> Result<ClipMetadata, StoreError> {
        let sidecar = Self::sidecar_path_for(video_path);
        match std::fs::read(&sidecar) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            Ok(raw) if std::str::from_utf8(&raw).ok().and_then(parse_sidecar).is_none() => {
                std::fs::rename(&sidecar, Self::companion_path(video_path, DAMAGED_SUFFIX))?;
            }
            _ => {}
        }
        self.load_clip(video_path)
    }

    /// Changes a clip's saved details. `change` is given what's on disk now, never an older copy
    /// from memory, so two changes at once can't undo each other.
    pub fn update_clip(
        &self,
        video_path: &Path,
        change: impl FnOnce(&mut ClipMetadata),
    ) -> Result<ClipMetadata, StoreError> {
        let _one_at_a_time = lock_clips();
        let mut clip = self.load_for_change(video_path)?;
        let before = clip.clone();
        change(&mut clip);
        note_changes(&before, &mut clip, Utc::now());
        self.save_sidecar(&clip)?;
        Ok(clip)
    }

    /// Saves an edit that was made on this PC, and notes when: one from the phone that's older
    /// doesn't replace it then.
    pub fn save_edit(&self, video_path: &Path, id: &str, edit: &EditList) -> std::io::Result<()> {
        let _one_at_a_time = lock_clips();
        let before = EditList::load(video_path).ok();
        edit.save(video_path)?;
        // The phone doesn't change the moment for the thumbnail.
        let same = before.is_some_and(|b| EditList { thumbnail_at: edit.thumbnail_at, ..b } == *edit);
        if !same {
            // What's hidden is saved by now. Without the note, the worst is that an older edit wins.
            let _ = self.load_for_change(video_path).and_then(|mut clip| {
                clip.id = id.to_string();
                clip.changed.insert("edit".into(), Utc::now());
                self.save_sidecar(&clip)
            });
        }
        Ok(())
    }

    /// Makes a change from the phone, except for what was changed here later. Returns whether
    /// anything was. The file keeps its name for now: see `ClipMetadata::rename_file`.
    pub fn apply_phone_change(&self, video_path: &Path, change: &PhoneChange) -> Result<bool, StoreError> {
        let _one_at_a_time = lock_clips();
        let mut clip = self.load_for_change(video_path)?;
        let title = clip.title.clone();
        let mut done = change.apply(&mut clip.details_mut());
        // An edit that can't be read may say what has to stay hidden, so it isn't replaced.
        if let Ok(old) = EditList::load(video_path) {
            if let Some(new) = change.newer_edit(&mut clip.changed) {
                let joined = new.parts.iter().any(|part| part.clip.as_ref() != Some(&clip.id));
                let others = if joined { self.list_clips()? } else { Vec::new() };
                let edit = new.onto(&old, |id| match id == clip.id {
                    true => Some(video_path.to_path_buf()),
                    false => others.iter().find(|c| c.id == id).map(|c| c.file_path.clone()),
                });
                if edit != old {
                    edit.save(video_path)?;
                }
                done = true;
            }
        }
        if !done {
            return Ok(false);
        }
        clip.rename_file |= clip.title != title;
        self.save_sidecar(&clip)?;
        Ok(true)
    }

    /// Removes the clip and the files beside it. The note of what has to stay hidden or silent is
    /// left behind: exports of the clip still follow it, and someone may restore only the video.
    fn delete_files(
        video_path: &Path,
        remove: impl Fn(&Path) -> std::io::Result<()>,
    ) -> Result<(), StoreError> {
        let keep = (!original_is_shareable(video_path)).then_some(EDIT_SUFFIX);
        if video_path.exists() {
            wait_until_released(|| remove(video_path))?;
        }
        for suffix in COMPANION_SUFFIXES.into_iter().filter(|s| Some(*s) != keep) {
            let companion = Self::companion_path(video_path, suffix);
            if companion.exists() {
                let _ = remove(&companion);
            }
        }
        Ok(())
    }

    /// Deletes the oldest clips Metal TV made until they total at most `cap_bytes`. Other videos
    /// in the folder are neither counted nor touched. Favorites and the newest clip count but are
    /// always kept; if they're over the limit by themselves, nothing is deleted at all.
    pub fn enforce_storage_cap(&self, cap_bytes: u64) -> Result<CapOutcome, StoreError> {
        self.enforce_storage_cap_except(cap_bytes, &|_| false)
    }

    /// The same, but skips clips that `keep` picks. They still count.
    pub fn enforce_storage_cap_except(
        &self,
        cap_bytes: u64,
        keep: &dyn Fn(&ClipMetadata) -> bool,
    ) -> Result<CapOutcome, StoreError> {
        let mut clips = self.list_clips()?;
        clips.retain(|c| c.made_by_us);
        if protected_bytes(&clips) > cap_bytes {
            return Ok(CapOutcome::ProtectedOverLimit);
        }
        let mut total: u64 = clips.iter().map(|c| c.size_bytes).sum();
        // Oldest first
        clips.sort_by_key(|c| c.created_at);
        clips.pop();
        let mut removed = 0usize;
        for clip in clips {
            if total <= cap_bytes {
                break;
            }
            if keep(&clip) {
                continue;
            }
            let _one_at_a_time = lock_clips();
            // It may have been made a favorite since it was listed.
            let deletable = self
                .load_for_change(&clip.file_path)
                .is_ok_and(|now| now.made_by_us && !now.favorite);
            // A clip that's open somewhere can't be deleted; carry on with the next one.
            if deletable && Self::delete_files(&clip.file_path, |f| std::fs::remove_file(f)).is_ok() {
                total = total.saturating_sub(clip.size_bytes);
                removed += 1;
            }
        }
        Ok(CapOutcome::Deleted(removed))
    }
}

impl LibraryStore for FsLibraryStore {
    fn list_clips(&self) -> Result<Vec<ClipMetadata>, StoreError> {
        let mut mp4s = Vec::new();
        Self::collect_mp4s(&self.root, &mut mp4s)?;
        // Thousands of small reads: sharing them out keeps a big library quick to open. A file
        // that disappears meanwhile is left out rather than failing the whole list.
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
        let mut clips: Vec<ClipMetadata> = std::thread::scope(|scope| {
            let handles: Vec<_> = mp4s
                .chunks(mp4s.len().div_ceil(workers).max(1))
                .map(|paths| {
                    scope.spawn(|| {
                        paths
                            .iter()
                            .filter_map(|p| self.load_clip(p).ok())
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap_or_default())
                .collect()
        });
        clips.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        Ok(clips)
    }

    fn save_sidecar(&self, clip: &ClipMetadata) -> Result<(), StoreError> {
        let sidecar = Self::sidecar_path_for(&clip.file_path);
        if let Some(parent) = sidecar.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(clip)?;
        write_whole(&sidecar, &json)?;
        Ok(())
    }

    /// Renames the clip and its files. If another clip already has that file name, this one gets a
    /// number after it.
    fn rename_clip(&self, clip: &ClipMetadata, new_title: &str) -> Result<ClipMetadata, StoreError> {
        let old = &clip.file_path;
        if !old.exists() {
            return Err(StoreError::NotFound(old.display().to_string()));
        }
        let _one_at_a_time = lock_clips();
        let mut updated = self.load_for_change(old)?;
        let before = updated.clone();
        updated.id.clone_from(&clip.id);
        let stem = sanitize_filename_segment(new_title);
        updated.title = match new_title.trim() {
            "" => stem.clone(),
            title => title.to_string(),
        };
        updated.rename_file = false;
        note_changes(&before, &mut updated, Utc::now());

        let parent = old.parent().unwrap_or(&self.root);
        let same_name = old
            .file_stem()
            .is_some_and(|name| name.to_string_lossy().to_lowercase() == stem.to_lowercase());
        let new = if same_name {
            parent.join(format!("{stem}.mp4"))
        } else {
            resolve_unique_path(parent, &stem, "mp4")
        };
        if new != *old {
            // The saved edit goes first: a clip that lost it would forget what has to stay hidden.
            let (old_edit, new_edit) = (EditList::path_for(old), EditList::path_for(&new));
            let has_edit = old_edit.exists();
            if has_edit {
                std::fs::rename(&old_edit, &new_edit)?;
            }
            if let Err(e) = wait_until_released(|| std::fs::rename(old, &new)) {
                if has_edit {
                    let _ = std::fs::rename(&new_edit, &old_edit);
                }
                return Err(e.into());
            }
            for suffix in COMPANION_SUFFIXES {
                let _ = std::fs::rename(
                    Self::companion_path(old, suffix),
                    Self::companion_path(&new, suffix),
                );
            }
            let thumb = Self::thumbnail_path_for(&new);
            updated.thumbnail_path = thumb.exists().then_some(thumb);
            self.relink(old, &new);
            updated.file_path = new;
        }
        self.save_sidecar(&updated)?;
        Ok(updated)
    }

    fn delete_clip(
        &self,
        clip: &ClipMetadata,
        remove: &dyn Fn(&Path) -> std::io::Result<()>,
    ) -> Result<(), StoreError> {
        let _one_at_a_time = lock_clips();
        Self::delete_files(&clip.file_path, remove)
    }

    fn storage_usage_bytes(&self) -> Result<u64, StoreError> {
        let clips = self.list_clips()?;
        Ok(clips.iter().map(|c| c.size_bytes).sum())
    }

    fn root_dir(&self) -> &Path {
        &self.root
    }
}
