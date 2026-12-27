use crate::config::AppConfig;
use serde::{Deserialize, Serialize};

/// Everything a global hotkey can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    SaveClip,
    ToggleRecording,
    Bookmark,
    Screenshot,
    SaveGif,
    ToggleWebcam,
}

impl HotkeyAction {
    pub const ALL: [Self; 6] = [
        Self::SaveClip,
        Self::ToggleRecording,
        Self::Bookmark,
        Self::Screenshot,
        Self::SaveGif,
        Self::ToggleWebcam,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SaveClip => "Save Instant Replay",
            Self::ToggleRecording => "Start / Stop Recording",
            Self::Bookmark => "Add Bookmark",
            Self::Screenshot => "Take Screenshot",
            Self::SaveGif => "Save GIF",
            Self::ToggleWebcam => "Turn Webcam Off / On",
        }
    }

    pub fn key(self, config: &AppConfig) -> &str {
        match self {
            Self::SaveClip => &config.clip_hotkey,
            Self::ToggleRecording => &config.record_hotkey,
            Self::Bookmark => &config.bookmark_hotkey,
            Self::Screenshot => &config.screenshot_hotkey,
            Self::SaveGif => &config.gif_hotkey,
            Self::ToggleWebcam => &config.webcam_hotkey,
        }
    }

    pub fn key_mut(self, config: &mut AppConfig) -> &mut String {
        match self {
            Self::SaveClip => &mut config.clip_hotkey,
            Self::ToggleRecording => &mut config.record_hotkey,
            Self::Bookmark => &mut config.bookmark_hotkey,
            Self::Screenshot => &mut config.screenshot_hotkey,
            Self::SaveGif => &mut config.gif_hotkey,
            Self::ToggleWebcam => &mut config.webcam_hotkey,
        }
    }
}

pub const MOD_ALT: u32 = 1;
pub const MOD_CTRL: u32 = 2;
pub const MOD_SHIFT: u32 = 4;

/// Windows key code of a letter, digit or function key.
fn plain_key(name: &str) -> Option<u32> {
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x6F + n);
    }
    match name.as_bytes() {
        [b] if b.is_ascii_alphanumeric() => Some(u32::from(b.to_ascii_uppercase())),
        _ => None,
    }
}

/// Reads a hotkey such as `F8` or `Ctrl+Shift+F9` as Windows modifier flags and a key code.
pub fn parse_hotkey(spec: &str) -> Option<(u32, u32)> {
    let (mut mods, mut key) = (0, None);
    for part in spec.split('+') {
        match part.trim().to_ascii_lowercase().as_str() {
            "alt" => mods |= MOD_ALT,
            "ctrl" | "control" => mods |= MOD_CTRL,
            "shift" => mods |= MOD_SHIFT,
            name if key.is_none() => key = Some(plain_key(name)?),
            _ => return None,
        }
    }
    Some((mods, key?))
}

/// Reads a push-to-talk key: one key by itself, including the ones games and Discord use for it.
pub fn parse_talk_key(name: &str) -> Option<u32> {
    let name = name.trim().to_ascii_lowercase();
    Some(match name.as_str() {
        "mouse3" => 0x04,
        "mouse4" => 0x05,
        "mouse5" => 0x06,
        "tab" => 0x09,
        "shift" => 0x10,
        "ctrl" | "control" => 0x11,
        "alt" => 0x12,
        "capslock" | "caps lock" => 0x14,
        "space" => 0x20,
        "`" | "~" => 0xC0,
        name => plain_key(name)?,
    })
}

/// What's wrong with the chosen keys, if anything, worded for the settings screen.
pub fn key_problem(config: &AppConfig) -> Option<String> {
    let mut used: Vec<((u32, u32), &str)> = Vec::new();
    for action in HotkeyAction::ALL {
        let key = action.key(config).trim();
        if key.is_empty() {
            continue;
        }
        let Some(parsed) = parse_hotkey(key) else {
            return Some(format!(
                "\"{key}\" isn't a key that works for {}. Try F8.",
                action.label()
            ));
        };
        if let Some((_, other)) = used.iter().find(|(k, _)| *k == parsed) {
            return Some(format!("{key} is used for both {other} and {}.", action.label()));
        }
        used.push((parsed, action.label()));
    }
    if config.push_to_talk {
        let key = config.push_to_talk_key.trim();
        let Some(code) = parse_talk_key(key) else {
            return Some("Push-to-talk needs one key, such as V, Mouse4 or CapsLock.".into());
        };
        // A hotkey is taken away from every other app, so Discord would never see it.
        if let Some((_, other)) = used.iter().find(|(k, _)| *k == (0, code)) {
            return Some(format!("{key} is used for both {other} and push-to-talk."));
        }
    }
    None
}
