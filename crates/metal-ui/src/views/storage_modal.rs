use crate::icons::VectorIcon;
use crate::theme::{
    format_bytes, mono, BG_CONTROL, STATUS_DANGER, TEXT_SECONDARY,
};
use crate::widgets::{
    dialog_title, elide_middle, flush_left, form_row, hint, modal, primary_button, secondary_button, toggle, Button,
    ButtonKind,
};
use egui::RichText;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageModalAction {
    None,
    Close,
    EnforceCapNow,
    OpenFolder,
}

pub fn show_storage_modal(
    ctx: &egui::Context,
    clips_dir: &str,
    used_bytes: u64,
    capped_bytes: u64,
    protected_bytes: u64,
    clip_count: usize,
    cap_gb: &mut Option<u32>,
) -> StorageModalAction {
    let (mut action, dismissed) = modal(ctx, "storage_modal", 440.0, |ui| {
        let mut action = StorageModalAction::None;
        dialog_title(ui, "Storage");
        let noun = if clip_count == 1 { "clip" } else { "clips" };
        ui.label(
            RichText::new(format!("{clip_count} {noun}, {} used", format_bytes(used_bytes)))
                .color(TEXT_SECONDARY),
        );
        ui.label(
            RichText::new(elide_middle(clips_dir, 58))
                .font(mono(11.5))
                .color(TEXT_SECONDARY),
        )
        .on_hover_text(clips_dir);
        ui.add_space(10.0);

        form_row(ui, "Limit library size", |ui| {
            let mut enabled = cap_gb.is_some();
            if toggle(ui, &mut enabled, "Limit library size").changed() {
                *cap_gb = enabled.then_some(50);
            }
            if let Some(gb) = cap_gb.as_mut() {
                ui.add_space(6.0);
                // Plain text wouldn't show that it can be changed.
                ui.visuals_mut().widgets.inactive.weak_bg_fill = BG_CONTROL;
                ui.add(egui::DragValue::new(gb).range(1..=2000).suffix(" GB"));
            }
        });
        match cap_gb {
            Some(gb) => hint(
                ui,
                &format!("When Metal TV's own clips pass {gb} GB, the oldest are permanently deleted. Favorites and other videos in this folder are never touched."),
            ),
            None => hint(ui, "Clips are kept until you delete them."),
        }

        let limit = cap_gb.map(|gb| u64::from(gb) * 1024 * 1024 * 1024);
        let stuck = limit.is_some_and(|limit| protected_bytes > limit);
        if stuck {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Your favorites and newest clip use {}, more than the limit, so nothing is being deleted. Raise the limit or remove some favorites.",
                    format_bytes(protected_bytes)
                ))
                .color(STATUS_DANGER),
            );
        }

        ui.add_space(14.0);
        flush_left(ui, 12.0, |ui| {
            let open = Button::new(ButtonKind::Secondary, "Open Folder").icon(VectorIcon::Folder);
            if ui.add(open).clicked() {
                action = StorageModalAction::OpenFolder;
            }
            let over = limit.is_some_and(|limit| capped_bytes > limit);
            ui.add_enabled_ui(over && !stuck, |ui| {
                if secondary_button(ui, "Clean Up Now")
                    .on_disabled_hover_text(if stuck {
                        "Only favorites and the newest clip are left to delete"
                    } else {
                        "The library is within its limit"
                    })
                    .clicked()
                {
                    action = StorageModalAction::EnforceCapNow;
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "Done").clicked() {
                    action = StorageModalAction::Close;
                }
            });
        });
        action
    });
    if dismissed && action == StorageModalAction::None {
        action = StorageModalAction::Close;
    }
    action
}
