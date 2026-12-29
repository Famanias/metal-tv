//! The Sharing page in Settings.

use crate::share::secrets::Secret;
use crate::theme::{STATUS_DANGER, TEXT_MUTED, TEXT_PRIMARY};
use crate::views::drive_card::count_clips;
use crate::views::settings::{card, text_field, SettingsAction, SettingsUiState};
use crate::widgets::{form_row, hint, secondary_button, segmented, toggle_row, CONTROL_H};
use metal_core::models::{DriveActivity, PostStatus};
use egui::{Align, Margin, RichText, TextEdit, Ui};
use metal_core::share::{ShareConfig, ShareService};

const FIELD_W: f32 = 380.0;

/// A field for a secret. What's saved is never loaded into it; typing replaces it.
fn secret_field(ui: &mut Ui, label: &str, saved: bool, draft: &mut Secret) -> bool {
    form_row(ui, label, |ui| {
        ui.scope(|ui| {
            let prompt = if saved { "Saved. Paste a new one to replace it" } else { "Paste it here" };
            let field = TextEdit::singleline(&mut draft.0)
                .password(true)
                .margin(Margin::symmetric(10, 6))
                .vertical_align(Align::Center)
                .hint_text(RichText::new(prompt).color(TEXT_MUTED));
            ui.add_sized([FIELD_W.min(ui.available_width() - 90.0), CONTROL_H], field);
        });
        saved && secondary_button(ui, "Remove").clicked()
    })
}

/// What the recorder is posting now, and what went wrong last.
fn show_posts(ui: &mut Ui, posts: Option<&PostStatus>) {
    let Some(posts) = posts else {
        hint(ui, "The recorder isn't running, so nothing is posted now.");
        return;
    };
    let text = match &posts.activity {
        // Not saved yet.
        DriveActivity::Off => return,
        DriveActivity::Uploading { title, percent, .. } => format!("Posting {title} ({percent}%)"),
        DriveActivity::Waiting { why } => format!("Waiting {}.", why.trim_end_matches('.')),
        _ => "Everything is posted.".into(),
    };
    form_row(ui, "Posts", |ui| {
        ui.add(egui::Label::new(RichText::new(text).color(TEXT_PRIMARY)).wrap());
    });
    if posts.left > 0 {
        hint(ui, &format!("{} still to post.", count_clips(posts.left)));
    }
    if let Some(problem) = &posts.problem {
        ui.label(RichText::new(format!("Last problem: {problem}")).size(12.0).color(STATUS_DANGER));
    }
}

pub fn show_share_card(
    ui: &mut Ui,
    share: &mut ShareConfig,
    state: &mut SettingsUiState,
    // `None` while the recorder isn't running.
    posts: Option<&PostStatus>,
    action: &mut SettingsAction,
) {
    card(ui, "SHARING", |ui| {
        let services = [
            (ShareService::Off, "Off"),
            (ShareService::Discord, "Discord"),
            (ShareService::S3, "S3 Storage"),
            (ShareService::Http, "Web Server"),
        ];
        let picked = form_row(ui, "Upload Shared Clips To", |ui| segmented(ui, &services, Some(share.service)));
        if let Some(service) = picked {
            share.service = service;
        }
        let saved = state.secret_saved;
        let draft = &mut state.secret_draft;
        let remove = match share.service {
            ShareService::Off => {
                hint(ui, "Clips aren't shared anywhere. Pick one to add an upload button when you share a clip.");
                false
            }
            ShareService::Discord => {
                let remove = secret_field(ui, "Webhook URL", saved, draft);
                hint(ui, "In Discord, open the channel's settings, then Integrations, Webhooks, Copy Webhook URL.");
                hint(ui, "Files can be up to 20 MB. Links work for members of that server.");
                toggle_row(ui, "Post New Clips by Themselves", &mut share.discord_new_clips);
                hint(
                    ui,
                    "When on, every new clip goes to this channel once your game closes, automatic clips too. \
                     Full recordings don't.",
                );
                hint(
                    ui,
                    "Until then you can still trim it, hide or mute parts of it, or delete it. Everyone in the \
                     channel can watch what's posted.",
                );
                if share.discord_new_clips {
                    show_posts(ui, posts);
                }
                remove
            }
            ShareService::S3 => {
                let s3 = &mut share.s3;
                for (label, value) in [
                    ("Endpoint", &mut s3.endpoint),
                    ("Region", &mut s3.region),
                    ("Bucket", &mut s3.bucket),
                    ("Folder (optional)", &mut s3.prefix),
                    ("Public Address (optional)", &mut s3.public_url),
                    ("Access Key ID", &mut s3.access_key_id),
                ] {
                    form_row(ui, label, |ui| text_field(ui, value, FIELD_W));
                }
                let remove = secret_field(ui, "Secret Access Key", saved, draft);
                hint(ui, "For Cloudflare R2 (region: auto), Backblaze B2, MinIO and AWS.");
                hint(ui, "Links use the public address. Without one, they stop working after 7 days.");
                remove
            }
            ShareService::Http => {
                form_row(ui, "Address", |ui| text_field(ui, &mut share.http_url, FIELD_W));
                let remove = secret_field(ui, "Token", saved, draft);
                hint(ui, "The clip is sent as a POST with the token. The server replies with the clip's link.");
                remove
            }
        };
        if remove {
            *action = SettingsAction::RemoveShareSecret;
        }
        if share.service != ShareService::Off {
            let when = if share.posts_new_clips() { "when it posts or you upload" } else { "when you upload" };
            hint(ui, &format!("Metal TV connects to it only {when}. The key is kept in Windows Credential Manager."));
        }
    });
}
