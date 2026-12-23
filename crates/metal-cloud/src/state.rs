//! What's on Drive, kept in `cloud.json` beside the settings. Only the recorder writes it; the
//! app reads it.

use chrono::{DateTime, Utc};
use metal_core::library::FsLibraryStore;
use metal_core::models::ClipMetadata;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudState {
    /// The account that's connected now, by Google's ID.
    pub current: Option<String>,
    /// Kept after disconnecting, so connecting again doesn't upload everything twice.
    pub accounts: BTreeMap<String, AccountState>,
    /// Uploading waits for the user: Drive is full, or the sign-in stopped working. The storage
    /// limit doesn't keep clips for it then.
    pub stopped: bool,
    /// `AppConfig::drive_favorites_only`, as the recorder last followed it. Here too, so that
    /// everyone who reads this file agrees on what's waiting.
    pub favorites_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountState {
    pub email: String,
    /// Clips saved from this moment on upload by themselves.
    pub since: DateTime<Utc>,
    #[serde(default)]
    pub folder: Option<String>,
    /// By `ClipMetadata::id`.
    #[serde(default)]
    pub clips: BTreeMap<String, CloudClip>,
}

/// A clip that was, is being or will be uploaded.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudClip {
    pub video_id: Option<String>,
    /// Address of an unfinished upload. Works like a password, so it's never logged.
    pub upload_address: Option<String>,
    /// Size of the file that upload is for. Stays after it, so 0 means that none was ever started.
    pub upload_size: u64,
    /// The video on Drive was checked to be complete and identical.
    pub done: bool,
    /// It was, but the user has deleted it on Drive since.
    pub removed: bool,
    /// Trying again didn't help.
    pub failed: bool,
    /// The user chose Upload for it.
    pub asked: bool,
    pub details_id: Option<String>,
    pub picture_id: Option<String>,
    /// Fingerprints of the details and the picture that are on Drive.
    pub details_sent: Option<String>,
    pub picture_sent: Option<String>,
}

/// Leaves out the upload address.
impl std::fmt::Debug for CloudClip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudClip")
            .field("video_id", &self.video_id)
            .field("done", &self.done)
            .field("removed", &self.removed)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl AccountState {
    /// New clips upload by themselves. Full recordings, exports and other people's videos don't.
    pub fn uploads_by_itself(&self, clip: &ClipMetadata) -> bool {
        clip.made_by_us
            && !clip.is_full_recording
            && !FsLibraryStore::is_export(&clip.file_path)
            && clip.created_at >= self.since
    }
}

pub fn state_path(config_path: &Path) -> PathBuf {
    config_path.with_file_name("cloud.json")
}

impl CloudState {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(json) => serde_json::from_str(&json).map_err(|e| Error::new(ErrorKind::InvalidData, e)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&serde_json::to_vec_pretty(self).map_err(Error::other)?)?;
        // A power cut must not leave an empty file: it says which clips are on Drive already.
        file.sync_all()?;
        drop(file);
        // The app may be reading the old one at this moment.
        for _ in 0..10 {
            if std::fs::rename(&tmp, path).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::rename(&tmp, path)
    }

    pub fn account(&self) -> Option<&AccountState> {
        self.accounts.get(self.current.as_ref()?)
    }

    /// Whether the connected account has this clip's whole video.
    pub fn has_video(&self, clip_id: &str) -> bool {
        self.account().and_then(|a| a.clips.get(clip_id)).is_some_and(|c| c.done && !c.removed)
    }

    /// Whether this clip's video belongs on Drive: the user asked for it, its upload has started,
    /// or it goes by itself. A clip that waited once has an entry, but that alone isn't enough.
    pub fn is_wanted(&self, clip: &ClipMetadata) -> bool {
        let Some(account) = self.account() else { return false };
        let known = account.clips.get(&clip.id);
        known.is_some_and(|c| c.asked || c.upload_size > 0)
            || (known.is_some() || account.uploads_by_itself(clip)) && (clip.favorite || !self.favorites_only)
    }

    /// Whether the clip's video still has to go to the connected account.
    pub fn is_waiting(&self, clip: &ClipMetadata) -> bool {
        let known = self.account().and_then(|a| a.clips.get(&clip.id));
        !known.is_some_and(|c| c.done || c.failed) && self.is_wanted(clip)
    }

    /// Whether the clip can't be uploaded, and still should be.
    pub fn has_failed(&self, clip: &ClipMetadata) -> bool {
        let known = self.account().and_then(|a| a.clips.get(&clip.id));
        known.is_some_and(|c| c.failed) && self.is_wanted(clip)
    }

    /// Whether the storage limit has to leave this clip alone, because it isn't on Drive yet.
    pub fn keeps(&self, clip: &ClipMetadata) -> bool {
        !self.stopped && self.is_waiting(clip)
    }
}
