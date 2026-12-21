use crate::theme::{
    format_bytes, ACCENT_AMBER, BG_CANVAS, BG_SURFACE, BORDER_SUBTLE, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{CornerRadius, RichText, Stroke};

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
    clip_count: usize,
    cap_gb: &mut Option<u32>,
) -> StorageModalAction {
    let mut action = StorageModalAction::None;

    egui::Window::new("Storage Management")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([400.0, 220.0])
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(10)),
        )
        .show(ctx, |ui| {
            ui.label(
                RichText::new(format!("Folder: {clips_dir}"))
                    .size(12.0)
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{clip_count} clips • {} used",
                    format_bytes(used_bytes)
                ))
                .strong()
                .size(14.0)
                .color(TEXT_PRIMARY),
            );
            ui.add_space(12.0);

            ui.horizontal(|ui| {
                ui.label("Auto-evict oldest clips above:");
                let mut enabled = cap_gb.is_some();
                if ui.checkbox(&mut enabled, "").changed() {
                    *cap_gb = if enabled { Some(50) } else { None };
                }
                if let Some(gb) = cap_gb.as_mut() {
                    ui.add(egui::DragValue::new(gb).range(1..=2000).suffix(" GB"));
                }
            });

            ui.add_space(18.0);
            ui.horizontal(|ui| {
                let btn = egui::Button::new(
                    RichText::new("Clean Up Now").strong().color(BG_CANVAS),
                )
                .fill(ACCENT_AMBER);
                if ui.add(btn).clicked() {
                    action = StorageModalAction::EnforceCapNow;
                }
                if ui.button("Open Folder").clicked() {
                    action = StorageModalAction::OpenFolder;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        action = StorageModalAction::Close;
                    }
                });
            });
        });

    action
}
