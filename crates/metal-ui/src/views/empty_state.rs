use crate::icons::{paint_icon, VectorIcon};
use crate::theme::{
    format_buffer_length, semibold, BG_CONTROL, BORDER_SUBTLE, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::widgets::{hotkey_strip, panel_frame, Button, ButtonKind};
use egui::{Margin, RichText, Sense, Stroke, StrokeKind, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyStateAction {
    None,
    PickSource,
    OpenSettings,
}

const CONTENT_W: f32 = 380.0;

pub fn show_empty_state(
    ui: &mut Ui,
    buffer_seconds: u32,
    clip_hotkey: &str,
) -> EmptyStateAction {
    let mut action = EmptyStateAction::None;
    let length = format_buffer_length(buffer_seconds);

    ui.vertical_centered(|ui| {
        ui.add_space(((ui.available_height() - 360.0) * 0.42).max(16.0));
        panel_frame().inner_margin(Margin::same(32)).show(ui, |ui| {
            ui.set_width(CONTENT_W.min((ui.available_width() - 64.0).max(240.0)));
            ui.spacing_mut().item_spacing.y = 0.0;

            let (tile, _) = ui.allocate_exact_size(egui::vec2(64.0, 64.0), Sense::hover());
            ui.painter().rect(
                tile,
                10.0,
                BG_CONTROL,
                Stroke::new(1.0_f32, BORDER_SUBTLE),
                StrokeKind::Inside,
            );
            paint_icon(ui.painter(), tile.shrink(17.0), VectorIcon::Filmstrip, TEXT_SECONDARY);

            ui.add_space(18.0);
            ui.label(RichText::new("No clips yet").font(semibold(22.0)).color(TEXT_PRIMARY));
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "Launch any game to start the {length} replay buffer automatically, or pick a window or display manually."
                ))
                .size(13.5)
                .line_height(Some(20.0))
                .color(TEXT_SECONDARY),
            );
            ui.add_space(18.0);

            let strip = format!("Save the last {buffer_seconds}s anytime with");
            if !clip_hotkey.is_empty() {
                hotkey_strip(ui, &strip, clip_hotkey);
            }

            ui.add_space(22.0);
            let pick = Button::new(ButtonKind::Primary, "Pick Window / Display").height(34.0);
            let settings = Button::new(ButtonKind::Secondary, "Capture Settings").height(34.0);
            let gap = 10.0;
            let row_w = pick.natural_width(ui) + gap + settings.natural_width(ui);
            ui.allocate_ui_with_layout(
                egui::vec2(row_w, 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    if ui.add(pick).clicked() {
                        action = EmptyStateAction::PickSource;
                    }
                    if ui.add(settings).clicked() {
                        action = EmptyStateAction::OpenSettings;
                    }
                },
            );
        });
    });

    action
}
