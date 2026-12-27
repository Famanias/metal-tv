use crate::icons::{ghost_icon_button, icon_button, paint_brand_mark, paint_icon, VectorIcon};
use crate::theme::{
    mono, semibold, ACCENT_AMBER, BG_HOVER, BG_TITLEBAR, BORDER_ACTIVE, STATUS_DANGER, STATUS_LIVE,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::settings::target_menu;
use crate::widgets::{fit_text, paint_text_left, status_pill, Button, ButtonKind};
use egui::{popup_below_widget, Frame, Margin, PopupCloseBehavior, RichText, ScrollArea, Stroke, TextWrapMode, Ui};
use metal_core::brand::APP_NAME;
use metal_core::models::{CaptureSource, CaptureState, CaptureStatus, CaptureTargets, WebcamStatus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TitlebarAction {
    None,
    /// The capture menu was opened, so the list of windows has to be up to date.
    RefreshTargets,
    Capture(CaptureSource),
    BackToLibrary,
    OpenSettings,
    DeleteClip,
    Minimize,
    ToggleMaximize,
    Close,
}

pub fn format_status_pill(
    status: &CaptureStatus,
    daemon_online: bool,
    clip_hotkey: &str,
) -> (egui::Color32, String) {
    let clip_hotkey = if clip_hotkey.is_empty() { "No hotkey" } else { clip_hotkey };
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
            if !status.daemon_elevated {
                if let Some(app) = status.elevated_target.as_deref() {
                    return (
                        ACCENT_AMBER,
                        format!("Hotkeys Blocked • {app} (Admin)"),
                    );
                }
            }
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
        CaptureState::Idle => {
            if !status.daemon_elevated {
                if let Some(app) = status.elevated_target.as_deref() {
                    return (
                        ACCENT_AMBER,
                        format!("Hotkeys Blocked • {app} (Admin)"),
                    );
                }
            }
            if let Some(waiting) = status.waiting_for.as_deref() {
                (ACCENT_AMBER, format!("Waiting for {waiting}"))
            } else {
                (
                    ACCENT_AMBER,
                    format!(
                        "Replay Ready • {clip_hotkey} ({}s RAM)",
                        status.buffer_seconds
                    ),
                )
            }
        }
    }
}

const CAPTURE_MENU_W: f32 = 380.0;
const WEBCAM_ON: &str = "Webcam is on";

/// What the titlebar shows to the left of its drag area.
pub enum TitlebarPage<'a> {
    Library,
    Clip { game: &'a str, meta: &'a str },
    Settings,
}

#[allow(clippy::too_many_arguments)]
pub fn show_titlebar(
    ui: &mut Ui,
    ctx: &egui::Context,
    status: &CaptureStatus,
    daemon_online: bool,
    clip_hotkey: &str,
    source: &CaptureSource,
    targets: &CaptureTargets,
    page: TitlebarPage<'_>,
) -> TitlebarAction {
    let mut action = TitlebarAction::None;
    // Gear, optional trash, window controls and a little room to drag.
    let webcam_on = daemon_online && status.webcam == WebcamStatus::On;
    let reserved_right = if webcam_on { 256.0 } else { 230.0 };

    Frame::new()
        .fill(BG_TITLEBAR)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(28.0);

                if matches!(page, TitlebarPage::Library) {
                    paint_brand_mark(ui, 26.0);
                    ui.label(
                        RichText::new(APP_NAME.to_uppercase())
                            .font(semibold(14.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(8.0);
                } else {
                    let back = Button::new(ButtonKind::Secondary, "Library")
                        .icon(VectorIcon::BackArrow)
                        .height(28.0);
                    if ui.add(back).clicked() {
                        action = TitlebarAction::BackToLibrary;
                    }
                    ui.add_space(4.0);
                }

                let room = |ui: &Ui| (ui.available_width() - reserved_right).max(0.0);
                match page {
                    TitlebarPage::Clip { game, meta } => {
                        let avail = room(ui);
                        let game_w = (avail * 0.6).max(60.0).min(avail);
                        if game_w > 0.0 {
                            let g = fit_text(ui, game, semibold(15.0), TEXT_PRIMARY, game_w);
                            let (r, _) = ui.allocate_exact_size(
                                egui::vec2(g.size().x + 6.0, 28.0),
                                egui::Sense::hover(),
                            );
                            paint_text_left(ui, g, r.left(), r.center().y);
                        }
                        let meta_w = room(ui);
                        if meta_w >= 40.0 {
                            let g = fit_text(ui, meta, mono(11.5), TEXT_SECONDARY, meta_w);
                            let (r, _) = ui.allocate_exact_size(
                                egui::vec2(g.size().x, 28.0),
                                egui::Sense::hover(),
                            );
                            paint_text_left(ui, g, r.left(), r.center().y + 1.0);
                        }
                    }
                    TitlebarPage::Settings | TitlebarPage::Library => {
                        if matches!(page, TitlebarPage::Settings) {
                            ui.label(
                                RichText::new("Settings")
                                    .font(semibold(15.0))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(8.0);
                        }
                        let (color, text) = format_status_pill(status, daemon_online, clip_hotkey);
                        let max_w = room(ui).max(70.0);
                        let pill = status_pill(ui, color, &text, max_w, true);
                        let menu = ui.make_persistent_id("capture_menu");
                        if pill.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(menu));
                            if ui.memory(|m| m.is_popup_open(menu)) {
                                action = TitlebarAction::RefreshTargets;
                            }
                        }
                        let close = PopupCloseBehavior::CloseOnClick;
                        popup_below_widget(ui, menu, &pill, close, |ui| {
                            let menu_w = CAPTURE_MENU_W
                                .min((ctx.screen_rect().width() - 32.0).max(200.0));
                            ui.set_width(menu_w);
                            ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                            let mut picked = source.clone();
                            ScrollArea::vertical().max_height(500.0).show(ui, |ui| {
                                target_menu(ui, &mut picked, targets);
                            });
                            if picked != *source {
                                action = TitlebarAction::Capture(picked);
                            }
                        });
                        if !ui.memory(|m| m.is_popup_open(menu)) {
                            let tip = if daemon_online && !status.daemon_elevated {
                                if let Some(app) = status.elevated_target.as_deref() {
                                    format!(
                                        "Windows blocks hotkeys while {app} runs as Administrator. \
                                         Click to change source, or restart Metal TV as Administrator."
                                    )
                                } else {
                                    "Choose what to capture".to_string()
                                }
                            } else {
                                "Choose what to capture".to_string()
                            };
                            pill.on_hover_text(tip);
                        }
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = ghost_icon_button(
                        ui,
                        VectorIcon::Close,
                        26.0,
                        TEXT_SECONDARY,
                        egui::Color32::from_rgb(0xB4, 0x2B, 0x2B),
                        "Quit",
                    );
                    if close.clicked() {
                        action = TitlebarAction::Close;
                    }
                    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    let (icon, tip) = if maximized {
                        (VectorIcon::Restore, "Restore")
                    } else {
                        (VectorIcon::Maximize, "Maximize")
                    };
                    if ghost_icon_button(ui, icon, 26.0, TEXT_SECONDARY, BG_HOVER, tip).clicked() {
                        action = TitlebarAction::ToggleMaximize;
                    }
                    let min = ghost_icon_button(
                        ui,
                        VectorIcon::Minimize,
                        26.0,
                        TEXT_SECONDARY,
                        BG_HOVER,
                        "Minimize",
                    );
                    if min.clicked() {
                        action = TitlebarAction::Minimize;
                    }
                    let divider_x = min.rect.left() - 7.0;
                    ui.painter().vline(
                        divider_x,
                        min.rect.shrink(4.0).y_range(),
                        Stroke::new(1.0_f32, BORDER_ACTIVE),
                    );
                    ui.add_space(6.0);
                    let on_settings = matches!(page, TitlebarPage::Settings);
                    if icon_button(ui, VectorIcon::SettingsGear, 28.0, on_settings, "Settings")
                        .clicked()
                    {
                        action = TitlebarAction::OpenSettings;
                    }
                    if matches!(page, TitlebarPage::Clip { .. })
                        && icon_button(ui, VectorIcon::Trash, 28.0, false, "Delete clip").clicked()
                    {
                        action = TitlebarAction::DeleteClip;
                    }

                    // Only the empty space between left and right items moves the window.
                    let drag_w = ui.available_width().max(0.0);
                    if drag_w > 4.0 {
                        let (area, drag) = ui.allocate_exact_size(
                            egui::vec2(drag_w, 28.0),
                            egui::Sense::click_and_drag(),
                        );
                        if drag.double_clicked() {
                            action = TitlebarAction::ToggleMaximize;
                        } else if drag.drag_started() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        if webcam_on {
                            // On top of the drag area, which still gets clicks and drags here.
                            let rect = egui::Rect::from_center_size(
                                area.right_center() - egui::vec2(11.0, 0.0),
                                egui::vec2(18.0, 18.0),
                            );
                            let icon = ui.interact(rect, ui.id().with("webcam"), egui::Sense::hover());
                            icon.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Label, true, WEBCAM_ON)
                            });
                            paint_icon(ui.painter(), rect, VectorIcon::Webcam, TEXT_PRIMARY);
                            icon.on_hover_text(WEBCAM_ON);
                        }
                    }
                });
            });
        });

    action
}
