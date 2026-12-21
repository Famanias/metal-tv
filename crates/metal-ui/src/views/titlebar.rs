use crate::icons::{icon_button, paint_brand_mark, paint_icon, paint_status_dot, VectorIcon};
use crate::theme::{
    ACCENT_AMBER, BG_CONTROL, BG_TITLEBAR, BORDER_SUBTLE, STATUS_DANGER, STATUS_LIVE, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use metal_core::brand::APP_NAME;
use metal_core::models::{CaptureState, CaptureStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitlebarAction {
    None,
    BackToLibrary,
    OpenSettings,
    Minimize,
    ToggleMaximize,
    Close,
}

pub fn format_status_pill(
    status: &CaptureStatus,
    daemon_online: bool,
    clip_hotkey: &str,
) -> (egui::Color32, String) {
    if !daemon_online {
        return (TEXT_MUTED, "Daemon Offline • Local Library".to_string());
    }

    if !status.clip_hotkey_ok {
        return (
            STATUS_DANGER,
            format!("Hotkey {clip_hotkey} conflict"),
        );
    }

    if let Some(err) = status.clip_hotkey_error.as_deref() {
        if !err.is_empty() {
            return (
                STATUS_DANGER,
                format!("Hotkey {clip_hotkey} conflict"),
            );
        }
    }

    if let Some(err) = status.last_error.as_deref() {
        let lower = err.to_ascii_lowercase();
        if lower.contains("hotkey") || lower.contains("conflict") || lower.contains("registerhotkey")
        {
            return (
                STATUS_DANGER,
                format!("Hotkey {clip_hotkey} conflict"),
            );
        }
    }

    match status.state {
        CaptureState::Buffering => {
            let source = status
                .active_source_label
                .as_deref()
                .or(status.active_game.as_deref())
                .unwrap_or("Desktop");
            (
                STATUS_LIVE,
                format!(
                    "Replay Active • {clip_hotkey} • {source} ({}s RAM)",
                    status.buffer_seconds
                ),
            )
        }
        CaptureState::Recording => (
            STATUS_DANGER,
            format!(
                "Recording • {:02}:{:02}",
                status.recording_elapsed_secs / 60,
                status.recording_elapsed_secs % 60
            ),
        ),
        CaptureState::Error => {
            let msg = status.last_error.as_deref().unwrap_or("Capture Error");
            (STATUS_DANGER, msg.to_string())
        }
        CaptureState::Idle => (
            ACCENT_AMBER,
            format!(
                "Replay Ready • {clip_hotkey} ({}s RAM)",
                status.buffer_seconds
            ),
        ),
    }
}

pub fn show_titlebar(
    ui: &mut Ui,
    ctx: &egui::Context,
    status: &CaptureStatus,
    daemon_online: bool,
    clip_hotkey: &str,
    back_label: Option<&str>,
    page_subtitle: Option<&str>,
) -> TitlebarAction {
    let mut action = TitlebarAction::None;

    let frame = Frame::new()
        .fill(BG_TITLEBAR)
        .inner_margin(Margin::symmetric(14, 10))
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE));

    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_height(28.0);

            if let Some(label) = back_label {
                let back_resp = Frame::new()
                    .fill(BG_CONTROL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_r, _) =
                                ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                            paint_icon(ui.painter(), icon_r, VectorIcon::BackArrow, TEXT_PRIMARY);
                            ui.label(RichText::new(label).size(12.5).color(TEXT_PRIMARY));
                        });
                    })
                    .response
                    .interact(egui::Sense::click());
                if back_resp.clicked() {
                    action = TitlebarAction::BackToLibrary;
                }

                ui.separator();
                if let Some(sub) = page_subtitle {
                    ui.label(
                        RichText::new(sub)
                            .strong()
                            .size(14.0)
                            .color(TEXT_PRIMARY),
                    );
                }
            } else {
                let _ = paint_brand_mark(ui, 22.0);
                ui.label(
                    RichText::new(APP_NAME.to_uppercase())
                        .strong()
                        .size(14.0)
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(10.0);

                let (dot_color, pill_text) = format_status_pill(status, daemon_online, clip_hotkey);

                Frame::new()
                    .fill(BG_CONTROL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            paint_status_dot(ui, dot_color, 4.0);
                            ui.label(RichText::new(pill_text).size(12.0).color(TEXT_SECONDARY));
                        });
                    });
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, VectorIcon::Close, 26.0, false, "Close").clicked() {
                    action = TitlebarAction::Close;
                }
                if icon_button(ui, VectorIcon::Maximize, 26.0, false, "Maximize").clicked() {
                    action = TitlebarAction::ToggleMaximize;
                }
                if icon_button(ui, VectorIcon::Minimize, 26.0, false, "Minimize").clicked() {
                    action = TitlebarAction::Minimize;
                }
                ui.add_space(6.0);
                if icon_button(ui, VectorIcon::SettingsGear, 26.0, false, "Settings").clicked() {
                    action = TitlebarAction::OpenSettings;
                }

                // Only the empty spacer between left items and right controls drags the window
                let drag_w = ui.available_width().max(0.0);
                if drag_w > 4.0 {
                    let (_, drag_resp) =
                        ui.allocate_exact_size(egui::vec2(drag_w, 28.0), egui::Sense::drag());
                    if drag_resp.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                }
            });
        });
    });

    action
}
