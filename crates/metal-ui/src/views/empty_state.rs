use crate::icons::{paint_icon, VectorIcon};
use crate::theme::{
    ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, BORDER_SUBTLE, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyStateAction {
    None,
    PickSource,
    OpenSettings,
}

pub fn show_empty_state(
    ui: &mut Ui,
    buffer_seconds: u32,
    clip_hotkey: &str,
) -> EmptyStateAction {
    let mut action = EmptyStateAction::None;

    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.16).max(24.0));

        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(36, 32))
            .show(ui, |ui| {
                ui.set_max_width(420.0);
                ui.vertical_centered(|ui| {
                    Frame::new()
                        .fill(BG_CONTROL)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            let (r, _) =
                                ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                            paint_icon(ui.painter(), r, VectorIcon::Filmstrip, TEXT_SECONDARY);
                        });

                    ui.add_space(14.0);
                    ui.label(
                        RichText::new("No clips yet")
                            .strong()
                            .size(22.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Launch any game to start the {buffer_seconds}-second replay buffer automatically, or pick a window or display manually."
                        ))
                        .size(13.0)
                        .color(TEXT_SECONDARY),
                    );
                    ui.add_space(16.0);

                    Frame::new()
                        .fill(BG_CANVAS)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Save last {buffer_seconds}s anytime with"
                                    ))
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                                );
                                Frame::new()
                                    .fill(BG_CONTROL)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(clip_hotkey)
                                                .strong()
                                                .size(12.0)
                                                .color(ACCENT_AMBER),
                                        );
                                    });
                            });
                        });

                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        let primary = egui::Button::new(
                            RichText::new("Pick Window / Display")
                                .strong()
                                .color(BG_CANVAS),
                        )
                        .fill(ACCENT_AMBER)
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(primary).clicked() {
                            action = EmptyStateAction::PickSource;
                        }

                        if ui
                            .button(RichText::new("Capture Settings").color(TEXT_PRIMARY))
                            .clicked()
                        {
                            action = EmptyStateAction::OpenSettings;
                        }
                    });
                });
            });
    });

    action
}
