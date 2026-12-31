//! The details file that goes beside a clip's video on Drive, so the phone can show the clip as
//! this PC does. It has no paths in it: a Windows path has the user's name in it.

use chrono::{DateTime, Utc};
use metal_core::changes::{Changed, Details, PhoneChange};
pub use metal_core::changes::{ClipEdit, Part};
use metal_core::edit::EditList;
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, ClipKind, ClipMetadata, SessionEvent};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::SystemTime;

/// Goes up when an older reader would get something wrong. New fields alone don't need that.
pub const DETAILS_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipDetails {
    pub version: u32,
    pub id: String,
    /// As labelled in the library. `None` in details from before this was added.
    pub kind: Option<ClipKind>,
    pub title: String,
    pub game: String,
    /// As in the library. Empty if the game doesn't say, and then left out.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub map: String,
    pub created_at: DateTime<Utc>,
    pub duration_secs: f64,
    /// Of the clip on the PC. The one on Drive can differ a little.
    pub size_bytes: u64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub tracks: Vec<AudioTrack>,
    pub tags: Vec<String>,
    pub note: String,
    pub favorite: bool,
    /// Also in `events`. Phone apps up to 0.1.0 only know these.
    pub bookmarks: Vec<SessionEvent>,
    /// Every Moment: bookmarks, kills and steals. Empty in details from before this was added.
    #[serde(default)]
    pub events: Vec<SessionEvent>,
    /// `None` if the edit file can't be read.
    pub edit: Option<ClipEdit>,
    /// It may say what has to stay hidden, so the clip must not be shown or shared.
    pub edit_unreadable: bool,
    /// An export with something in it that a clip it was made from hides or mutes by now. It must
    /// not be shared.
    pub outdated_export: bool,
    /// ID of the video on Drive. It may still be on its way.
    pub video: String,
    /// ID of the preview picture on Drive. `None` while there's none with everything covered that
    /// the edit hides: an older picture must not be shown then.
    pub picture: Option<String>,
}

impl ClipDetails {
    /// `clip.file_path` has to be where the clip is now.
    pub fn new(clip: &ClipMetadata, video: String, picture: Option<String>) -> Self {
        let path = &clip.file_path;
        let edit = EditList::load(path).ok().map(|edit| ClipEdit {
            parts: edit
                .segments
                .iter()
                .map(|part| Part {
                    clip: if part.source == *path {
                        Some(clip.id.clone())
                    } else {
                        FsLibraryStore::saved_details(&part.source).map(|c| c.id)
                    },
                    start: part.start,
                    end: part.end,
                })
                .collect(),
            blur: edit.blur,
            volumes: edit.volumes,
            trim: edit.trim,
            thumbnail_at: edit.thumbnail_at,
            crop: edit.crop,
        });
        Self {
            version: DETAILS_VERSION,
            id: clip.id.clone(),
            kind: Some(FsLibraryStore::kind_of(clip)),
            title: clip.title.clone(),
            game: clip.game.clone(),
            map: clip.map.clone(),
            created_at: clip.created_at,
            duration_secs: clip.duration_secs,
            size_bytes: clip.size_bytes,
            width: clip.width,
            height: clip.height,
            fps: clip.fps,
            tracks: clip.tracks.clone(),
            tags: clip.tags.clone(),
            note: clip.note.clone(),
            favorite: clip.favorite,
            bookmarks: clip.events.iter().filter(|e| e.kind == "bookmark").cloned().collect(),
            events: clip.events.clone(),
            edit_unreadable: edit.is_none(),
            edit,
            outdated_export: FsLibraryStore::private_since(path).is_some(),
            video,
            picture,
        }
    }

    /// Makes changes from the phone in the details of a clip that isn't on this PC any more, so
    /// there's nothing here to compare them with. Oldest first.
    pub fn apply<'a>(&mut self, changes: impl IntoIterator<Item = &'a PhoneChange>) {
        if self.events.is_empty() {
            self.events = std::mem::take(&mut self.bookmarks);
        }
        let mut changed = Changed::new();
        for change in changes {
            change.apply(&mut Details {
                title: &mut self.title,
                note: &mut self.note,
                favorite: &mut self.favorite,
                tags: &mut self.tags,
                events: &mut self.events,
                duration_secs: self.duration_secs,
                changed: &mut changed,
            });
            // One that can't be read may hide something, so it isn't replaced.
            let old = self.edit.as_ref().filter(|_| !self.edit_unreadable);
            if let Some((old, new)) = old.and_then(|old| Some((old, change.newer_edit(&mut changed)?))) {
                let edit = new.keeping(old);
                if edit.blur != old.blur {
                    self.picture = None;
                }
                self.edit = Some(edit);
            }
        }
        self.bookmarks = self.events.iter().filter(|e| e.kind == "bookmark").cloned().collect();
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The clip's thumbnail, unless it may show something the edit hides. As in `thumbnail.rs`, one
/// that follows the edit has the edit file's date.
pub fn current_picture(video: &Path) -> Option<Vec<u8>> {
    let (edit_path, jpg) = (EditList::path_for(video), FsLibraryStore::thumbnail_path_for(video));
    let dates = (modified(&edit_path), modified(&jpg));
    let edit = EditList::load(video).ok()?;
    let must_follow = !edit.blur.is_empty() || edit.thumbnail_at.is_some();
    if must_follow && dates.0 != dates.1 {
        return None;
    }
    let picture = std::fs::read(&jpg).ok()?;
    // Something may have been hidden in the meantime.
    (dates == (modified(&edit_path), modified(&jpg))).then_some(picture)
}
