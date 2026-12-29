//! Which sounds Metal TV plays, and how loud.

use super::settings::{card, SettingsAction};
use crate::icons::{ghost_icon_button, VectorIcon};
use crate::theme::{BG_HOVER, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::widgets::{form_row, hint, secondary_button, segmented, slider, toggle, CONTROL_H};
use egui::{Label, Ui, WidgetInfo};
use metal_core::sounds::{Sound, SoundSettings, SoundStyle};

const SOUNDS: [(Sound, &str); 20] = [
    (Sound::Saved, "Clip or Recording Saved"),
    (Sound::Screenshot, "Screenshot"),
    (Sound::GifSaved, "GIF Saved"),
    (Sound::RecordingStarted, "Recording Started"),
    (Sound::RecordingStopped, "Recording Stopped"),
    (Sound::Bookmark, "Bookmark Added"),
    (Sound::GameFound, "Game Found"),
    (Sound::VoiceHeard, "Voice Command Heard"),
    (Sound::WebcamOn, "Webcam On"),
    (Sound::WebcamOff, "Webcam Off"),
    (Sound::Finished, "Export Finished"),
    (Sound::Uploaded, "Upload Finished"),
    (Sound::Imported, "Videos Added"),
    (Sound::Copied, "Clip or Link Copied"),
    (Sound::Favorite, "Marked as Favorite"),
    (Sound::Deleted, "Clip Deleted"),
    (Sound::PutBack, "Delete Undone"),
    (Sound::SettingsSaved, "Settings Saved"),
    (Sound::Hidden, "Hidden in the Tray"),
    (Sound::Failed, "Something Failed"),
];

pub fn show_sounds_card(ui: &mut Ui, sounds: &mut SoundSettings, action: &mut SettingsAction) {
    card(ui, "APP SOUNDS", |ui| {
        form_row(ui, "Style", |ui| {
            let styles = [
                (SoundStyle::Off, "Off"),
                (SoundStyle::Metal, "Metal"),
                (SoundStyle::Soft, "Soft"),
                (SoundStyle::Arcade, "Arcade"),
            ];
            if let Some(style) = segmented(ui, &styles, Some(sounds.style)) {
                sounds.style = style;
                *action = SettingsAction::TrySound(Sound::Saved);
            }
        });
        hint(ui, "With Game Audio on Everything, your clips can pick these sounds up.");
        if sounds.style == SoundStyle::Off {
            return;
        }
        form_row(ui, "Volume", |ui| volume(ui, &mut sounds.volume, action));
        form_row(ui, "Play a Sound For", |ui| {
            if secondary_button(ui, "Turn All On").clicked() {
                sounds.off.clear();
            }
            if secondary_button(ui, "Turn All Off").clicked() {
                sounds.off = SOUNDS.map(|(sound, _)| sound).to_vec();
            }
        });
        for (sound, name) in SOUNDS {
            form_row(ui, name, |ui| {
                let mut on = !sounds.off.contains(&sound);
                let tip = format!("Listen to {name}");
                if ghost_icon_button(ui, VectorIcon::Play, 30.0, TEXT_SECONDARY, BG_HOVER, &tip).clicked() {
                    *action = SettingsAction::TrySound(sound);
                }
                if toggle(ui, &mut on, name).changed() {
                    sounds.off.retain(|s| *s != sound);
                    if on {
                        *action = SettingsAction::TrySound(sound);
                    } else {
                        sounds.off.push(sound);
                    }
                }
            });
        }
    });
}

fn volume(ui: &mut Ui, volume: &mut u32, action: &mut SettingsAction) {
    let tint = |lit| if lit { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let muted = tint(*volume == 0);
    if ghost_icon_button(ui, VectorIcon::SpeakerMuted, 30.0, muted, BG_HOVER, "Mute").clicked() {
        *volume = 0;
    }
    let bar = ui.scope(|ui| slider(ui, volume, 0..=100, 180.0)).inner;
    bar.widget_info(|| WidgetInfo::slider(true, f64::from(*volume), "Volume of the sounds"));
    let full = tint(*volume == 100);
    let full = ghost_icon_button(ui, VectorIcon::Speaker, 30.0, full, BG_HOVER, "Full volume").clicked();
    if full {
        *volume = 100;
    }
    // Once the slider is let go, or for each press of an arrow key.
    if full || bar.drag_stopped() || (bar.changed() && !bar.dragged()) {
        *action = SettingsAction::TrySound(Sound::Saved);
    }
    ui.add_sized([44.0, CONTROL_H], Label::new(format!("{volume}%")));
}
