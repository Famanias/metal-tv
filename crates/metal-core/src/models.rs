use crate::changes::Changed;
use crate::edit::{BlurBox, FrameShape, MadeFrom, Segment};
use crate::hotkeys::HotkeyAction;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionPreset {
    P720,
    P1080,
    P1440,
    Native,
}

impl ResolutionPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
            Self::Native => "Native",
        }
    }

    pub fn target_height(self) -> Option<u32> {
        match self {
            Self::P720 => Some(720),
            Self::P1080 => Some(1080),
            Self::P1440 => Some(1440),
            Self::Native => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncoderKind {
    Nvenc,
    Amf,
    Qsv,
    /// Missing from the FFmpeg we ship: x264 is GPL.
    CpuX264,
    /// Windows' own encoder, on the CPU.
    MediaFoundation,
}

impl EncoderKind {
    pub fn ffmpeg_encoder(self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Amf => "h264_amf",
            Self::Qsv => "h264_qsv",
            Self::CpuX264 => "libx264",
            Self::MediaFoundation => "h264_mf",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Nvenc => "NVENC (H.264)",
            Self::Amf => "AMF (H.264)",
            Self::Qsv => "QuickSync (H.264)",
            Self::CpuX264 => "CPU x264",
            Self::MediaFoundation => "CPU (Windows)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// Everything together, stored first because most players only play the first track.
    Mix,
    Game,
    Voice,
    Mic,
}

impl TrackKind {
    pub(crate) const ALL: [Self; 4] = [Self::Mix, Self::Game, Self::Voice, Self::Mic];

    /// Shown in the app, and written into the video as the track's name.
    pub fn label(self) -> &'static str {
        match self {
            Self::Mix => "Full Mix",
            Self::Game => "Game Audio",
            Self::Voice => "Voice Chat",
            Self::Mic => "Microphone",
        }
    }
}

/// Quieter than this shows as 0% and counts as silent.
pub const MIN_GAIN: f32 = 0.005;

/// One adjustable audio track of a clip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioTrack {
    pub kind: TrackKind,
    /// Position among the file's audio streams.
    pub stream: u32,
    pub gain: f32,
    pub muted: bool,
}

impl AudioTrack {
    pub fn new(kind: TrackKind, stream: u32) -> Self {
        Self {
            kind,
            stream,
            gain: 1.0,
            muted: false,
        }
    }

    /// Volume to apply, with mute taken into account.
    pub fn volume(&self) -> f32 {
        if self.muted || self.gain < MIN_GAIN {
            0.0
        } else {
            self.gain.min(2.0)
        }
    }

    /// Works out the adjustable tracks from the names stored in a video. The mix is left out when
    /// its parts are there too. Files without our names are v1 clips (game, then mic) or not ours.
    pub fn from_names<S: AsRef<str>>(names: &[S]) -> Vec<Self> {
        let kinds: Option<Vec<TrackKind>> = names
            .iter()
            .map(|n| TrackKind::ALL.into_iter().find(|k| k.label() == n.as_ref()))
            .collect();
        let kinds = kinds.unwrap_or_else(|| match names.len() {
            2 => vec![TrackKind::Game, TrackKind::Mic],
            _ => vec![TrackKind::Game],
        });
        let only_one = kinds.len() == 1;
        (0u32..)
            .zip(kinds)
            .filter(|(_, kind)| only_one || *kind != TrackKind::Mix)
            .map(|(stream, kind)| Self::new(kind, stream))
            .collect()
    }
}

/// A moment marked during a recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEvent {
    pub at_ms: u64,
    /// What happened: `bookmark` for a hotkey press.
    pub kind: String,
    /// What reported it: `hotkey`, or later a game integration.
    pub source: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClipMetadata {
    pub id: String,
    pub title: String,
    pub game: String,
    /// Where it was played, as its players say it: `Mirage`. Empty if the game doesn't say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub map: String,
    pub created_at: DateTime<Utc>,
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub size_bytes: u64,
    pub file_path: PathBuf,
    pub thumbnail_path: Option<PathBuf>,
    pub is_full_recording: bool,
    #[serde(default)]
    pub tracks: Vec<AudioTrack>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// The user's own words. Never written into a video.
    #[serde(default)]
    pub note: String,
    /// Never deleted by the storage limit.
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub events: Vec<SessionEvent>,
    /// Never opened. Versions before this one leave it out, so their clips don't count as new.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_new: bool,
    /// Made by Metal TV. The storage limit only ever deletes these: a clips folder can hold
    /// other videos, and those get a sidecar too once they've been listed.
    #[serde(default)]
    pub made_by_us: bool,
    /// For an export: every clip in it, also those in an export it was made from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made_from: Vec<MadeFrom>,
    /// When the user last changed each detail, so the newest of a change here and one on the phone
    /// wins.
    #[serde(default, skip_serializing_if = "Changed::is_empty")]
    pub changed: Changed,
    /// The title was changed on the phone, and the file still has its old name. The app renames it:
    /// it knows whether the clip is open or needed for an export.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rename_file: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameEntry {
    pub exe: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureState {
    Idle,
    Buffering,
    Recording,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptureSource {
    #[default]
    Auto,
    Window {
        hwnd: isize,
        title: String,
        exe: String,
    },
    Display {
        device_name: String,
        friendly_name: String,
        width: u32,
        height: u32,
        is_primary: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowTarget {
    pub hwnd: isize,
    pub title: String,
    pub exe: String,
    pub display_label: String,
    pub is_known_game: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayTarget {
    pub hmonitor: isize,
    pub index: u32,
    pub device_name: String,
    pub friendly_name: String,
    pub width: u32,
    pub height: u32,
    pub is_primary: bool,
    pub display_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceTarget {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceAppTarget {
    pub exe: String,
    pub label: String,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CaptureTargets {
    pub windows: Vec<WindowTarget>,
    pub displays: Vec<DisplayTarget>,
    #[serde(default)]
    pub microphones: Vec<AudioDeviceTarget>,
    #[serde(default)]
    pub voice_apps: Vec<VoiceAppTarget>,
    #[serde(default)]
    pub webcams: Vec<WebcamTarget>,
}

/// A camera that can be picked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebcamTarget {
    pub id: String,
    pub name: String,
}

/// What the webcam is doing right now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "why", rename_all = "snake_case")]
pub enum WebcamStatus {
    /// Off in Settings, or nothing is being captured. The camera is closed.
    #[default]
    Off,
    /// Turned off with the hotkey. The camera is closed.
    Paused,
    Starting,
    /// The camera is open and gets recorded.
    On,
    /// It can't be recorded, and why. Capture goes on without it, and it's tried again.
    Problem(String),
}

/// Whether the microphone is being recorded at this moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicState {
    #[default]
    Off,
    /// Recorded as silence: below the noise gate, or the push-to-talk key isn't held.
    Muted,
    Live,
}

/// Whether voice chat can be recorded separately right now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "app", rename_all = "snake_case")]
pub enum VoiceStatus {
    #[default]
    NotRunning,
    /// The voice app that's open.
    Running(String),
    /// This Windows version can't record one program by itself.
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    Clip,
    /// A full recording.
    Session,
    Export,
}

/// What the uploads to Google Drive are doing, or the posts to Discord.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DriveActivity {
    /// Not connected, or turned off.
    #[default]
    Off,
    /// Connected, with nothing to do.
    Idle,
    Uploading {
        title: String,
        percent: u8,
        /// `ClipMetadata::id`. Empty from a recorder that doesn't say it yet.
        #[serde(default)]
        clip: String,
    },
    /// Getting a video that was added on the phone.
    Downloading {
        title: String,
        percent: u8,
    },
    /// Goes on by itself. Completes "Waiting …", such as "until your game closes".
    Waiting {
        why: String,
    },
    /// Stopped until the user does something about it. A whole sentence.
    Stopped {
        why: String,
    },
    /// The sign-in no longer works.
    SignedOut,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriveStatus {
    /// Address of the connected Google account.
    pub email: Option<String>,
    pub activity: DriveActivity,
    /// Clips still to upload, with the one in progress.
    pub left: u32,
    /// Goes up whenever `cloud.json` says something new about a clip.
    pub version: u64,
    /// Bytes used in the whole Google account. `None` until Google said it.
    pub used_bytes: Option<u64>,
    /// `None` if the account has no limit.
    pub limit_bytes: Option<u64>,
    /// Goes up whenever something from the phone came into the library or changed there.
    pub arrived: u64,
    /// What couldn't be done that was asked for on the phone. A whole sentence.
    pub phone_problem: Option<String>,
}

/// New clips that are posted to Discord by themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostStatus {
    pub activity: DriveActivity,
    /// Clips still to post, with the one in progress.
    pub left: u32,
    /// Why the last try failed. A whole sentence.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureStatus {
    pub state: CaptureState,
    pub active_game: Option<String>,
    pub active_exe: Option<String>,
    #[serde(default)]
    pub active_source_label: Option<String>,
    pub encoder: EncoderKind,
    pub buffer_seconds: u32,
    #[serde(default)]
    pub buffer_fragments: usize,
    pub fps: u32,
    pub resolution: ResolutionPreset,
    pub recording_elapsed_secs: u64,
    #[serde(default)]
    pub clip_hotkey_ok: bool,
    #[serde(default)]
    pub clip_hotkey_error: Option<String>,
    #[serde(default)]
    pub record_hotkey_ok: bool,
    #[serde(default)]
    pub record_hotkey_error: Option<String>,
    pub last_error: Option<String>,
    /// What has to happen before capture can start, completing "Waiting for …".
    #[serde(default)]
    pub waiting_for: Option<String>,
    /// Goes up whenever a clip or recording is added, so the library knows to reload.
    #[serde(default)]
    pub library_version: u64,
    /// Hotkeys that couldn't be registered, and why.
    #[serde(default)]
    pub hotkey_errors: Vec<(HotkeyAction, String)>,
    /// Bookmarks in the recording in progress.
    #[serde(default)]
    pub bookmarks: u32,
    #[serde(default)]
    pub mic: MicState,
    /// Microphone level before the noise gate, while something is being captured.
    #[serde(default)]
    pub mic_db: Option<i32>,
    /// Why the voice command can't listen, if it's on and can't.
    #[serde(default)]
    pub voice_clip_error: Option<String>,
    /// Why automatic clips don't work, if they're on and don't.
    #[serde(default)]
    pub auto_clip_error: Option<String>,
    #[serde(default)]
    pub voice: VoiceStatus,
    #[serde(default)]
    pub drive: DriveStatus,
    #[serde(default)]
    pub discord: PostStatus,
    /// Whether the recorder process itself is running as Administrator.
    #[serde(default)]
    pub daemon_elevated: bool,
    /// Active Administrator game or window blocking global hotkeys while the recorder runs as a
    /// standard user (Windows UIPI). `None` when the recorder is elevated or nothing blocks keys.
    #[serde(default)]
    pub elevated_target: Option<String>,
    #[serde(default)]
    pub webcam: WebcamStatus,
}

impl Default for CaptureStatus {
    fn default() -> Self {
        Self {
            state: CaptureState::Idle,
            active_game: None,
            active_exe: None,
            active_source_label: None,
            encoder: EncoderKind::CpuX264,
            buffer_seconds: 60,
            buffer_fragments: 0,
            fps: 60,
            resolution: ResolutionPreset::P1080,
            recording_elapsed_secs: 0,
            clip_hotkey_ok: false,
            clip_hotkey_error: None,
            record_hotkey_ok: false,
            record_hotkey_error: None,
            last_error: None,
            waiting_for: None,
            library_version: 0,
            hotkey_errors: Vec::new(),
            webcam: WebcamStatus::Off,
            bookmarks: 0,
            mic: MicState::Off,
            mic_db: None,
            voice_clip_error: None,
            auto_clip_error: None,
            voice: VoiceStatus::default(),
            drive: DriveStatus::default(),
            discord: PostStatus::default(),
            daemon_elevated: false,
            elevated_target: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportTarget {
    Original,
    Discord10Mb,
    Discord20Mb,
    Discord50Mb,
    CustomMb(u32),
}

impl ExportTarget {
    pub fn target_mb(self) -> Option<f64> {
        match self {
            Self::Original => None,
            Self::Discord10Mb => Some(10.0),
            Self::Discord20Mb => Some(20.0),
            Self::Discord50Mb => Some(50.0),
            Self::CustomMb(mb) => Some(f64::from(mb.max(1))),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Original => "Original Quality".to_string(),
            Self::Discord10Mb => "Discord (10 MB)".to_string(),
            Self::Discord20Mb => "Discord (20 MB)".to_string(),
            Self::Discord50Mb => "Discord (50 MB)".to_string(),
            Self::CustomMb(mb) => format!("Custom ({mb} MB)"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportRequest {
    /// Parts to join. A plain trim is one part.
    pub segments: Vec<Segment>,
    pub output_path: PathBuf,
    pub target: ExportTarget,
    /// Volumes. A clip with other tracks than these is matched to them by kind.
    pub tracks: Vec<AudioTrack>,
    pub frame: FrameShape,
    /// Hidden in every part, on top of what each source's own saved edit hides. What that edit
    /// mutes is muted in the source's parts too.
    pub blur: Vec<BlurBox>,
    pub encoder: EncoderKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportProgress {
    pub fraction: f32,
    pub out_time_secs: f64,
    pub done: bool,
}
