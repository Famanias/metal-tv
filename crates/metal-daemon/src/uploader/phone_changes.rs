//! Changes that the user made to clips on the phone. Each is a small file on Drive, which goes once
//! the change is in the library and the clip's details on Drive say the same.

use super::{at_normal_priority, Outcome, Queue};
use chrono::{DateTime, Duration, Utc};
use metal_cloud::details::{ClipDetails, DETAILS_VERSION};
use metal_cloud::drive::{DriveError, FileKind, PhoneFile};
use metal_core::changes::{DeleteFrom, PhoneChange, CHANGE_VERSION};
use metal_core::library::FsLibraryStore;
use metal_core::models::ClipMetadata;
use metal_core::sanitize::sanitize_filename_segment;
use metal_core::traits::{LibraryStore, StoreError};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::thumbnail::{drop_stale_thumbnail, generate_thumbnail};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Moves a file to the Recycle Bin. Replaced in tests.
pub type Recycle = fn(&Path) -> std::io::Result<PathBuf>;

/// Far more than a change with every clip in it takes, and still small enough to be read.
const LARGEST: u64 = 900 * 1024;
/// How long a change waits for a clip that nobody here knows. It may be on another PC.
const WAITS_FOR_DAYS: i64 = 180;
const ERROR_SHARING_VIOLATION: i32 = 32;

/// What was read from Drive, by file ID. `None` if this version can't use it.
pub(super) type Changes = HashMap<String, Option<PhoneChange>>;

impl Queue {
    /// Makes the changes in `phone_files`. Returns the files that can go once the details on Drive are up
    /// to date. Doing it again after an error is safe.
    pub(super) fn apply_changes(&mut self) -> Outcome<Vec<String>> {
        // Without the library, every clip would seem to be gone.
        if !self.library_there || self.watch.busy().is_some() {
            return Ok(Vec::new());
        }
        let files: Vec<PhoneFile> =
            self.phone_files.iter().filter(|f| f.property("metal") == "change").cloned().collect();
        self.changes.retain(|id, _| files.iter().any(|f| f.id == *id));
        for file in &files {
            if self.changes.contains_key(&file.id) {
                continue;
            }
            let json = if file.size > LARGEST { Vec::new() } else {
                match self.drive()?.read_small(&file.id) {
                    Err(DriveError::Gone) => continue,
                    json => json?,
                }
            };
            let change = PhoneChange::read(&json, created(file)).filter(|c| c.version <= CHANGE_VERSION);
            if change.is_none() {
                let id = &file.id;
                at_normal_priority(|| tracing::warn!("A change from the phone can't be used: {id}"));
            }
            self.changes.insert(file.id.clone(), change);
        }
        let mut changes: Vec<(&PhoneFile, PhoneChange)> =
            files.iter().filter_map(|f| Some((f, self.changes.get(&f.id)?.clone()?))).collect();
        changes.sort_by_key(|(file, change)| (change.at, created(file)));
        if changes.is_empty() {
            return Ok(Vec::new());
        }

        let mut work = Work::default();
        // By clip, for details that only Drive has.
        let mut elsewhere: BTreeMap<String, Vec<PhoneChange>> = BTreeMap::new();
        let mut used = Vec::new();
        for (file, change) in changes {
            // Without the video of a part, the clip would keep its old parts. This one comes right after.
            if self.waits_for_a_part(&change) && created(file) > Utc::now() - Duration::days(WAITS_FOR_DAYS) {
                continue;
            }
            let mut done = true;
            let named: HashSet<&String> = change.clips.iter().collect();
            let here: Vec<ClipMetadata> =
                self.clips.iter().map(|f| &f.clip).filter(|c| change.is_for(&c.id, &c.tags)).cloned().collect();
            for clip in &here {
                done &= match change.delete {
                    // Only clips that were picked, whatever else is in the change.
                    Some(from) if named.contains(&clip.id) => from == DeleteFrom::Drive || self.bin(clip, &mut work),
                    Some(_) => true,
                    None => self.change_here(clip, &change, &mut work),
                };
            }
            for id in named {
                let is_here = here.iter().any(|c| c.id == *id);
                let Some(known) = self.entry_of(id).cloned() else {
                    done &= is_here || created(file) < Utc::now() - Duration::days(WAITS_FOR_DAYS);
                    continue;
                };
                if change.delete.is_some() {
                    // The phone took it off Drive. It stays off, unless the user chooses Upload.
                    if !known.removed {
                        self.entry(id)?.removed = true;
                        self.save()?;
                    }
                } else if !known.removed && (!is_here || self.videos_only) {
                    elsewhere.entry(id.clone()).or_default().push(change.clone());
                }
            }
            if done {
                used.push(file.id.clone());
            }
        }

        if work.changed {
            self.shared.change(|s| s.arrived += 1);
        }
        if let Some(why) = work.problem {
            self.shared.change(|s| s.phone_problem = Some(why));
        }
        for (id, changes) in elsewhere {
            self.change_on_drive(&id, &changes)?;
        }
        if work.changed {
            self.scan()?;
        }
        Ok(used)
    }

    /// Whether its edit has a part of a clip that's still on its way here from the phone, or not even on
    /// Drive yet.
    fn waits_for_a_part(&self, change: &PhoneChange) -> bool {
        let parts = change.edit.iter().flat_map(|edit| &edit.parts);
        parts.filter_map(|part| part.clip.as_deref()).any(|id| {
            !self.clips.iter().any(|f| f.clip.id == id)
                && (self.entry_of(id).is_none()
                    || self.phone_files.iter().any(|f| f.property("metal") == "clip" && f.property("clip") == id))
        })
    }

    /// Takes changes off Drive that are done.
    pub(super) fn drop_changes(&mut self, used: Vec<String>) -> Outcome {
        for id in used {
            self.drive()?.delete(&id)?;
            self.changes.remove(&id);
            self.phone_files.retain(|file| file.id != id);
        }
        Ok(())
    }

    /// Returns whether it's done. If not, it's tried again later.
    fn change_here(&self, clip: &ClipMetadata, change: &PhoneChange, work: &mut Work) -> bool {
        let store = FsLibraryStore::new(self.watch.clips_dir.clone());
        match at_normal_priority(|| store.apply_phone_change(&clip.file_path, change)) {
            Ok(changed) => {
                if changed && change.edit.is_some() {
                    self.follow_edit(clip);
                }
                work.changed |= changed;
                true
            }
            Err(e) => {
                at_normal_priority(|| tracing::warn!("Clip {} not changed yet: {e}", clip.id));
                false
            }
        }
    }

    /// Makes the clip's thumbnail again: something may be hidden now, or shown again.
    fn follow_edit(&self, clip: &ClipMetadata) {
        let jpg = FsLibraryStore::thumbnail_path_for(&clip.file_path);
        drop_stale_thumbnail(&clip.file_path, &jpg);
        if let (Some(paths), Ok(job)) = (&self.ffmpeg, JobObject::new()) {
            let at = (clip.duration_secs * 0.1).min(2.0);
            if let Err(e) = generate_thumbnail(paths, &job, &clip.file_path, &jpg, at) {
                at_normal_priority(|| tracing::warn!("No thumbnail of clip {} after its edit: {e}", clip.id));
            }
        }
    }

    /// Moves a clip of the library to the Recycle Bin. Returns whether that's done with, also when
    /// Windows can't use the bin and the file stays.
    fn bin(&self, clip: &ClipMetadata, work: &mut Work) -> bool {
        let store = FsLibraryStore::new(self.watch.clips_dir.clone());
        let recycle = self.recycle;
        match at_normal_priority(|| store.delete_clip(clip, &|file| recycle(file).map(drop))) {
            Ok(()) => {
                at_normal_priority(|| tracing::info!("Clip {} deleted from the phone", clip.id));
                work.changed = true;
                true
            }
            // It's playing or being exported.
            Err(StoreError::Io(e)) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => false,
            Err(e) => {
                let title = FsLibraryStore::heading(clip);
                work.problem = Some(format!("“{title}” was deleted on your phone, but it's still on this PC. {e}."));
                true
            }
        }
    }

    /// Changes the details on Drive of a clip that isn't on this PC any more, or whose details
    /// don't go there by themselves.
    fn change_on_drive(&mut self, id: &str, changes: &[PhoneChange]) -> Outcome {
        let Some(file) = self.entry_of(id).and_then(|c| c.details_id.clone()) else { return Ok(()) };
        let json = match self.drive()?.read_small(&file) {
            Err(DriveError::Gone) => return Ok(()),
            json => json?,
        };
        let details = serde_json::from_slice::<ClipDetails>(&json).ok().filter(|d| d.version <= DETAILS_VERSION);
        let Some(mut details) = details else {
            at_normal_priority(|| tracing::warn!("Details of clip {id} on Google Drive can't be changed"));
            return Ok(());
        };
        details.apply(changes);
        let json = serde_json::to_vec(&details).map_err(|e| DriveError::Failed(e.to_string()))?;
        // Files on Drive are named after the title.
        let name = format!("{}.mp4", sanitize_filename_segment(&details.title));
        let clip = ClipMetadata { id: id.into(), file_path: name.into(), ..ClipMetadata::default() };
        match self.put_small(&clip, FileKind::Details, &json) {
            Err(DriveError::Failed(why)) => {
                at_normal_priority(|| tracing::warn!("Details of clip {id} not uploaded: {why}"));
                Ok(())
            }
            done => done,
        }
    }
}

fn created(file: &PhoneFile) -> DateTime<Utc> {
    file.created.parse().unwrap_or_else(|_| Utc::now())
}

#[derive(Default)]
struct Work {
    /// Something in the library is different now.
    changed: bool,
    problem: Option<String>,
}
