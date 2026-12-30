//! Changes to clips made on the phone. It leaves each as a small file on Drive, and the recorder
//! applies them to the library. When a detail was changed in both places, the newest change wins.

use crate::edit::{keep_hidden, keep_silent, BlurBox, Crop, EditList, Segment, TrackVolume};
use crate::models::{ClipMetadata, SessionEvent};
use crate::tags::{add_tag, same_tag, tidy_tag};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Goes up when an older PC would get something wrong. It leaves such a change alone then.
pub const CHANGE_VERSION: u32 = 2;
pub const MAX_TITLE_CHARS: usize = 200;
/// Every clip's details are read whenever the library opens, so a note can't be a whole book.
pub const MAX_NOTE_CHARS: usize = 10_000;

/// When the user last changed each detail: `title`, `note`, `favorite`, `edit`, `tag:<in lowercase>` and
/// `bookmark:<at_ms>`, also for a tag or bookmark that's gone since.
pub type Changed = BTreeMap<String, DateTime<Utc>>;

/// One change, as the phone writes it (`Change.kt`). What isn't in it stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhoneChange {
    pub version: u32,
    pub at: DateTime<Utc>,
    /// `ClipMetadata::id` of the clips it's for.
    pub clips: Vec<String>,
    pub title: Option<String>,
    pub note: Option<String>,
    pub favorite: Option<bool>,
    pub remove_tags: Vec<String>,
    /// Added after the others are removed.
    pub add_tags: Vec<String>,
    /// An album that got another name. The tags change on every clip that has it, also on ones that
    /// aren't on Drive.
    pub renamed_album: Option<String>,
    /// New ones, and new names for ones that are there.
    pub bookmarks: Vec<PhoneBookmark>,
    /// By `SessionEvent::at_ms`.
    pub remove_bookmarks: Vec<u64>,
    /// The clips were deleted on the phone, which has taken them off Drive.
    pub delete: Option<DeleteFrom>,
    /// All of it: the newest edit wins as a whole. What this PC hides or mutes stays that way.
    pub edit: Option<ClipEdit>,
}

/// `EditList` as it goes to and from the phone, with clip IDs for paths.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipEdit {
    pub parts: Vec<Part>,
    pub blur: Vec<BlurBox>,
    pub volumes: Vec<TrackVolume>,
    pub trim: Option<(f64, f64)>,
    pub thumbnail_at: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// `None` if the PC doesn't have that clip any more.
    pub clip: Option<String>,
    /// In seconds from the start of that clip.
    pub start: f64,
    pub end: f64,
}

impl ClipEdit {
    /// Only `false` for something the phone never makes.
    fn makes_sense(&self) -> bool {
        let stretch = |start: f64, end: f64| start.is_finite() && end.is_finite() && 0.0 <= start && start < end;
        self.parts.iter().all(|p| stretch(p.start, p.end))
            && self.trim.is_none_or(|(start, end)| stretch(start, end))
            && self.blur.iter().all(|b| {
                [b.x, b.y, b.w, b.h].iter().all(|v| v.is_finite()) && b.during.is_none_or(|(start, end)| stretch(start, end))
            })
            && self.volumes.iter().all(|v| v.gain.is_finite() && v.gain >= 0.0)
            && self.crop.is_none_or(|c| c.at.is_finite())
    }

    /// This edit from the phone, for a clip that has `old` now.
    pub fn keeping(&self, old: &Self) -> Self {
        Self {
            blur: keep_hidden(&old.blur, &self.blur),
            volumes: keep_silent(&old.volumes, &self.volumes),
            thumbnail_at: old.thumbnail_at,
            ..self.clone()
        }
    }

    /// The same for an edit on this PC. Without a file for every part, the clip keeps the parts it has.
    pub fn onto(&self, old: &EditList, file: impl Fn(&str) -> Option<PathBuf>) -> EditList {
        let parts = self.parts.iter().map(|part| {
            let file = file(part.clip.as_deref()?)?;
            Some(Segment::new(file, part.start, part.end))
        });
        let (segments, trim) = match parts.collect::<Option<Vec<_>>>() {
            Some(segments) => (segments, self.trim),
            None => (old.segments.clone(), old.trim),
        };
        EditList {
            segments,
            trim,
            blur: keep_hidden(&old.blur, &self.blur),
            volumes: keep_silent(&old.volumes, &self.volumes),
            thumbnail_at: old.thumbnail_at,
            crop: self.crop,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneBookmark {
    pub at_ms: u64,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteFrom {
    Drive,
    /// The PC's file goes to the Recycle Bin as well.
    DriveAndPc,
}

/// What the phone can change about a clip, wherever its details are kept.
pub struct Details<'a> {
    pub title: &'a mut String,
    pub note: &'a mut String,
    pub favorite: &'a mut bool,
    pub tags: &'a mut Vec<String>,
    pub events: &'a mut Vec<SessionEvent>,
    pub duration_secs: f64,
    pub changed: &'a mut Changed,
}

impl PhoneChange {
    /// `None` if it can't be read. `latest` is when it got to Drive: a phone whose clock is ahead
    /// must not win over everything that the PC does later.
    pub fn read(json: &[u8], latest: DateTime<Utc>) -> Option<Self> {
        let mut change: Self = serde_json::from_slice(json).ok()?;
        change.at = change.at.min(latest);
        Some(change)
    }

    pub fn is_for(&self, id: &str, tags: &[String]) -> bool {
        self.clips.iter().any(|c| c == id)
            || self.renamed_album.as_ref().is_some_and(|album| tags.iter().any(|t| same_tag(t, album)))
    }

    /// The edit in it, unless the clip was edited after this.
    pub fn newer_edit(&self, changed: &mut Changed) -> Option<&ClipEdit> {
        let edit = self.edit.as_ref().filter(|edit| edit.makes_sense())?;
        if changed.get("edit").is_some_and(|last| *last >= self.at) {
            return None;
        }
        changed.insert("edit".into(), self.at);
        Some(edit)
    }

    /// Changes what was last changed before this, apart from the edit, which is kept elsewhere. Doing it twice changes nothing more. Returns
    /// whether anything is different now.
    pub fn apply(&self, to: &mut Details) -> bool {
        let at = self.at;
        let changed = &mut *to.changed;
        let mut newest = |what: String| {
            let wins = changed.get(&what).is_none_or(|last| *last < at);
            if wins {
                changed.insert(what, at);
            }
            wins
        };
        let mut done = false;

        let title = self.title.as_deref().map(|t| one_line(t, MAX_TITLE_CHARS)).filter(|t| !t.is_empty());
        if let Some(title) = title.filter(|_| newest("title".into())) {
            *to.title = title;
            done = true;
        }
        if let Some(note) = self.note.as_deref().filter(|_| newest("note".into())) {
            *to.note = note.chars().take(MAX_NOTE_CHARS).collect();
            done = true;
        }
        if let Some(favorite) = self.favorite.filter(|_| newest("favorite".into())) {
            *to.favorite = favorite;
            done = true;
        }

        // A tag that's removed and added is only spelled in another way.
        let tidy = |tags: &[String]| -> Vec<String> {
            tags.iter().map(|t| tidy_tag(t)).filter(|t| !t.is_empty()).collect()
        };
        let (remove, add) = (tidy(&self.remove_tags), tidy(&self.add_tags));
        let keys: BTreeSet<String> = remove.iter().chain(&add).map(|t| t.to_lowercase()).collect();
        let wins: BTreeSet<String> = keys.into_iter().filter(|key| newest(format!("tag:{key}"))).collect();
        done |= !wins.is_empty();
        for tag in remove.iter().filter(|t| wins.contains(&t.to_lowercase())) {
            to.tags.retain(|t| !same_tag(t, tag));
        }
        for tag in add.iter().filter(|t| wins.contains(&t.to_lowercase())) {
            add_tag(to.tags, tag);
        }

        let last = (to.duration_secs * 1000.0) as u64;
        for mark in self.bookmarks.iter().filter(|b| last == 0 || b.at_ms <= last) {
            if !newest(format!("bookmark:{}", mark.at_ms)) {
                continue;
            }
            let label = one_line(&mark.label, MAX_TITLE_CHARS);
            match to.events.iter_mut().find(|e| is_bookmark(e, mark.at_ms)) {
                Some(known) => known.label = label,
                None => {
                    let place = to.events.partition_point(|e| e.at_ms <= mark.at_ms);
                    let (kind, source) = ("bookmark".into(), "phone".into());
                    to.events.insert(place, SessionEvent { at_ms: mark.at_ms, kind, source, label });
                }
            }
            done = true;
        }
        for at_ms in &self.remove_bookmarks {
            if newest(format!("bookmark:{at_ms}")) {
                to.events.retain(|e| !is_bookmark(e, *at_ms));
                done = true;
            }
        }
        done
    }
}

fn is_bookmark(event: &SessionEvent, at_ms: u64) -> bool {
    event.kind == "bookmark" && event.at_ms == at_ms
}

fn one_line(text: &str, most: usize) -> String {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().take(most).collect::<String>().trim_end().to_string()
}

/// Notes what the user changed on this PC, by comparing the clip with how it was `before`.
pub(crate) fn note_changes(before: &ClipMetadata, clip: &mut ClipMetadata, now: DateTime<Utc>) {
    let mut keys = Vec::new();
    for (what, same) in [
        ("title", before.title == clip.title),
        ("note", before.note == clip.note),
        ("favorite", before.favorite == clip.favorite),
    ] {
        if !same {
            keys.push(what.to_string());
        }
    }
    let tags = |clip: &ClipMetadata| -> BTreeSet<String> { clip.tags.iter().cloned().collect() };
    keys.extend(tags(before).symmetric_difference(&tags(clip)).map(|t| format!("tag:{}", t.to_lowercase())));
    let marks = |clip: &ClipMetadata| -> BTreeSet<(u64, String)> {
        let marks = clip.events.iter().filter(|e| e.kind == "bookmark");
        marks.map(|e| (e.at_ms, e.label.clone())).collect()
    };
    keys.extend(marks(before).symmetric_difference(&marks(clip)).map(|(at, _)| format!("bookmark:{at}")));
    clip.changed.extend(keys.into_iter().map(|key| (key, now)));
}

impl ClipMetadata {
    pub fn details_mut(&mut self) -> Details<'_> {
        Details {
            title: &mut self.title,
            note: &mut self.note,
            favorite: &mut self.favorite,
            tags: &mut self.tags,
            events: &mut self.events,
            duration_secs: self.duration_secs,
            changed: &mut self.changed,
        }
    }
}
