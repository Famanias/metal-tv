//! The Google Drive card on the Sharing page in Settings. It works straight away, without Save
//! Settings.

use crate::drive::DriveLink;
use crate::theme::{ACCENT_AMBER, STATUS_DANGER, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::settings::{card, SettingsAction};
use crate::widgets::{form_row, hint, primary_button, secondary_button, toggle_row};
use egui::{Color32, RichText, Ui};
use metal_core::models::{DriveActivity, DriveStatus};

pub fn count_clips(n: u32) -> String {
    match n {
        1 => "1 clip".into(),
        n => format!("{n} clips"),
    }
}

/// What the uploads are doing, for a connected account.
fn state_text(online: bool, status: &DriveStatus) -> (String, Color32) {
    if !online {
        let text = "The recorder isn't running, so nothing is uploaded now.";
        return (text.into(), ACCENT_AMBER);
    }
    match &status.activity {
        DriveActivity::Off => ("Connecting…".into(), TEXT_SECONDARY),
        DriveActivity::Idle => ("Everything is uploaded.".into(), TEXT_PRIMARY),
        DriveActivity::Uploading { title, percent } => {
            (format!("Uploading {title} ({percent}%)"), TEXT_PRIMARY)
        }
        DriveActivity::Waiting { why } => (format!("Waiting {why}."), TEXT_PRIMARY),
        DriveActivity::Stopped { why } => (format!("Stopped. {why}"), STATUS_DANGER),
        DriveActivity::SignedOut => {
            ("The sign-in no longer works. Connect again to go on.".into(), STATUS_DANGER)
        }
    }
}

pub fn show_drive_card(
    ui: &mut Ui,
    drive: &DriveLink,
    status: &DriveStatus,
    online: bool,
    mut videos_only: bool,
    action: &mut SettingsAction,
) {
    card(ui, "GOOGLE DRIVE", |ui| {
        if drive.is_waiting() {
            form_row(ui, "Upload New Clips", |ui| {
                ui.label(RichText::new("Sign in to Google in your browser.").color(TEXT_PRIMARY));
                if secondary_button(ui, "Cancel").clicked() {
                    *action = SettingsAction::CancelDrive;
                }
            });
        } else if drive.connected {
            let signed_out = online && status.activity == DriveActivity::SignedOut;
            form_row(ui, "Account", |ui| {
                let known = drive.cloud.account().map(|a| a.email.as_str());
                let name = status.email.as_deref().or(known).unwrap_or("Connected");
                ui.label(RichText::new(name).color(TEXT_PRIMARY));
                if signed_out && drive.available && primary_button(ui, "Connect Again").clicked() {
                    *action = SettingsAction::ConnectDrive;
                }
                if secondary_button(ui, "Disconnect").clicked() {
                    *action = SettingsAction::DisconnectDrive;
                }
            });
            form_row(ui, "Uploads", |ui| {
                let (text, color) = state_text(online, status);
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            });
            if online && status.left > 0 {
                hint(ui, &format!("{} still to upload.", count_clips(status.left)));
            }
        } else if drive.available {
            form_row(ui, "Upload New Clips", |ui| {
                if primary_button(ui, "Connect Google Drive").clicked() {
                    *action = SettingsAction::ConnectDrive;
                }
            });
        }
        if !drive.available {
            hint(ui, "This copy of Metal TV can't connect to Google Drive.");
        } else if drive.connected {
            hint(ui, "Right-click a clip in the library to upload an older one, an export or a full recording.");
        } else {
            hint(ui, "Every new clip is uploaded in full quality to your own Google Drive. Only you can see it there.");
            hint(ui, "It's the original, so parts you've hidden and sound you've muted are still in it.");
        }
        if drive.connected {
            hint(ui, "If you disconnect, what's on Google Drive stays there.");
        }
        if drive.available && !drive.is_waiting() {
            let before = videos_only;
            toggle_row(ui, "Upload Only the Videos", &mut videos_only);
            if videos_only != before {
                *action = SettingsAction::DriveVideosOnly(videos_only);
            }
            hint(ui, "When off, a small picture and a details file (title, tags, note and edits) go along for the phone app.");
            hint(ui, "When on, the phone app won't know names, notes or which parts are hidden. Files already on Drive stay.");
        }
        if let Some(message) = &drive.message {
            ui.label(RichText::new(message).color(TEXT_SECONDARY));
        }
    });
}
