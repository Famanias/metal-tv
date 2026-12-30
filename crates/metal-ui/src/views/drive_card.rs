//! The Google Drive card on the Sharing page in Settings. It works straight away, without Save
//! Settings.

use crate::drive::DriveLink;
use crate::theme::{ACCENT_AMBER, BORDER_ACTIVE, STATUS_DANGER, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::settings::{card, SettingsAction};
use crate::widgets::{form_row, hint, primary_button, secondary_button, toggle_row};
use egui::{vec2, Color32, Rect, RichText, Sense, Ui};
use metal_core::config::AppConfig;
use metal_core::models::{DriveActivity, DriveStatus};

pub fn count_clips(n: u32) -> String {
    match n {
        1 => "1 clip".into(),
        n => format!("{n} clips"),
    }
}

const GB: u64 = 1024 * 1024 * 1024;
/// The recorder stops with 2 GB left, so the user hears about it a little earlier.
const LITTLE_LEFT: u64 = 3 * GB;

/// `9.8 GB` or `15 GB`, as Google writes it.
fn in_gb(bytes: u64) -> String {
    let gb = format!("{:.1}", bytes as f64 / GB as f64);
    format!("{} GB", gb.trim_end_matches(".0"))
}

/// How full the whole Google account is, once Google has said it.
fn storage_row(ui: &mut Ui, status: &DriveStatus) {
    let Some(used) = status.used_bytes else { return };
    let Some(limit) = status.limit_bytes else {
        form_row(ui, "Storage", |ui| ui.label(format!("{} used", in_gb(used))));
        return;
    };
    form_row(ui, "Storage", |ui| {
        ui.label(format!("{} of {} used", in_gb(used), in_gb(limit)));
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(200.0), 4.0), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, BORDER_ACTIVE);
        let part = (used as f64 / limit.max(1) as f64).min(1.0) as f32;
        let fill = Rect::from_min_size(rect.min, vec2((rect.width() * part).max(4.0), 4.0));
        ui.painter().rect_filled(fill, 0.0, TEXT_PRIMARY);
    });
    let left = limit.saturating_sub(used);
    if left < LITTLE_LEFT {
        let text = format!(
            "Google Drive is almost full: {} left, and uploads stop at 2 GB. Delete what you don't need from \
             Google Drive, Gmail or Google Photos, and empty the trash there.",
            in_gb(left)
        );
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(ACCENT_AMBER)).wrap());
    }
}

/// What the uploads are doing, for a connected account.
fn state_text(online: bool, status: &DriveStatus, favorites_only: bool) -> (String, Color32) {
    if !online {
        let text = "The recorder isn't running, so nothing is uploaded now.";
        return (text.into(), ACCENT_AMBER);
    }
    match &status.activity {
        DriveActivity::Off => ("Connecting…".into(), TEXT_SECONDARY),
        DriveActivity::Idle if favorites_only => ("All new favorites are uploaded.".into(), TEXT_PRIMARY),
        DriveActivity::Idle => ("Everything is uploaded.".into(), TEXT_PRIMARY),
        DriveActivity::Uploading { title, percent, .. } => {
            (format!("Uploading {title} ({percent}%)"), TEXT_PRIMARY)
        }
        DriveActivity::Downloading { title, percent } => {
            (format!("Downloading {title} from your phone ({percent}%)"), TEXT_PRIMARY)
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
    config: &AppConfig,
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
                let (text, color) = state_text(online, status, config.drive_favorites_only);
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            });
            if online && status.left > 0 {
                hint(ui, &format!("{} still to upload.", count_clips(status.left)));
            }
            storage_row(ui, status);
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
            let which = if config.drive_favorites_only { "Every new clip with a star" } else { "Every new clip" };
            hint(ui, &format!("{which} is uploaded in full quality to your own Google Drive. Only you can see it there."));
            hint(ui, "It's the original, so parts you've hidden and sound you've muted are still in it.");
        }
        if drive.connected {
            hint(ui, "If you disconnect, what's on Google Drive stays there.");
        }
        if drive.available && !drive.is_waiting() {
            let mut favorites_only = config.drive_favorites_only;
            toggle_row(ui, "Upload Favorites Only", &mut favorites_only);
            if favorites_only != config.drive_favorites_only {
                *action = SettingsAction::DriveFavoritesOnly(favorites_only);
            }
            hint(ui, "When on, a new clip uploads once you give it a star. Clips already on Drive stay there without one.");
            let mut videos_only = config.drive_videos_only;
            toggle_row(ui, "Upload Only the Videos", &mut videos_only);
            if videos_only != config.drive_videos_only {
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
