use crate::icons::{paint_brand_mark, paint_status_dot};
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

pub fn show_titlebar(
    ui: &mut Ui,
    ctx: &egui::Context,
    status: &CaptureStatus,
    daemon_online: bool,
    back_label: Option<&str>,
    page_subtitle: Option<&str>,
) -> TitlebarAction {
    let mut action = TitlebarAction::None;

    let frame = Frame::new()
        .fill(BG_TITLEBAR)
        .inner_margin(Margin::symmetric(14, 10))
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE));

    let resp = frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_height(28.0);

            if let Some(label) = back_label {
                if ui
                    .button(RichText::new(format!("← {label}")).color(TEXT_PRIMARY))
                    .clicked()
                {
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

                // Live status pill
                let (dot_color, pill_text) = if !daemon_online {
                    (TEXT_MUTED, "Daemon Offline • Local Library".to_string())
                } else {
                    match status.state {
                        CaptureState::Buffering => {
                            let game = status
                                .active_game
                                .as_deref()
                                .unwrap_or("Desktop");
                            (
                                STATUS_LIVE,
                                format!("Replay Active • {game} ({}s RAM)", status.buffer_seconds),
                            )
                        }
                        CaptureState::Recording => (
                            STATUS_DANGER,
                            format!("Recording • {:02}:{:02}", status.recording_elapsed_secs / 60, status.recording_elapsed_secs % 60),
                        ),
                        CaptureState::Error => (STATUS_DANGER, "Capture Error".to_string()),
                        CaptureState::Idle => (
                            ACCENT_AMBER,
                            format!("Waiting for game • Replay Ready ({}s RAM)", status.buffer_seconds),
                        ),
                    }
                };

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

            // Right-aligned window controls
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(RichText::new("✕").size(13.0).color(TEXT_SECONDARY))
                    .clicked()
                {
                    action = TitlebarAction::Close;
                }
                if ui
                    .button(RichText::new("□").size(13.0).color(TEXT_SECONDARY))
                    .clicked()
                {
                    action = TitlebarAction::ToggleMaximize;
                }
                if ui
                    .button(RichText::new("—").size(13.0).color(TEXT_SECONDARY))
                    .clicked()
                {
                    action = TitlebarAction::Minimize;
                }
                ui.add_space(6.0);
                if ui
                    .button(RichText::new("⚙").size(14.0).color(TEXT_PRIMARY))
                    .on_hover_text("Settings")
                    .clicked()
                {
                    action = TitlebarAction::OpenSettings;
                }
            });
        });
    });

    // Drag window from titlebar background
    if resp.response.interact(egui::Sense::drag()).dragged() {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }

    action
}
