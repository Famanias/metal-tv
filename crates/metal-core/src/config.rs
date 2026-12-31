use crate::edit::write_whole;
use crate::brand::{APPDATA_DIR_NAME, OLD_APP_NAME, SAVE_DIR_NAME};
use crate::highlights::AutoClipConfig;
use crate::webcam::WebcamSpot;
use crate::models::{CaptureSource, EncoderKind, ResolutionPreset};
use crate::share::ShareConfig;
use crate::sounds::SoundSettings;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("TOML parse error: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("TOML serialize error: {0}")]
    TomlSer(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ToastCorner {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "top_left",
            Self::TopRight => "top_right",
            Self::BottomLeft => "bottom_left",
            Self::BottomRight => "bottom_right",
        }
    }
}

/// What the game track holds. The voice app is left out of it whenever it has its own track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameAudio {
    Everything,
    /// Just the captured window's program. A display has none, so it records everything.
    OnlyGame,
}

/// Well-known voice chat programs offered in the picker even when not running.
pub const COMMON_VOICE_APPS: &[&str] = &[
    "Discord.exe",
    "DiscordPTB.exe",
    "DiscordCanary.exe",
    "TeamSpeak.exe",
    "ts3client_win64.exe",
    "Mumble.exe",
    "Guilded.exe",
    "Zoom.exe",
    "Slack.exe",
    "Telegram.exe",
    "WhatsApp.exe",
    "Steam.exe",
    "ms-teams.exe",
    "Skype.exe",
    "Element.exe",
];

/// Readable name of a voice chat program: `Discord.exe` → `Discord`.
pub fn voice_app_name(exe: &str) -> &str {
    let base = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    let stem = match base.rsplit_once('.') {
        Some((s, ext)) if ext.eq_ignore_ascii_case("exe") => s,
        _ => base,
    };
    match stem.to_ascii_lowercase().as_str() {
        "discord" => "Discord",
        "discordptb" => "Discord PTB",
        "discordcanary" => "Discord Canary",
        "vesktop" => "Vesktop",
        "teamspeak" | "teamspeak3" => "TeamSpeak",
        s if s.starts_with("ts5client") => "TeamSpeak",
        s if s.starts_with("ts3client") => "TeamSpeak 3",
        "mumble" => "Mumble",
        "guilded" => "Guilded",
        "zoom" => "Zoom",
        "slack" => "Slack",
        "telegram" => "Telegram",
        "whatsapp" => "WhatsApp",
        "steam" => "Steam",
        "teams" | "ms-teams" => "Microsoft Teams",
        "skype" | "skypeapp" => "Skype",
        "element" => "Element",
        "ventrilo" => "Ventrilo",
        "revolt" => "Revolt",
        "signal" => "Signal",
        "viber" => "Viber",
        "webex" | "ciscocollabhost" => "Webex",
        "battle.net" => "Battle.net",
        _ => stem,
    }
}

/// Display label for a voice chat program, capitalizing unknown executable names (`brave.exe` → `Brave`).
pub fn voice_app_label(exe: &str) -> String {
    let name = voice_app_name(exe);
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            first.to_ascii_uppercase().to_string() + chars.as_str()
        }
        _ => name.to_string(),
    }
}

/// How long a replay can be, in seconds. It's kept in RAM, and 20 minutes take about 2 GB.
pub const REPLAY_SECS: std::ops::RangeInclusive<u32> = 10..=20 * 60;

// A setting missing from the file takes its default, so adding one never resets the others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub clips_dir: PathBuf,
    pub resolution: ResolutionPreset,
    pub fps: u32,
    pub video_bitrate_kbps: u32,
    pub buffer_seconds: u32,
    pub encoder_override: Option<EncoderKind>,
    pub clip_hotkey: String,
    pub record_hotkey: String,
    pub mic_enabled: bool,
    /// Specific WASAPI capture endpoint ID; `None` uses the Windows default input device.
    pub mic_device_id: Option<String>,
    /// Friendly name of the chosen microphone, shown when it is unplugged or offline.
    pub mic_device_name: Option<String>,
    pub auto_capture_games: bool,
    pub toast_enabled: bool,
    pub toast_corner: ToastCorner,
    pub sounds: SoundSettings,
    pub storage_cap_gb: Option<u32>,
    pub custom_game_exes: HashMap<String, String>,
    pub launch_on_startup: bool,
    /// The window's X quits the app and the recorder. Otherwise it hides the window in the tray.
    pub close_quits: bool,
    /// The notice that the app goes on in the tray was shown. It's only shown once.
    pub tray_notice_shown: bool,
    pub capture_source: CaptureSource,
    /// Hotkeys left empty are off.
    pub bookmark_hotkey: String,
    pub screenshot_hotkey: String,
    pub gif_hotkey: String,
    pub noise_gate: bool,
    /// Microphone sound quieter than this is recorded as silence.
    pub noise_gate_db: i32,
    pub push_to_talk: bool,
    pub push_to_talk_key: String,
    /// Save a clip when the player says "Metal, clip that".
    pub voice_clip: bool,
    /// Save a clip by itself when the game reports a multi-kill.
    pub auto_clip: AutoClipConfig,
    pub hud_enabled: bool,
    pub hud_corner: ToastCorner,
    pub share: ShareConfig,
    pub voice_track: bool,
    /// Specific voice chat executable to record (`None` = Auto-Detect from `voice_apps`).
    pub voice_app: Option<String>,
    /// Programs treated as voice chat when `voice_app` is `None`. The first one running gets the voice track.
    pub voice_apps: Vec<String>,
    pub game_audio: GameAudio,
    pub check_for_updates: bool,
    /// Leaves out the details file and preview picture that go to Google Drive with each clip.
    pub drive_videos_only: bool,
    /// New clips upload to Google Drive by themselves only once they're favorites.
    pub drive_favorites_only: bool,
    /// Records the webcam into clips and recordings.
    pub webcam_enabled: bool,
    /// Windows' ID of the chosen camera; `None` uses the first one.
    pub webcam_device_id: Option<String>,
    /// Name of the chosen camera, shown while it's unplugged.
    pub webcam_device_name: Option<String>,
    pub webcam_spot: WebcamSpot,
    pub webcam_in_screenshots: bool,
    /// Turns the webcam off and on while playing. Empty is off.
    pub webcam_hotkey: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            clips_dir: default_clips_dir(),
            resolution: ResolutionPreset::P1080,
            fps: 60,
            video_bitrate_kbps: 14_000,
            buffer_seconds: 60,
            encoder_override: None,
            clip_hotkey: "F8".to_string(),
            record_hotkey: "F9".to_string(),
            mic_enabled: true,
            mic_device_id: None,
            mic_device_name: None,
            auto_capture_games: true,
            toast_enabled: true,
            toast_corner: ToastCorner::TopRight,
            sounds: SoundSettings::default(),
            storage_cap_gb: Some(50),
            custom_game_exes: HashMap::new(),
            launch_on_startup: false,
            close_quits: false,
            tray_notice_shown: false,
            capture_source: CaptureSource::Auto,
            bookmark_hotkey: "F10".to_string(),
            screenshot_hotkey: "F7".to_string(),
            // Off: the F keys left over are ones browsers, Steam or games rely on.
            gif_hotkey: String::new(),
            noise_gate: false,
            noise_gate_db: -50,
            push_to_talk: false,
            push_to_talk_key: String::new(),
            voice_clip: false,
            auto_clip: AutoClipConfig::default(),
            hud_enabled: false,
            hud_corner: ToastCorner::TopLeft,
            share: ShareConfig::default(),
            voice_track: true,
            voice_app: None,
            voice_apps: [
                "Discord.exe",
                "DiscordPTB.exe",
                "DiscordCanary.exe",
                "Vesktop.exe",
                "TeamSpeak.exe",
                "ts3client_win64.exe",
                "ts3client_win32.exe",
                "Mumble.exe",
                "Guilded.exe",
            ]
            .map(String::from)
            .to_vec(),
            game_audio: GameAudio::Everything,
            check_for_updates: true,
            drive_videos_only: false,
            drive_favorites_only: false,
            webcam_enabled: false,
            webcam_device_id: None,
            webcam_device_name: None,
            webcam_spot: WebcamSpot::default(),
            webcam_in_screenshots: false,
            webcam_hotkey: String::new(),
        }
    }
}

pub fn default_config_path() -> PathBuf {
    if let Some(base) = directories::BaseDirs::new() {
        return base
            .config_dir()
            .join(APPDATA_DIR_NAME)
            .join("config.toml");
    }
    PathBuf::from("config.toml")
}

pub fn default_clips_dir() -> PathBuf {
    if let Some(user_dirs) = directories::UserDirs::new() {
        if let Some(video_dir) = user_dirs.video_dir() {
            return clips_dir_in(video_dir);
        }
        return clips_dir_in(&user_dirs.home_dir().join("Videos"));
    }
    PathBuf::from(SAVE_DIR_NAME)
}

/// The folder from before the app's new name if it's there, so nobody's library looks empty.
pub fn clips_dir_in(videos: &Path) -> PathBuf {
    let old = videos.join(OLD_APP_NAME);
    if old.is_dir() { old } else { videos.join(SAVE_DIR_NAME) }
}

impl AppConfig {
    pub fn load_or_default(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        let cfg: Self = toml::from_str(&raw)?;
        Ok(cfg)
    }

    /// Loads the config, falling back to defaults if it can't be read. An unreadable file is
    /// copied aside first, because the next save replaces it. Returns the copy's path.
    pub fn load_or_recover(path: &Path) -> (Self, Option<PathBuf>) {
        match Self::load_or_default(path) {
            Ok(config) => (config, None),
            Err(_) => {
                let backup = path.with_extension("unreadable.toml");
                let saved = std::fs::copy(path, &backup).is_ok();
                (Self::default(), saved.then_some(backup))
            }
        }
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content = toml::to_string_pretty(self)?;
        Ok(write_whole(path, &content)?)
    }
}
