use crate::icons::{ghost_icon_button, paint_brand_mark, paint_icon, VectorIcon};
use crate::theme::{
    format_buffer_length, ACCENT_AMBER, BG_CANVAS, BG_HOVER, STATUS_DANGER, STATUS_LIVE, TEXT_MUTED,
    TEXT_ON_PICTURE, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::full_screen::other_clip_buttons;
use crate::views::library::{search_box, ClipTypeFilter, LibraryFilterState, SEARCH_FIELD};
use crate::views::settings::target_menu;
use crate::widgets::{fit_text, paint_fade, paint_focus, paint_text_left, status_pill, Button, ButtonKind};
use egui::{
    popup_above_or_below_widget, vec2, AboveOrBelow, Align, Color32, FontId, Key, Layout, Modifiers,
    PopupCloseBehavior, Rect, ScrollArea, Sense, TextWrapMode, Ui, UiBuilder, WidgetInfo, WidgetType,
};
use metal_core::models::{CaptureSource, CaptureState, CaptureStatus, CaptureTargets, WebcamStatus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TitlebarAction {
    None,
    /// The capture menu was opened, so the list of windows has to be up to date.
    RefreshTargets,
    Capture(CaptureSource),
    StartRecorder,
    BackToLibrary,
    /// The clip before (-1) or after (1) the open one.
    OtherClip(isize),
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
    let clip_hotkey = if clip_hotkey.is_empty() { "No hotkey" } else { clip_hotkey };
    if !daemon_online {
        return (TEXT_MUTED, "Recorder is offline".to_string());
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

/// What the recorder is doing, for the status over the library: what matters first, the rest after
/// ` • `.
pub fn status_line(status: &CaptureStatus, daemon_online: bool, clip_hotkey: &str) -> (Color32, String) {
    if !daemon_online {
        return (TEXT_MUTED, "Recorder is offline • Nothing is being recorded".into());
    }
    let (color, text) = format_status_pill(status, daemon_online, clip_hotkey);
    // Anything out of the ordinary is said the way it is everywhere else.
    let fine = matches!(color, STATUS_LIVE) || text.starts_with("Replay Ready");
    if !fine {
        return (color, text);
    }
    let keeps = format_buffer_length(status.buffer_seconds);
    let saves = match clip_hotkey {
        "" => "No hotkey".to_owned(),
        key => format!("{key} saves the {keeps}"),
    };
    if status.state == CaptureState::Idle {
        return (STATUS_LIVE, format!("Ready • Open a game and it starts by itself • {saves}"));
    }
    let source = status.active_source_label.as_deref().or(status.active_game.as_deref());
    let source = source.unwrap_or("Desktop").trim_start_matches("Auto • ");
    (color, format!("Replay on • {source} • {saves}"))
}

const CAPTURE_MENU_W: f32 = 380.0;
pub const START_RECORDER: &str = "Start Recorder";
const WEBCAM_ON: &str = "Webcam is on";

/// What the recorder is doing, and what it could capture.
#[derive(Clone, Copy)]
pub struct Recorder<'a> {
    pub status: &'a CaptureStatus,
    pub online: bool,
    pub clip_hotkey: &'a str,
    pub source: &'a CaptureSource,
    pub targets: &'a CaptureTargets,
}

/// The recorder's status, which opens the menu of what to capture.
pub fn show_status(ui: &mut Ui, recorder: Recorder, max_width: f32, menu_side: AboveOrBelow) -> TitlebarAction {
    let Recorder { status, online: daemon_online, clip_hotkey, source, targets } = recorder;
    let mut action = TitlebarAction::None;
    let (color, text) = status_line(status, daemon_online, clip_hotkey);
    let pill = status_pill(ui, color, &text, max_width, true);
    let menu = egui::Id::new("capture_menu");
    if pill.clicked() {
        ui.memory_mut(|m| m.toggle_popup(menu));
        if ui.memory(|m| m.is_popup_open(menu)) {
            action = TitlebarAction::RefreshTargets;
        }
    }
    let close = PopupCloseBehavior::CloseOnClick;
    let screen = ui.ctx().screen_rect();
    popup_above_or_below_widget(ui, menu, &pill, menu_side, close, |ui| {
        ui.set_width(CAPTURE_MENU_W.min((screen.width() - 48.0).max(200.0)));
        ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
        if !daemon_online {
            let start = Button::new(ButtonKind::Primary, START_RECORDER).width(ui.available_width());
            if ui.add(start).clicked() {
                action = TitlebarAction::StartRecorder;
            }
            ui.add_space(4.0);
        }
        let mut picked = source.clone();
        ScrollArea::vertical().max_height((screen.height() - 160.0).min(500.0)).show(ui, |ui| {
            target_menu(ui, &mut picked, targets);
        });
        if picked != *source {
            action = TitlebarAction::Capture(picked);
        }
    });
    if !ui.memory(|m| m.is_popup_open(menu)) {
        let blocked = status.elevated_target.as_deref();
        let tip = match blocked.filter(|_| daemon_online && !status.daemon_elevated) {
            Some(app) => format!(
                "Windows blocks hotkeys while {app} runs as Administrator. \
                 Click to change source, or restart Metal TV as Administrator."
            ),
            None if !daemon_online => "Start the recorder, or choose what to capture".to_string(),
            None => "Choose what to capture".to_string(),
        };
        pill.on_hover_text(tip);
    }
    action
}

/// What the title bar shows to the left of its drag area.
pub enum TitlebarPage<'a> {
    /// Before there are any clips, so there's nothing to filter or search.
    Empty,
    Library(&'a mut LibraryFilterState),
    /// Whether there's a clip before and after this one.
    Clip { ends: (bool, bool) },
    Settings,
}

pub const TITLEBAR_H: f32 = 48.0;

/// One of the words that pick what the library shows.
fn tab(ui: &mut Ui, label: &str, active: bool, quiet: Color32) -> bool {
    let g = fit_text(ui, label, FontId::proportional(14.0), TEXT_PRIMARY, f32::INFINITY);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 18.0, 28.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, active, label));
    let color = if active || resp.hovered() || resp.has_focus() { TEXT_PRIMARY } else { quiet };
    let g = fit_text(ui, label, FontId::proportional(14.0), color, f32::INFINITY);
    paint_text_left(ui, g, rect.left() + 9.0, rect.center().y);
    if active {
        let y = rect.bottom() - 2.0;
        let line = Rect::from_min_max(egui::pos2(rect.left() + 9.0, y), rect.max - vec2(9.0, 0.0));
        ui.painter().rect_filled(line, 0.0, TEXT_PRIMARY);
    }
    paint_focus(ui, &resp, rect);
    resp.clicked()
}

/// The search field, or the icon that opens it.
fn search(ui: &mut Ui, filter: &mut LibraryFilterState, color: Color32) {
    let dialog = ui.memory(|m| m.top_modal_layer().is_some());
    if !dialog && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
        filter.searching = true;
        ui.memory_mut(|m| m.request_focus(egui::Id::new(SEARCH_FIELD)));
    }
    if !filter.searching && filter.search_query.is_empty() {
        if ghost_icon_button(ui, VectorIcon::Search, 28.0, color, BG_HOVER, "Search").clicked() {
            filter.searching = true;
            ui.memory_mut(|m| m.request_focus(egui::Id::new(SEARCH_FIELD)));
        }
        return;
    }
    let field = search_box(ui, &mut filter.search_query, (ui.available_width() - 40.0).clamp(120.0, 260.0));
    if field.lost_focus() {
        filter.searching = false;
        // Taken, so it doesn't also clear the selection.
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            filter.search_query.clear();
        }
    }
}

/// The line over the top of every screen.
pub fn show_titlebar(
    ui: &mut Ui,
    ctx: &egui::Context,
    recorder: Recorder,
    page: TitlebarPage<'_>,
) -> TitlebarAction {
    let mut action = TitlebarAction::None;
    let webcam_on = recorder.online && recorder.status.webcam == WebcamStatus::On;
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), TITLEBAR_H), Sense::hover());
    let dark = match &page {
        TitlebarPage::Library(filter) => filter.bar_shade,
        TitlebarPage::Clip { .. } | TitlebarPage::Empty | TitlebarPage::Settings => 1.0,
    };
    let on_picture = dark < 1.0;
    ui.painter().rect_filled(bar, 0.0, BG_CANVAS.gamma_multiply(dark));
    if on_picture {
        // White lines have to be seen on a white sky, too.
        let shade = bar.with_max_y(bar.bottom() + 36.0);
        let painter = ui.painter().with_clip_rect(shade);
        paint_fade(&painter, shade, Color32::from_black_alpha(200), Color32::TRANSPARENT, false);
    }
    let quiet = if on_picture { TEXT_ON_PICTURE } else { TEXT_SECONDARY };
    let inner = bar.shrink2(vec2(14.0, 10.0));
    let mut bar_ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    let ui = &mut bar_ui;

    let mut filter = None;
    let on_settings = matches!(page, TitlebarPage::Settings);
    match page {
        TitlebarPage::Empty | TitlebarPage::Library(_) => {
            // In line with the pictures below.
            ui.add_space(if bar.width() < 1000.0 { 0.0 } else { 16.0 });
            paint_brand_mark(ui, 26.0);
            ui.add_space(4.0);
        }
        TitlebarPage::Clip { .. } | TitlebarPage::Settings => {
            let back = Button::new(ButtonKind::Secondary, "Clips").icon(VectorIcon::BackArrow).height(28.0);
            if ui.add(back).clicked() {
                action = TitlebarAction::BackToLibrary;
            }
            if let TitlebarPage::Clip { ends } = page {
                if let Some(by) = other_clip_buttons(ui, 28.0, ends) {
                    action = TitlebarAction::OtherClip(by);
                }
            }
        }
    }
    if let TitlebarPage::Library(state) = page {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (kind, label) in [
            (ClipTypeFilter::All, "All"),
            (ClipTypeFilter::Clips, "Clips"),
            (ClipTypeFilter::Sessions, "Sessions"),
            (ClipTypeFilter::Exports, "Exports"),
        ] {
            if tab(ui, label, state.clip_type == kind, quiet) {
                state.clip_type = kind;
            }
        }
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(8.0);
        // The rest is for the search, the buttons, and a bit of empty bar to move the window by.
        let searching = state.searching || !state.search_query.is_empty();
        let others = if searching { 480.0 } else { 260.0 };
        let room = ui.available_width() - others;
        if room > 60.0 {
            action = show_status(ui, recorder, room, AboveOrBelow::Below);
        }
        filter = Some(state);
    }

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let red = Color32::from_rgb(0xB4, 0x2B, 0x2B);
        if ghost_icon_button(ui, VectorIcon::Close, 26.0, quiet, red, "Close").clicked() {
            action = TitlebarAction::Close;
        }
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let (icon, tip) = if maximized {
            (VectorIcon::Restore, "Restore")
        } else {
            (VectorIcon::Maximize, "Maximize")
        };
        if ghost_icon_button(ui, icon, 26.0, quiet, BG_HOVER, tip).clicked() {
            action = TitlebarAction::ToggleMaximize;
        }
        if ghost_icon_button(ui, VectorIcon::Minimize, 26.0, quiet, BG_HOVER, "Minimize").clicked() {
            action = TitlebarAction::Minimize;
        }
        // Space keeps the window's own buttons apart from ours.
        ui.add_space(6.0);
        let gear = if on_settings { TEXT_PRIMARY } else { quiet };
        if ghost_icon_button(ui, VectorIcon::SettingsGear, 28.0, gear, BG_HOVER, "Settings").clicked() {
            action = TitlebarAction::OpenSettings;
        }
        if let Some(filter) = filter {
            search(ui, filter, quiet);
        }

        // Only the empty space between left and right items moves the window.
        let drag_w = ui.available_width().max(0.0);
        if drag_w > 4.0 {
            let (area, drag) = ui.allocate_exact_size(vec2(drag_w, 28.0), Sense::click_and_drag());
            if drag.double_clicked() {
                action = TitlebarAction::ToggleMaximize;
            } else if drag.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if webcam_on {
                // On top of the drag area, which still gets clicks and drags here.
                let rect = Rect::from_center_size(area.right_center() - vec2(11.0, 0.0), vec2(18.0, 18.0));
                let icon = ui.interact(rect, ui.id().with("webcam"), Sense::hover());
                icon.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, WEBCAM_ON));
                paint_icon(ui.painter(), rect, VectorIcon::Webcam, TEXT_PRIMARY);
                icon.on_hover_text(WEBCAM_ON);
            }
        }
    });

    action
}
