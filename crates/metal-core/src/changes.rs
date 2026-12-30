//! Changes to clips made on the phone. It leaves each as a small file on Drive, and the recorder
//! applies them to the library. When a detail was changed in both places, the newest change wins.

use crate::models::{ClipMetadata, SessionEvent};
use crate::tags::{add_tag, same_tag, tidy_tag};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Goes up when an older PC would get something wrong. It leaves such a change alone then.
pub const CHANGE_VERSION: u32 = 1;
pub const MAX_TITLE_CHARS: usize = 200;
/// Every clip's details are read whenever the library opens, so a note can't be a whole book.
pub const MAX_NOTE_CHARS: usize = 10_000;

/// When the user last changed each detail: `title`, `note`, `favorite`, `tag:<in lowercase>` and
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

    /// Changes what was last changed before this. Doing it twice changes nothing more. Returns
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
