//! Where finished exports can be uploaded. Off until the user sets one up.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShareService {
    #[default]
    Off,
    Discord,
    S3,
    Http,
}

/// Sharing settings. The webhook URL, S3 secret key and token are secrets, so they live in
/// Windows Credential Manager and must never be added here: this is written to `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareConfig {
    pub service: ShareService,
    pub http_url: String,
    /// New clips are posted to Discord by themselves. Only counts while that's the service.
    pub discord_new_clips: bool,
    pub s3: S3Config,
}

impl ShareConfig {
    pub fn posts_new_clips(&self) -> bool {
        self.service == ShareService::Discord && self.discord_new_clips
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct S3Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// Folder inside the bucket. May be empty.
    pub prefix: String,
    pub access_key_id: String,
    /// Public address of the bucket. Without one, links are signed and expire.
    pub public_url: String,
}
