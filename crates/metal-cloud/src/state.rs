//! What's on Drive, kept in `cloud.json` beside the settings. Only the recorder writes it; the
//! app reads it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudState {
    /// The account that's connected now, by Google's ID.
    pub current: Option<String>,
    /// Kept after disconnecting, so connecting again doesn't upload everything twice.
    pub accounts: BTreeMap<String, AccountState>,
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudClip {
    pub video_id: Option<String>,
    /// Address of an unfinished upload. Works like a password, so it's never logged.
    pub upload_address: Option<String>,
    /// The video on Drive was checked to be complete and identical.
    pub done: bool,
}

pub fn state_path(config_path: &Path) -> PathBuf {
    config_path.with_file_name("cloud.json")
}

impl CloudState {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(json) => serde_json::from_str(&json).map_err(std::io::Error::other),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, path)
    }

    pub fn account(&self) -> Option<&AccountState> {
        self.accounts.get(self.current.as_ref()?)
    }

    /// Whether the connected account has this clip's whole video.
    pub fn has_video(&self, clip_id: &str) -> bool {
        self.account().and_then(|a| a.clips.get(clip_id)).is_some_and(|c| c.done)
    }
}
