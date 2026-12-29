use crate::drive::DriveLink;
use crate::game_art::GameArt;
use crate::icons::{icon_button, VectorIcon};
use crate::mic_test::{
    MicTestPhase, MicTestSnapshot, CLIP_THRESHOLD_DB, FLOOR_DB, HEARD_THRESHOLD_DB,
};
use crate::share::secrets::Secret;
use crate::theme::{
    format_bytes, mono, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, STATUS_DANGER, STATUS_LIVE, TEXT_FAINT, TEXT_MUTED,
    TEXT_ON_PICTURE, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::auto_clips::{show_auto_clips, AutoClipsPage};
use crate::views::drive_card::show_drive_card;
use crate::views::ingame_settings::{show_hotkeys_card, show_hud_card, show_mic_card};
use crate::views::share_settings::show_share_card;
use crate::views::sound_settings::show_sounds_card;
use crate::updates::{UpdateStatus, Updates};
use crate::views::update_bar::install_button;
use crate::views::webcam_card::show_webcam_card;
use crate::widgets::{
    combo, combo_width, fit_poster, fit_text, form_row, hint, paint_focus, paint_text_left, poster_label,
    primary_button, rows, secondary_button, section_label, segmented, segmented_fit, status_pill, toggle, toggle_row,
    Button, ButtonKind, CONTROL_H,
};
use egui::{vec2, Align, DragValue, FontId, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, TextureHandle, Ui, Vec2};
use metal_core::brand::APP_NAME;
use metal_core::bitrate::estimate_size_mb;
use metal_core::config::{voice_app_label, AppConfig, GameAudio, COMMON_VOICE_APPS, REPLAY_SECS};
use metal_core::sounds::Sound;
use metal_core::models::{
    CaptureSource, CaptureState, CaptureStatus, CaptureTargets, EncoderKind, ResolutionPreset,
    VoiceStatus, WindowTarget,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    CaptureVideo,
    AutoClips,
    AudioTracks,
    Hotkeys,
    Storage,
    Share,
    Updates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSourceMode {
    AutoDetect,
    Window,
    Display,
}

impl From<&CaptureSource> for CaptureSourceMode {
    fn from(source: &CaptureSource) -> Self {
        match source {
            CaptureSource::Auto => Self::AutoDetect,
            CaptureSource::Window { .. } => Self::Window,
            CaptureSource::Display { .. } => Self::Display,
        }
    }
}

pub const AUTO_DETECT_LABEL: &str = "Auto-Detect Active Game Window";
pub const AUTO_DETECT_VOICE_LABEL: &str = "Auto-Detect (Discord, TeamSpeak, ...)";
pub const DEFAULT_MIC_LABEL: &str = "Windows Default Input";

#[derive(Debug, Clone)]
pub struct SettingsUiState {
    pub active_section: SettingsSection,
    pub targets: CaptureTargets,
    pub targets_version: u64,
    pub refreshing_targets: bool,
    pub feedback_message: Option<String>,
    /// Clips folder being typed, until the settings are saved.
    pub folder_draft: Option<String>,
    /// Something was changed since the settings were last saved.
    pub unsaved: bool,
    /// How many clips there are and the space they use.
    pub usage: String,
    /// When the microphone level was last asked for, in egui's time.
    pub level_asked_at: f64,
    /// Secret being typed for the chosen sharing service, until the settings are saved.
    pub secret_draft: Secret,
    /// Whether that service has a saved one.
    pub secret_saved: bool,
    /// Latest live microphone test snapshot for Audio Tracks.
    pub mic_test: MicTestSnapshot,
    /// The voice command knows the player's own voice.
    pub voice_taught: bool,
    /// Waiting on UAC / daemon shutdown to restart elevated.
    pub restarting_as_admin: bool,
    /// Why the last Administrator restart didn't go ahead.
    pub elevation_error: Option<String>,
    pub auto_clips: AutoClipsPage,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            active_section: SettingsSection::CaptureVideo,
            targets: CaptureTargets::default(),
            targets_version: 0,
            refreshing_targets: false,
            feedback_message: None,
            folder_draft: None,
            unsaved: false,
            usage: String::new(),
            level_asked_at: 0.0,
            secret_draft: Secret::default(),
            secret_saved: false,
            mic_test: MicTestSnapshot::default(),
            voice_taught: false,
            restarting_as_admin: false,
            elevation_error: None,
            auto_clips: AutoClipsPage::default(),
        }
    }
}

fn detected_game_in_targets(targets: &CaptureTargets) -> Option<&str> {
    targets
        .windows
        .iter()
        .find(|w| w.is_known_game)
        .map(|w| w.title.as_str())
        .filter(|t| !t.is_empty())
}

fn auto_source_game_name(status: &CaptureStatus) -> Option<&str> {
    let label = status.active_source_label.as_deref()?;
    let rest = label.strip_prefix("Auto • ")?;
    let clean = rest.split(" — ").next().unwrap_or(rest).trim();
    (!clean.is_empty()).then_some(clean)
}

pub fn selected_source_label(source: &CaptureSource, targets: &CaptureTargets) -> String {
    match source {
        CaptureSource::Auto => match detected_game_in_targets(targets) {
            Some(game) => format!("Auto-Detect • {game}"),
            None => AUTO_DETECT_LABEL.to_string(),
        },
        CaptureSource::Window { hwnd, title, exe } => {
            // The daemon follows the app to a new window after a restart, so show that one.
            let same_app = |w: &&WindowTarget| w.exe.eq_ignore_ascii_case(exe);
            let open = targets.windows.iter().find(|w| w.hwnd == *hwnd && same_app(w));
            if let Some(w) = open.or_else(|| targets.windows.iter().find(same_app)) {
                w.display_label.clone()
            } else {
                format!("{title} — {exe}")
            }
        }
        CaptureSource::Display {
            device_name,
            friendly_name,
            width,
            height,
            is_primary,
        } => {
            if let Some(d) = targets
                .displays
                .iter()
                .find(|d| d.device_name == *device_name)
            {
                d.display_label.clone()
            } else if *is_primary {
                format!("{friendly_name} ({width}×{height}) • Primary")
            } else {
                format!("{friendly_name} ({width}×{height})")
            }
        }
    }
}

/// Live detection and capture status shown inside the Capture Source card.
pub fn capture_source_status(
    config: &AppConfig,
    status: &CaptureStatus,
    targets: &CaptureTargets,
    daemon_online: bool,
) -> (egui::Color32, String) {
    if !daemon_online {
        return (TEXT_MUTED, "Recorder is offline".to_string());
    }
    if config.capture_source == CaptureSource::Auto {
        if !config.auto_capture_games {
            return (
                ACCENT_AMBER,
                "Auto-capture is off — turn on Auto-Capture Detected Games below".to_string(),
            );
        }
        let live_game = auto_source_game_name(status);
        let listed_game = detected_game_in_targets(targets);
        return match status.state {
            CaptureState::Recording => match (live_game, listed_game) {
                (Some(game), _) => (STATUS_DANGER, format!("Recording {game}")),
                (None, Some(game)) => (
                    STATUS_LIVE,
                    format!("Detected {game} — save settings to auto-capture"),
                ),
                (None, None) => (STATUS_DANGER, "Recording active".to_string()),
            },
            CaptureState::Buffering => match (live_game, listed_game) {
                (Some(game), _) => (STATUS_LIVE, format!("Detected {game} — replay buffer active")),
                (None, Some(game)) => (
                    STATUS_LIVE,
                    format!("Detected {game} — save settings to auto-capture"),
                ),
                (None, None) => (
                    ACCENT_AMBER,
                    "Save settings to wait for a supported game".to_string(),
                ),
            },
            CaptureState::Error => (
                STATUS_DANGER,
                status
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "Capture error".to_string()),
            ),
            CaptureState::Idle => match status.waiting_for.as_deref() {
                Some("Auto-Capture to be turned on") => match listed_game {
                    Some(game) => (
                        STATUS_LIVE,
                        format!("Detected {game} — save settings to auto-capture"),
                    ),
                    None => (
                        ACCENT_AMBER,
                        "Save settings to enable auto-capture".to_string(),
                    ),
                },
                Some(waiting) => (ACCENT_AMBER, format!("Waiting for {waiting}")),
                None => match listed_game {
                    Some(game) => (STATUS_LIVE, format!("Detected {game}")),
                    None => (
                        ACCENT_AMBER,
                        "Waiting for a supported game to open".to_string(),
                    ),
                },
            },
        };
    }

    match status.state {
        CaptureState::Recording => {
            let src = status
                .active_source_label
                .as_deref()
                .unwrap_or("active target");
            (STATUS_DANGER, format!("Recording {src}"))
        }
        CaptureState::Buffering => {
            let src = status
                .active_source_label
                .as_deref()
                .unwrap_or("active target");
            (STATUS_LIVE, format!("Replay active • {src}"))
        }
        CaptureState::Error => (
            STATUS_DANGER,
            status
                .last_error
                .clone()
                .unwrap_or_else(|| "Capture error".to_string()),
        ),
        CaptureState::Idle => match status.waiting_for.as_deref() {
            Some(waiting) => (ACCENT_AMBER, format!("Waiting for {waiting}")),
            None => (ACCENT_AMBER, "Replay ready".to_string()),
        },
    }
}

pub fn selected_voice_app_label(config: &AppConfig, targets: &CaptureTargets) -> String {
    let Some(exe) = config
        .voice_app
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return AUTO_DETECT_VOICE_LABEL.to_string();
    };
    if let Some(app) = targets
        .voice_apps
        .iter()
        .find(|a| a.exe.eq_ignore_ascii_case(exe))
    {
        app.label.clone()
    } else {
        voice_app_label(exe)
    }
}

pub fn selected_mic_label(config: &AppConfig, targets: &CaptureTargets) -> String {
    let Some(id) = config
        .mic_device_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return DEFAULT_MIC_LABEL.to_string();
    };
    if let Some(mic) = targets.microphones.iter().find(|m| m.id == id) {
        mic.name.clone()
    } else {
        let name = config
            .mic_device_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Saved Microphone");
        format!("{name} (Disconnected)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    None,
    SaveAndSync,
    Discard,
    OpenStorageModal,
    BrowseFolder,
    RefreshTargets,
    ToggleMicTest,
    ReplayMicTest,
    TeachVoice,
    StopTeaching,
    ForgetVoice,
    RemoveShareSecret,
    ConnectDrive,
    CancelDrive,
    DisconnectDrive,
    DriveVideosOnly(bool),
    DriveFavoritesOnly(bool),
    CheckForUpdates,
    InstallUpdate,
    RestartAsAdmin,
    ShowShortcuts,
    /// Play one, also if it's turned off, so the user hears what they pick.
    TrySound(Sound),
}

const CONTENT_MAX_W: f32 = 980.0;
/// Between the rows and the scroll bar.
const SCROLL_GAP: f32 = 14.0;
const CARD_GAP: f32 = 34.0;

/// How wide the section names need to be. They're smaller in a small window.
pub fn rail_width(window: Vec2) -> f32 {
    let size = section_size(window);
    (size * 4.1).round() + 52.0
}

fn section_size(window: Vec2) -> f32 {
    (window.x * 0.042).min(window.y * 0.07).clamp(26.0, 76.0).round()
}

/// Left navigation. Drawn in its own side panel so it runs the full height of the window. Returns
/// the lower left corner of what's still free.
pub fn show_settings_rail(ui: &mut Ui, state: &mut SettingsUiState) -> Pos2 {
    let size = section_size(ui.ctx().screen_rect().size());
    ui.spacing_mut().item_spacing.y = (size * 0.12).round();
    for (section, label) in [
        (SettingsSection::CaptureVideo, "Capture"),
        (SettingsSection::AutoClips, "Auto Clips"),
        (SettingsSection::AudioTracks, "Sound"),
        (SettingsSection::Hotkeys, "Hotkeys"),
        (SettingsSection::Storage, "Storage"),
        (SettingsSection::Share, "Sharing"),
        (SettingsSection::Updates, "Updates"),
    ] {
        let active = state.active_section == section;
        let row = vec2(ui.available_width(), (size * 1.3).round());
        let (rect, resp) = ui.allocate_exact_size(row, Sense::click());
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, label)
        });
        if resp.clicked() {
            state.active_section = section;
        }
        let color = match active {
            true => TEXT_PRIMARY,
            false if resp.hovered() || resp.has_focus() => TEXT_ON_PICTURE,
            false => TEXT_FAINT,
        };
        let name = fit_poster(ui, label, &[size], color, rect.width(), 1);
        let y = rect.center().y - name.height() * 0.5;
        name.paint(ui.painter(), Pos2::new(rect.left(), y));
        paint_focus(ui, &resp, rect.expand2(vec2(8.0, 0.0)));
    }

    let version = format!("{APP_NAME} v{}, MIT", env!("CARGO_PKG_VERSION"));
    let version = fit_text(ui, &version, FontId::proportional(12.0), TEXT_MUTED, ui.available_width());
    let corner = ui.max_rect().left_bottom();
    paint_text_left(ui, version, corner.x, corner.y - 8.0);
    corner - vec2(0.0, 26.0)
}

#[allow(clippy::too_many_arguments)]
pub fn show_settings(
    ui: &mut Ui,
    config: &mut AppConfig,
    state: &mut SettingsUiState,
    status: &CaptureStatus,
    daemon_online: bool,
    updates: &Updates,
    update_blocker: Option<&str>,
    drive: &DriveLink,
    scene: Option<&TextureHandle>,
    game_art: &mut GameArt,
) -> SettingsAction {
    let mut action = SettingsAction::None;
    // Rows stop being readable when label and control drift apart on a wide window.
    let page = ui.max_rect();
    let page = page.with_max_x(page.right().min(page.left() + CONTENT_MAX_W));
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(page));

    // Always in reach, however long the page is.
    egui::TopBottomPanel::bottom("settings_footer")
        .frame(egui::Frame::new().fill(BG_CANVAS).inner_margin(Margin { top: 10, bottom: 16, right: SCROLL_GAP as i8, left: 0 }))
        .show_separator_line(false)
        .show_inside(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, "Save Settings").clicked() {
                    action = SettingsAction::SaveAndSync;
                }
                if state.unsaved && secondary_button(ui, "Discard").clicked() {
                    action = SettingsAction::Discard;
                }
                let unsaved = state.unsaved.then_some("You have unsaved changes");
                if let Some(msg) = state.feedback_message.as_deref().or(unsaved) {
                    ui.add_space(6.0);
                    let message = RichText::new(msg).color(TEXT_ON_PICTURE);
                    ui.add(egui::Label::new(message).truncate()).on_hover_text(msg);
                }
            });
        });

    let before = config.clone();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width() - SCROLL_GAP);
            ui.spacing_mut().item_spacing.y = 4.0;

            match state.active_section {
                SettingsSection::CaptureVideo => {
                    show_capture_source_card(
                        ui,
                        config,
                        state,
                        status,
                        daemon_online,
                        &mut action,
                    );
                    ui.add_space(CARD_GAP);
                    show_replay_video_card(ui, config);
                    ui.add_space(CARD_GAP);
                    show_webcam_card(ui, scene, config, state, status, daemon_online, &mut action);
                    ui.add_space(CARD_GAP);
                    card(ui, "STARTING & CLOSING", |ui| {
                        toggle_row(ui, "Start With Windows", &mut config.launch_on_startup);
                        hint(ui, "Opens in the tray, ready to save replays.");
                        toggle_row(ui, "Quit With the X", &mut config.close_quits);
                        hint(ui, "Off, the X hides the window and Metal TV keeps running in the tray. Right-click its icon there to quit.");
                    });
                }
                SettingsSection::AutoClips => {
                    show_auto_clips(ui, config, &mut state.auto_clips, game_art, status, daemon_online);
                }
                SettingsSection::AudioTracks => {
                    show_audio_tracks_card(ui, config, state, status, daemon_online, &mut action);
                    ui.add_space(CARD_GAP);
                    show_mic_card(ui, config, state, status, daemon_online, &mut action);
                    ui.add_space(CARD_GAP);
                    card(ui, "NOTIFICATIONS", |ui| {
                        toggle_row(ui, "In-Game Toast on Clip Save", &mut config.toast_enabled);
                    });
                    ui.add_space(CARD_GAP);
                    show_hud_card(ui, config);
                    ui.add_space(CARD_GAP);
                    show_sounds_card(ui, &mut config.sounds, &mut action);
                }
                SettingsSection::Hotkeys => {
                    if show_hotkeys_card(
                        ui,
                        config,
                        status,
                        daemon_online,
                        state.restarting_as_admin,
                        state.elevation_error.as_deref(),
                        update_blocker,
                    ) {
                        action = SettingsAction::RestartAsAdmin;
                    }
                    ui.add_space(CARD_GAP);
                    card(ui, "IN THIS WINDOW", |ui| {
                        form_row(ui, "Keys for watching and editing clips", |ui| {
                            if ui.add(Button::new(ButtonKind::Secondary, "All shortcuts").icon(VectorIcon::Keyboard)).clicked() {
                                action = SettingsAction::ShowShortcuts;
                            }
                        });
                    });
                }
                SettingsSection::Storage => show_storage_card(ui, config, state, &mut action),
                SettingsSection::Share => {
                    show_drive_card(ui, drive, &status.drive, daemon_online, config, &mut action);
                    ui.add_space(CARD_GAP);
                    let posts = daemon_online.then_some(&status.discord);
                    show_share_card(ui, &mut config.share, state, posts, &mut action);
                }
                SettingsSection::Updates => {
                    show_updates_card(ui, config, updates, update_blocker, &mut action);
                }
            }

            ui.add_space(24.0);
        });
    if *config != before {
        // It was about the settings as they were.
        state.feedback_message = None;
    }

    action
}

/// A group of rows. The first group of a page has no `title`: it's under the page's own name.
pub fn card(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    if !title.is_empty() {
        poster_label(ui, title, 24.0);
        ui.add_space(10.0);
    }
    rows(ui, add);
}

pub fn text_field(ui: &mut Ui, value: &mut String, width: f32) -> egui::Response {
    ui.add_sized(
        [width.min(ui.available_width()), CONTROL_H],
        egui::TextEdit::singleline(value)
            .margin(Margin::symmetric(10, 6))
            .vertical_align(Align::Center),
    )
}

fn show_capture_source_card(
    ui: &mut Ui,
    config: &mut AppConfig,
    state: &mut SettingsUiState,
    status: &CaptureStatus,
    daemon_online: bool,
    action: &mut SettingsAction,
) {
    let mode = CaptureSourceMode::from(&config.capture_source);
    card(ui, "", |ui| {
        let modes = [
            (CaptureSourceMode::AutoDetect, "Auto-Detect Game"),
            (CaptureSourceMode::Window, "Window"),
            (CaptureSourceMode::Display, "Display"),
        ];
        let picked = form_row(ui, "Record From", |ui| segmented(ui, &modes, Some(mode)));
        hint(ui, "Auto-detect finds your game by itself.");
        match picked {
            Some(CaptureSourceMode::AutoDetect) => config.capture_source = CaptureSource::Auto,
            Some(CaptureSourceMode::Window) if mode != CaptureSourceMode::Window => {
                match state.targets.windows.first() {
                    Some(first) => {
                        config.capture_source = CaptureSource::Window {
                            hwnd: first.hwnd,
                            title: first.title.clone(),
                            exe: first.exe.clone(),
                        };
                    }
                    None => {
                        state.feedback_message =
                            Some("No open windows found. Refresh the target list.".into());
                    }
                }
            }
            Some(CaptureSourceMode::Display) if mode != CaptureSourceMode::Display => {
                match state.targets.displays.first() {
                    Some(first) => {
                        config.capture_source = CaptureSource::Display {
                            device_name: first.device_name.clone(),
                            friendly_name: first.friendly_name.clone(),
                            width: first.width,
                            height: first.height,
                            is_primary: first.is_primary,
                        };
                    }
                    None => {
                        state.feedback_message =
                            Some("No displays found. Refresh the target list.".into());
                    }
                }
            }
            _ => {}
        }

        form_row(ui, "Target", |ui| {
            let live_auto = (config.capture_source == CaptureSource::Auto
                && daemon_online
                && matches!(status.state, CaptureState::Buffering | CaptureState::Recording))
            .then(|| auto_source_game_name(status))
            .flatten()
            .map(|game| format!("Auto-Detect • {game}"));
            let selected = live_auto
                .unwrap_or_else(|| selected_source_label(&config.capture_source, &state.targets));
            let width = combo_width(ui, &selected, (ui.available_width() - CONTROL_H - 8.0).max(120.0));
            combo("capture_target_combo", width, &selected).show_ui(ui, |ui| {
                target_menu(ui, &mut config.capture_source, &state.targets);
            });
            let tip = if state.refreshing_targets { "Refreshing..." } else { "Refresh targets" };
            if icon_button(ui, VectorIcon::Refresh, CONTROL_H, state.refreshing_targets, tip)
                .clicked()
            {
                state.refreshing_targets = true;
                *action = SettingsAction::RefreshTargets;
            }
        });

        form_row(ui, "Status", |ui| {
            let (color, text) =
                capture_source_status(config, status, &state.targets, daemon_online);
            status_pill(ui, color, &text, ui.available_width(), false);
        });
    });
}

/// Everything that can be captured. Also behind the status in the titlebar.
pub fn target_menu(ui: &mut Ui, picked: &mut CaptureSource, targets: &CaptureTargets) {
    section_label(ui, "AUTO-DETECT");
    let auto = matches!(picked, CaptureSource::Auto);
    let auto_label = selected_source_label(&CaptureSource::Auto, targets);
    if ui.selectable_label(auto, auto_label).clicked() {
        *picked = CaptureSource::Auto;
    }

    let (detected_games, other_windows): (Vec<&WindowTarget>, Vec<&WindowTarget>) =
        targets.windows.iter().partition(|w| w.is_known_game);

    let mut window_item = |ui: &mut Ui, win: &WindowTarget| {
        let selected = matches!(
            picked,
            CaptureSource::Window { hwnd, .. } if *hwnd == win.hwnd
        );
        if ui.selectable_label(selected, &win.display_label).clicked() {
            *picked = CaptureSource::Window {
                hwnd: win.hwnd,
                title: win.title.clone(),
                exe: win.exe.clone(),
            };
        }
    };

    if !detected_games.is_empty() {
        ui.separator();
        section_label(ui, "DETECTED GAMES");
        for win in detected_games {
            window_item(ui, win);
        }
        ui.separator();
        section_label(ui, "OTHER WINDOWS");
        if other_windows.is_empty() {
            hint(ui, "No other open windows.");
        }
        for win in other_windows {
            window_item(ui, win);
        }
    } else {
        ui.separator();
        section_label(ui, "OPEN WINDOWS");
        if other_windows.is_empty() {
            hint(ui, "No open windows found.");
        }
        for win in other_windows {
            window_item(ui, win);
        }
    }

    ui.separator();
    section_label(ui, "DISPLAYS");
    if targets.displays.is_empty() {
        hint(ui, "No displays found.");
    }
    for disp in &targets.displays {
        let selected = matches!(
            picked,
            CaptureSource::Display { device_name, .. } if *device_name == disp.device_name
        );
        if ui.selectable_label(selected, &disp.display_label).clicked() {
            *picked = CaptureSource::Display {
                device_name: disp.device_name.clone(),
                friendly_name: disp.friendly_name.clone(),
                width: disp.width,
                height: disp.height,
                is_primary: disp.is_primary,
            };
        }
    }
}

/// Any length, in minutes and seconds.
fn replay_length_fields(ui: &mut Ui, secs: &mut u32) {
    // Filled, so that they look like something to type in.
    ui.visuals_mut().widgets.inactive.weak_bg_fill = BG_CONTROL;
    ui.spacing_mut().item_spacing.x = 6.0;
    let (mut min, mut s) = (*secs / 60, *secs % 60);
    let field = |ui: &mut Ui, value: &mut u32, most: u32, unit: &str| {
        // Only once it's typed, or the 1 of 12 minutes would already count.
        let field = DragValue::new(value).range(0..=most).suffix(unit).speed(0.1).update_while_editing(false);
        ui.add_sized([60.0, CONTROL_H], field).on_hover_text("Click to type, or drag").changed()
    };
    let changed = field(ui, &mut min, REPLAY_SECS.end() / 60, " min")
        | field(ui, &mut s, 59, " s");
    if changed {
        *secs = (min * 60 + s).clamp(*REPLAY_SECS.start(), *REPLAY_SECS.end());
    }
}

/// The most memory a replay of this length takes: its video, and up to four sound tracks.
fn replay_bytes(config: &AppConfig) -> u64 {
    let mb = estimate_size_mb(f64::from(config.buffer_seconds), config.video_bitrate_kbps, 4 * 192);
    (mb * 1024.0 * 1024.0) as u64
}

fn show_replay_video_card(ui: &mut Ui, config: &mut AppConfig) {
    card(ui, "INSTANT REPLAY & VIDEO", |ui| {
        toggle_row(ui, "Auto-Capture Detected Games", &mut config.auto_capture_games);

        let lengths = [(30, "30 s"), (60, "1 min"), (120, "2 min"), (300, "5 min")];
        let picked = form_row(ui, "Replay Length", |ui| {
            let picked = segmented_fit(ui, &lengths, Some(config.buffer_seconds), ui.available_width() - 150.0);
            ui.add_space(8.0);
            replay_length_fields(ui, &mut config.buffer_seconds);
            picked
        });
        if let Some(secs) = picked {
            config.buffer_seconds = secs;
        }
        let key = if config.clip_hotkey.is_empty() { "the clip hotkey" } else { &config.clip_hotkey };
        hint(ui, &format!(
            "How much {key} saves, up to {} minutes. Needs up to {} of memory.",
            REPLAY_SECS.end() / 60,
            format_bytes(replay_bytes(config)),
        ));

        let presets = [
            ResolutionPreset::P720,
            ResolutionPreset::P1080,
            ResolutionPreset::P1440,
            ResolutionPreset::Native,
        ]
        .map(|p| (p, p.label()));
        let picked = form_row(ui, "Resolution", |ui| {
            segmented(ui, &presets, Some(config.resolution))
        });
        if let Some(preset) = picked {
            config.resolution = preset;
        }
        hint(ui, "Higher needs more space.");

        let rates = [(30, "30 fps"), (60, "60 fps")];
        let picked = form_row(ui, "Frame Rate", |ui| segmented(ui, &rates, Some(config.fps)));
        if let Some(fps) = picked {
            config.fps = fps;
        }

        form_row(ui, "Hardware Encoder", |ui| {
            let current = config
                .encoder_override
                .map_or("Auto (NVENC / AMF / QSV / CPU)", EncoderKind::display_name);
            combo("encoder_combo", combo_width(ui, current, ui.available_width()), current).show_ui(ui, |ui| {
                if ui
                    .selectable_label(config.encoder_override.is_none(), "Auto")
                    .clicked()
                {
                    config.encoder_override = None;
                }
                for kind in [
                    EncoderKind::Nvenc,
                    EncoderKind::Amf,
                    EncoderKind::Qsv,
                    EncoderKind::CpuX264,
                    EncoderKind::MediaFoundation,
                ] {
                    let selected = config.encoder_override == Some(kind);
                    if ui.selectable_label(selected, kind.display_name()).clicked() {
                        config.encoder_override = Some(kind);
                    }
                }
            });
        });
    });
}

/// What the voice chat track is doing right now.
pub fn voice_state_label(config: &AppConfig, status: &CaptureStatus, daemon_online: bool) -> String {
    let chosen = config
        .voice_app
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match &status.voice {
        _ if !daemon_online => "Recorder is offline".to_string(),
        VoiceStatus::Unsupported => "Needs Windows 11".to_string(),
        _ if !config.voice_track => match config.game_audio {
            GameAudio::Everything => "Stays in the game track".to_string(),
            GameAudio::OnlyGame => "Not recorded".to_string(),
        },
        VoiceStatus::Running(app) => format!("{app} is running"),
        VoiceStatus::NotRunning => match chosen {
            Some(exe) => format!("Starts when {} opens", voice_app_label(exe)),
            None => "Starts when a voice app opens".to_string(),
        },
    }
}

pub fn voice_app_menu(ui: &mut Ui, picked: &mut Option<String>, targets: &CaptureTargets) {
    let is_auto = picked
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_none();
    if ui.selectable_label(is_auto, AUTO_DETECT_VOICE_LABEL).clicked() {
        *picked = None;
    }

    let running: Vec<_> = targets.voice_apps.iter().filter(|a| a.running).collect();
    ui.separator();
    section_label(ui, "RUNNING APPS");
    if running.is_empty() {
        hint(ui, "No running apps found.");
    }
    for app in running {
        let selected = picked
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(&app.exe));
        let resp = ui
            .selectable_label(selected, &app.label)
            .on_hover_text(&app.exe);
        if resp.clicked() {
            *picked = Some(app.exe.clone());
        }
    }

    ui.separator();
    section_label(ui, "COMMON VOICE APPS");
    if targets.voice_apps.is_empty() {
        for &exe in COMMON_VOICE_APPS {
            let selected = picked.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(exe));
            let label = voice_app_label(exe);
            let resp = ui.selectable_label(selected, label).on_hover_text(exe);
            if resp.clicked() {
                *picked = Some(exe.to_string());
            }
        }
    } else {
        let not_running: Vec<_> = targets.voice_apps.iter().filter(|a| !a.running).collect();
        if not_running.is_empty() {
            hint(ui, "All common voice apps are running above.");
        }
        for app in not_running {
            let selected = picked
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(&app.exe));
            let resp = ui
                .selectable_label(selected, &app.label)
                .on_hover_text(&app.exe);
            if resp.clicked() {
                *picked = Some(app.exe.clone());
            }
        }
    }
}

pub fn mic_device_menu(ui: &mut Ui, config: &mut AppConfig, targets: &CaptureTargets) {
    let is_default_opt = config
        .mic_device_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_none();
    if ui.selectable_label(is_default_opt, DEFAULT_MIC_LABEL).clicked() {
        config.mic_device_id = None;
        config.mic_device_name = None;
    }

    ui.separator();
    section_label(ui, "ACTIVE MICROPHONES");
    if targets.microphones.is_empty() {
        hint(ui, "No active microphones found.");
    }
    for mic in &targets.microphones {
        let selected = config.mic_device_id.as_deref() == Some(mic.id.as_str());
        let label = if mic.is_default {
            format!("{} • Default", mic.name)
        } else {
            mic.name.clone()
        };
        if ui.selectable_label(selected, label).clicked() {
            config.mic_device_id = Some(mic.id.clone());
            config.mic_device_name = Some(mic.name.clone());
        }
    }
}

fn paint_mic_meter(ui: &mut Ui, mic_test: &MicTestSnapshot, bar_w: f32) {
    let (slot, _) = ui.allocate_exact_size(vec2(bar_w, CONTROL_H), Sense::hover());
    let bar = Rect::from_center_size(slot.center(), vec2(bar_w, 6.0));
    let p = ui.painter();
    p.rect_filled(bar, 0.0, BG_CONTROL);
    let level_frac = egui::remap_clamp(mic_test.level_db, FLOOR_DB..=0.0, 0.0..=1.0);
    if level_frac > 0.005 {
        let fill_color = if mic_test.level_db >= CLIP_THRESHOLD_DB {
            STATUS_DANGER
        } else if mic_test.level_db >= -6.0 {
            ACCENT_AMBER
        } else if mic_test.level_db >= HEARD_THRESHOLD_DB {
            STATUS_LIVE
        } else {
            TEXT_MUTED
        };
        let lit = Rect::from_min_max(
            bar.min,
            Pos2::new(bar.left() + bar.width() * level_frac, bar.bottom()),
        );
        p.rect_filled(lit, 0.0, fill_color);
    }
    if mic_test.peak_db > FLOOR_DB + 0.5 {
        let peak_x = egui::remap_clamp(mic_test.peak_db, FLOOR_DB..=0.0, bar.left()..=bar.right());
        let peak_color = if mic_test.peak_db >= CLIP_THRESHOLD_DB {
            STATUS_DANGER
        } else {
            ACCENT_AMBER
        };
        p.vline(
            peak_x,
            bar.expand2(vec2(0.0, 2.0)).y_range(),
            Stroke::new(2.0_f32, peak_color),
        );
    }
}

fn show_mic_test_row(
    ui: &mut Ui,
    mic_test: &MicTestSnapshot,
    action: &mut SettingsAction,
) {
    form_row(ui, "Mic Test", |ui| {
        let button_label = match mic_test.phase {
            MicTestPhase::Idle => "Test Mic",
            MicTestPhase::Recording => "Stop & Play",
            MicTestPhase::Playing => "Stop Playback",
            MicTestPhase::Teaching => {
                hint(ui, "In use for teaching your voice.");
                return;
            }
        };
        if secondary_button(ui, button_label).clicked() {
            *action = SettingsAction::ToggleMicTest;
        }
        match mic_test.phase {
            MicTestPhase::Recording => {
                ui.add_space(4.0);
                let bar_w = (ui.available_width() - 62.0).clamp(80.0, 240.0);
                paint_mic_meter(ui, mic_test, bar_w);
                let db_text = format!("{:.0} dB", mic_test.level_db.clamp(FLOOR_DB, 0.0));
                let db_color = if mic_test.level_db >= HEARD_THRESHOLD_DB {
                    TEXT_PRIMARY
                } else {
                    TEXT_MUTED
                };
                ui.label(RichText::new(db_text).font(mono(12.0)).color(db_color));
            }
            MicTestPhase::Playing => {
                ui.add_space(4.0);
                let bar_w = (ui.available_width() - 88.0).clamp(70.0, 210.0);
                paint_mic_meter(ui, mic_test, bar_w);
                let time_text = format!(
                    "{:.1}s / {:.1}s",
                    mic_test.playback_secs, mic_test.recorded_secs
                );
                ui.label(RichText::new(time_text).font(mono(11.5)).color(TEXT_SECONDARY));
            }
            MicTestPhase::Teaching => {}
            MicTestPhase::Idle => {
                if mic_test.has_recording {
                    if secondary_button(ui, "Play Again").clicked() {
                        *action = SettingsAction::ReplayMicTest;
                    }
                    let summary = format!("Recorded {:.1}s", mic_test.recorded_secs);
                    ui.label(RichText::new(summary).color(TEXT_MUTED));
                }
            }
        }
    });
    if let Some(err) = mic_test.error.as_deref() {
        ui.label(RichText::new(err).size(12.0).color(STATUS_DANGER));
    } else {
        match mic_test.phase {
            MicTestPhase::Recording => {
                let secs = mic_test.recorded_secs;
                if mic_test.peak_db >= CLIP_THRESHOLD_DB {
                    ui.label(
                        RichText::new(format!(
                            "Signal detected ({secs:.1}s, very loud) — click Stop & Play to hear it."
                        ))
                        .size(12.0)
                        .color(ACCENT_AMBER),
                    );
                } else if mic_test.heard_signal {
                    ui.label(
                        RichText::new(format!(
                            "Metal TV hears your mic ({secs:.1}s) — click Stop & Play to hear it."
                        ))
                        .size(12.0)
                        .color(STATUS_LIVE),
                    );
                } else {
                    hint(
                        ui,
                        &format!(
                            "Recording ({secs:.1}s) — speak into your mic, then click Stop & Play."
                        ),
                    );
                }
            }
            MicTestPhase::Playing => {
                ui.label(
                    RichText::new("Playing back your microphone test...")
                        .size(12.0)
                        .color(ACCENT_AMBER),
                );
            }
            MicTestPhase::Idle if mic_test.has_recording => {
                if mic_test.heard_signal {
                    ui.label(
                        RichText::new(
                            "Metal TV heard your mic. Click Play Again to listen or Test Mic to re-record.",
                        )
                        .size(12.0)
                        .color(STATUS_LIVE),
                    );
                } else {
                    ui.label(
                        RichText::new(
                            "No sound was detected in that test. Check your mic mute switch or Windows privacy settings.",
                        )
                        .size(12.0)
                        .color(ACCENT_AMBER),
                    );
                }
            }
            MicTestPhase::Idle => hint(ui, "Record a short test and play it back."),
            MicTestPhase::Teaching => {}
        }
    }
}

fn show_audio_tracks_card(
    ui: &mut Ui,
    config: &mut AppConfig,
    state: &mut SettingsUiState,
    status: &CaptureStatus,
    daemon_online: bool,
    action: &mut SettingsAction,
) {
    let supported = status.voice != VoiceStatus::Unsupported;
    let track_row = |ui: &mut Ui, label: &str, state_text: &str, on: &mut bool, enabled: bool| {
        form_row(ui, label, |ui| ui.add_enabled_ui(enabled, |ui| toggle(ui, on, label)));
        hint(ui, state_text);
    };
    card(ui, "", |ui| {
        form_row(ui, "Game Audio", |ui| {
            let everything = if config.voice_track && supported {
                "Everything Except Voice"
            } else {
                "Everything"
            };
            let choices = [
                (GameAudio::Everything, everything),
                (GameAudio::OnlyGame, "Only the Game"),
            ];
            // Without support for single programs, everything is what gets recorded.
            let current = if supported { config.game_audio } else { GameAudio::Everything };
            let picked = ui
                .add_enabled_ui(supported, |ui| segmented(ui, &choices, Some(current)))
                .inner;
            if let Some(choice) = picked {
                config.game_audio = choice;
            }
        });
        hint(ui, "Each track keeps its own volume and mute when you edit a clip.");
        if supported && config.game_audio == GameAudio::OnlyGame {
            hint(ui, "Leaves out music and browsers. When you record a display, everything is kept.");
        }
        let voice = voice_state_label(config, status, daemon_online);
        let mut voice_on = config.voice_track && supported;
        track_row(ui, "Voice Chat", &voice, &mut voice_on, supported);
        if supported {
            config.voice_track = voice_on;
        }
        if config.voice_track && supported {
            form_row(ui, "Voice App", |ui| {
                let selected = selected_voice_app_label(config, &state.targets);
                let width = combo_width(ui, &selected, (ui.available_width() - CONTROL_H - 8.0).max(120.0));
                combo("voice_app_combo", width, &selected).show_ui(ui, |ui| {
                    voice_app_menu(ui, &mut config.voice_app, &state.targets);
                });
                let tip = if state.refreshing_targets {
                    "Refreshing..."
                } else {
                    "Refresh voice apps"
                };
                if icon_button(ui, VectorIcon::Refresh, CONTROL_H, state.refreshing_targets, tip)
                    .clicked()
                {
                    state.refreshing_targets = true;
                    *action = SettingsAction::RefreshTargets;
                }
            });
        }
        let mic_state = selected_mic_label(config, &state.targets);
        track_row(ui, "Microphone", &mic_state, &mut config.mic_enabled, true);
        if config.mic_enabled {
            form_row(ui, "Input Device", |ui| {
                let selected = selected_mic_label(config, &state.targets);
                let width = combo_width(ui, &selected, (ui.available_width() - CONTROL_H - 8.0).max(120.0));
                combo("mic_device_combo", width, &selected).show_ui(ui, |ui| {
                    mic_device_menu(ui, config, &state.targets);
                });
                let tip = if state.refreshing_targets {
                    "Refreshing..."
                } else {
                    "Refresh microphones"
                };
                if icon_button(ui, VectorIcon::Refresh, CONTROL_H, state.refreshing_targets, tip)
                    .clicked()
                {
                    state.refreshing_targets = true;
                    *action = SettingsAction::RefreshTargets;
                }
            });
            show_mic_test_row(ui, &state.mic_test, action);
        }
    });
}

fn show_storage_card(
    ui: &mut Ui,
    config: &AppConfig,
    state: &mut SettingsUiState,
    action: &mut SettingsAction,
) {
    card(ui, "", |ui| {
        form_row(ui, "Save Folder", |ui| {
            let saved = || config.clips_dir.to_string_lossy().into_owned();
            let mut dir = state.folder_draft.clone().unwrap_or_else(saved);
            let width = (ui.available_width() - 90.0).clamp(160.0, 420.0);
            if text_field(ui, &mut dir, width).changed() {
                state.folder_draft = Some(dir);
            }
            if secondary_button(ui, "Browse").clicked() {
                *action = SettingsAction::BrowseFolder;
            }
        });
        hint(ui, "Clips and recordings are saved to this folder as MP4 files.");
        form_row(ui, "Disk Usage", |ui| {
            ui.label(RichText::new(&state.usage).color(TEXT_SECONDARY));
            if secondary_button(ui, "Manage Storage").clicked() {
                *action = SettingsAction::OpenStorageModal;
            }
        });
    });
}

fn show_updates_card(
    ui: &mut Ui,
    config: &mut AppConfig,
    updates: &Updates,
    blocker: Option<&str>,
    action: &mut SettingsAction,
) {
    card(ui, "", |ui| {
        form_row(ui, "Version", |ui| {
            ui.label(RichText::new(env!("CARGO_PKG_VERSION")).color(TEXT_SECONDARY));
        });
        // FFmpeg's licence asks for this credit.
        form_row(ui, "Made With", |ui| {
            let credit = "Libraries from the FFmpeg project, under the LGPLv3";
            ui.label(RichText::new(credit).color(TEXT_SECONDARY));
        });
        if matches!(updates.status, UpdateStatus::Unavailable) {
            hint(ui, &updates.status.text());
            return;
        }
        toggle_row(ui, "Check for Updates", &mut config.check_for_updates);
        form_row(ui, "Status", |ui| {
            ui.label(RichText::new(updates.status.text()).color(TEXT_SECONDARY));
            let ready = matches!(updates.status, UpdateStatus::Ready(_));
            let can_check = matches!(updates.status, UpdateStatus::UpToDate | UpdateStatus::Failed(_));
            if ready && install_button(ui, updates, blocker) {
                *action = SettingsAction::InstallUpdate;
            } else if can_check && secondary_button(ui, "Check Now").clicked() {
                *action = SettingsAction::CheckForUpdates;
            }
        });
        hint(ui, "Checks GitHub once a day. An update is only installed when you choose to.");
    });
}
