use crate::theme::{format_bytes, format_when, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::drive_card::count_clips;
use crate::widgets::{dialog_title, modal, secondary_button, Button, ButtonKind};
use egui::RichText;
use metal_core::models::ClipMetadata;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteModalAction {
    None,
    Cancel,
    Confirm,
}

/// Asks before deleting. `on_drive` is how many of the clips are on Google Drive, too.
pub fn show_delete_modal(ctx: &egui::Context, clips: &[ClipMetadata], on_drive: usize) -> DeleteModalAction {
    let count = count_clips(clips.len() as u32);
    let size = format_bytes(clips.iter().map(|c| c.size_bytes).sum());
    let (title, about, bin, button) = match clips {
        [clip] => {
            let when = format_when(clip.created_at, chrono::Local::now());
            let bin = "It goes to the Recycle Bin, so you can still get it back.";
            let title = "Delete this clip?".to_owned();
            (title, format!("{}    {when}    {size}", clip.game), bin, "Delete Clip")
        }
        _ => {
            let bin = "They go to the Recycle Bin, so you can still get them back.";
            (format!("Delete {count}?"), format!("{count}    {size}"), bin, "Delete Clips")
        }
    };
    let (mut action, dismissed) = modal(ctx, "delete_modal", 380.0, |ui| {
        let mut action = DeleteModalAction::None;
        dialog_title(ui, &title);
        ui.label(RichText::new(about).color(TEXT_PRIMARY));
        ui.label(RichText::new(bin).color(TEXT_SECONDARY));
        let drive = match on_drive {
            0 => None,
            1 if clips.len() == 1 => Some("The copy on Google Drive stays there.".to_owned()),
            1 => Some("One of them is also on Google Drive. That copy stays there.".to_owned()),
            n => Some(format!("{n} of them are also on Google Drive. Those copies stay there.")),
        };
        if let Some(drive) = drive {
            ui.label(RichText::new(drive).color(TEXT_SECONDARY));
        }
        ui.add_space(14.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(Button::new(ButtonKind::Danger, button))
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
