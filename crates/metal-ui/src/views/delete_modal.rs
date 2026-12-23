use crate::theme::{format_bytes, format_when, semibold, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::widgets::{modal, secondary_button, Button, ButtonKind};
use egui::RichText;
use metal_core::models::ClipMetadata;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteModalAction {
    None,
    Cancel,
    Confirm,
}

pub fn show_delete_modal(ctx: &egui::Context, clip: &ClipMetadata, on_drive: bool) -> DeleteModalAction {
    let (mut action, dismissed) = modal(ctx, "delete_modal", 380.0, |ui| {
        let mut action = DeleteModalAction::None;
        ui.label(
            RichText::new("Delete this clip?")
                .font(semibold(18.0))
                .color(TEXT_PRIMARY),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new(format!(
                "{} • {} • {}",
                clip.game,
                format_when(clip.created_at, chrono::Local::now()),
                format_bytes(clip.size_bytes)
            ))
            .color(TEXT_PRIMARY),
        );
        ui.label(
            RichText::new("It goes to the Recycle Bin, so you can still get it back.")
                .color(TEXT_SECONDARY),
        );
        if on_drive {
            ui.label(RichText::new("The copy on Google Drive stays there.").color(TEXT_SECONDARY));
        }
        ui.add_space(14.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(Button::new(ButtonKind::Danger, "Delete Clip"))
                .clicked()
            {
                action = DeleteModalAction::Confirm;
            }
            if secondary_button(ui, "Cancel").clicked() {
                action = DeleteModalAction::Cancel;
            }
        });
        action
    });
    if dismissed && action == DeleteModalAction::None {
        action = DeleteModalAction::Cancel;
    }
    action
}
