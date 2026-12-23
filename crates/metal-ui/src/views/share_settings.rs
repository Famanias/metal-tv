//! The Sharing page in Settings.

use crate::share::secrets::Secret;
use crate::theme::{mono, BG_CONTROL, TEXT_MUTED};
use crate::views::settings::{card, text_field, SettingsAction, SettingsUiState};
use crate::widgets::{form_row, hint, secondary_button, segmented, CONTROL_H};
use egui::{Align, Margin, RichText, TextEdit, Ui};
use metal_core::share::{ShareConfig, ShareService};

const FIELD_W: f32 = 420.0;

/// A field for a secret. What's saved is never loaded into it; typing replaces it.
fn secret_field(ui: &mut Ui, label: &str, saved: bool, draft: &mut Secret) -> bool {
    form_row(ui, label, |ui| {
        ui.scope(|ui| {
            ui.visuals_mut().extreme_bg_color = BG_CONTROL;
            let prompt = if saved { "Saved. Paste a new one to replace it" } else { "Paste it here" };
            let field = TextEdit::singleline(&mut draft.0)
                .password(true)
                .font(mono(12.0))
                .margin(Margin::symmetric(10, 6))
                .vertical_align(Align::Center)
                .hint_text(RichText::new(prompt).color(TEXT_MUTED));
            ui.add_sized([FIELD_W, CONTROL_H], field);
        });
        saved && secondary_button(ui, "Remove").clicked()
    })
}

pub fn show_share_card(
    ui: &mut Ui,
    share: &mut ShareConfig,
    state: &mut SettingsUiState,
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
                hint(ui, "Clips aren't shared anywhere. Pick one to add an upload button to Prep & Share.");
                false
            }
            ShareService::Discord => {
                let remove = secret_field(ui, "Webhook URL", saved, draft);
                hint(ui, "In Discord, open the channel's settings, then Integrations, Webhooks, Copy Webhook URL.");
                hint(ui, "Files can be up to 20 MB. Links work for members of that server.");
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
            hint(ui, "Metal TV connects to it only when you upload. The key is kept in Windows Credential Manager.");
        }
    });
}
