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

/// Deleting bypasses the Recycle Bin, so it always asks first.
pub fn show_delete_modal(ctx: &egui::Context, clip: &ClipMetadata) -> DeleteModalAction {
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
            RichText::new("The video file is removed from your PC. This can't be undone.")
                .color(TEXT_SECONDARY),
        );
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
