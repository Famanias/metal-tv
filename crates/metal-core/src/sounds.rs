//! The short sounds that say something was saved, finished or failed. `make_sounds.py`, beside
//! them, made them.

use serde::{Deserialize, Serialize};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundStyle {
    Off,
    Metal,
    Soft,
    Arcade,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSettings {
    pub style: SoundStyle,
    /// From 0 to 100.
    pub volume: u32,
    /// The ones that aren't played.
    pub off: Vec<Sound>,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self { style: SoundStyle::Metal, volume: 85, off: Vec::new() }
    }
}

/// In the order of `sounds!`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    Saved,
    Screenshot,
    RecordingStarted,
    Bookmark,
    WebcamOn,
    WebcamOff,
    Finished,
    Copied,
    Deleted,
    Failed,
    RecordingStopped,
    GifSaved,
    GameFound,
    VoiceHeard,
    Uploaded,
    Imported,
    PutBack,
    Favorite,
    SettingsSaved,
    Hidden,
}

macro_rules! sounds {
    ($style:literal) => {
        sounds!($style, "saved", "screenshot", "started", "bookmark", "webcam-on", "webcam-off",
            "finished", "copied", "deleted", "failed", "stopped", "gif", "game-found", "voice-heard",
            "uploaded", "imported", "put-back", "favorite", "settings", "hidden")
    };
    ($style:literal, $($name:literal),+) => {
        [$(include_bytes!(concat!("../assets/sounds/", $style, "-", $name, ".wav")).as_slice()),+]
    };
}

static METAL: [&[u8]; 20] = sounds!("metal");
static SOFT: [&[u8]; 20] = sounds!("soft");
static ARCADE: [&[u8]; 20] = sounds!("arcade");

fn wav(style: SoundStyle, sound: Sound) -> Option<&'static [u8]> {
    let all = match style {
        SoundStyle::Off => return None,
        SoundStyle::Metal => &METAL,
        SoundStyle::Soft => &SOFT,
        SoundStyle::Arcade => &ARCADE,
    };
    Some(all[sound as usize])
}

/// The WAV with its samples turned up or down, from 0 to 100. The sounds were made to be heard at
/// 85; at 100 the loudest one just fits.
fn at_volume(wav: &[u8], volume: u32) -> Vec<u8> {
    const HEADER: usize = 44;
    // Squared, because the ear hears a halved level as a small step.
    let gain = (volume.min(100) as f32 / 100.0).powi(2) * 1.4;
    let mut out = wav.to_vec();
    for sample in out[HEADER..].chunks_exact_mut(2) {
        let level = f32::from(i16::from_le_bytes([sample[0], sample[1]]));
        sample.copy_from_slice(&((level * gain) as i16).to_le_bytes());
    }
    out
}

/// What to play for a sound, or `None` to stay quiet.
fn heard(settings: &SoundSettings, sound: Sound) -> Option<Vec<u8>> {
    if settings.volume == 0 || settings.off.contains(&sound) {
        return None;
    }
    wav(settings.style, sound).map(|wav| at_volume(wav, settings.volume))
}

/// Starts a sound, unless it's turned off, and returns at once. It cuts off one that this program still plays, which Windows
/// can take a moment for, so a thread of its own does that.
pub fn play(settings: &SoundSettings, sound: Sound) {
    static PLAYER: OnceLock<Sender<Vec<u8>>> = OnceLock::new();
    let Some(wav) = heard(settings, sound) else { return };
    let player = PLAYER.get_or_init(|| {
        let (tx, rx) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            // With SND_MEMORY the name is the file itself, which has to stay there while it plays:
            // until the next one has taken its place.
            let mut playing = Vec::new();
            for wav in rx {
                let file = PCWSTR(wav.as_ptr().cast());
                let _ = unsafe { PlaySoundW(file, None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
                drop(std::mem::replace(&mut playing, wav));
            }
        });
        tx
    });
    let _ = player.send(wav);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_has_its_own_short_sound_for_everything() {
        let mut seen = Vec::new();
        for style in [SoundStyle::Metal, SoundStyle::Soft, SoundStyle::Arcade] {
            for sound in [
                Sound::Saved,
                Sound::Screenshot,
                Sound::RecordingStarted,
                Sound::Bookmark,
                Sound::WebcamOn,
                Sound::WebcamOff,
                Sound::Finished,
                Sound::Copied,
                Sound::Deleted,
                Sound::Failed,
                Sound::RecordingStopped,
                Sound::GifSaved,
                Sound::GameFound,
                Sound::VoiceHeard,
                Sound::Uploaded,
                Sound::Imported,
                Sound::PutBack,
                Sound::Favorite,
                Sound::SettingsSaved,
                Sound::Hidden,
            ] {
                let wav = wav(style, sound).unwrap();
                assert_eq!((&wav[..4], &wav[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
                assert!(wav.len() < 110_000, "about a second at most: {style:?} {sound:?}");
                assert!(!seen.contains(&wav), "{style:?} {sound:?}");
                seen.push(wav);
            }
        }
        assert!(wav(SoundStyle::Off, Sound::Saved).is_none());
        // Turning the volume up or down reads the files by hand.
        for wav in seen {
            assert_eq!((&wav[20..24], &wav[34..40]), (&[1, 0, 1, 0][..], &b"\x10\0data"[..]));
        }
    }

    #[test]
    fn the_volume_goes_from_silent_to_as_loud_as_fits() {
        let loudest = |volume| {
            [SoundStyle::Metal, SoundStyle::Soft, SoundStyle::Arcade].map(|style| {
                let file = at_volume(wav(style, Sound::Screenshot).unwrap(), volume);
                let level = |s: &[u8]| i16::from_le_bytes([s[0], s[1]]).unsigned_abs();
                file[44..].chunks_exact(2).map(level).max().unwrap()
            })
        };
        assert_eq!(loudest(0), [0; 3]);
        for i in 0..3 {
            let levels = [30, 60, 85, 100].map(|v| loudest(v)[i]);
            assert!(levels.is_sorted() && levels[0] > 0 && levels[3] < 32_767, "{levels:?}");
        }
        assert_eq!(loudest(100), loudest(500));
    }

    #[test]
    fn only_the_sounds_that_are_on_are_heard() {
        let one_off = SoundSettings { off: vec![Sound::Copied], ..Default::default() };
        assert!(heard(&one_off, Sound::Copied).is_none() && heard(&one_off, Sound::Saved).is_some());
        let muted = SoundSettings { volume: 0, ..Default::default() };
        let no_style = SoundSettings { style: SoundStyle::Off, ..Default::default() };
        assert!(heard(&muted, Sound::Saved).is_none() && heard(&no_style, Sound::Saved).is_none());
        let saved = serde_json::to_string(&one_off).unwrap();
        assert_eq!(saved, r#"{"style":"metal","volume":85,"off":["copied"]}"#);
        assert_eq!(serde_json::from_str::<SoundSettings>(&saved).unwrap(), one_off);
    }
}
