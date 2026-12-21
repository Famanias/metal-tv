use crate::theme::{
    ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, BORDER_SUBTLE, TEXT_MUTED, TEXT_SECONDARY,
};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use metal_core::config::AppConfig;
use metal_core::models::{EncoderKind, ResolutionPreset};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    None,
    SaveAndSync,
}

pub fn show_settings(ui: &mut Ui, config: &mut AppConfig) -> SettingsAction {
    let mut action = SettingsAction::None;

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.set_max_width(820.0);

        // Instant Replay & Video
        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("INSTANT REPLAY & VIDEO")
                        .size(11.0)
                        .strong()
                        .color(TEXT_MUTED),
                );
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    ui.label("Auto-Capture Detected Games");
                    ui.checkbox(&mut config.auto_capture_games, "");
                });

                ui.horizontal(|ui| {
                    ui.label("Buffer Length");
                    for (secs, lbl) in [(30, "30s"), (60, "1m"), (120, "2m"), (300, "5m")] {
                        let active = config.buffer_seconds == secs;
                        let btn = egui::Button::new(
                            RichText::new(lbl)
                                .size(12.0)
                                .color(if active { BG_CANVAS } else { TEXT_SECONDARY }),
                        )
                        .fill(if active { ACCENT_AMBER } else { BG_CONTROL });
                        if ui.add(btn).clicked() {
                            config.buffer_seconds = secs;
                        }
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Resolution");
                    for preset in [
                        ResolutionPreset::P720,
                        ResolutionPreset::P1080,
                        ResolutionPreset::P1440,
                        ResolutionPreset::Native,
                    ] {
                        if ui
                            .selectable_label(config.resolution == preset, preset.label())
                            .clicked()
                        {
                            config.resolution = preset;
                        }
                    }
                    ui.add_space(16.0);
                    ui.label("FPS");
                    for fps in [30u32, 60u32] {
                        if ui
                            .selectable_label(config.fps == fps, format!("{fps} fps"))
                            .clicked()
                        {
                            config.fps = fps;
                        }
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Hardware Encoder");
                    let current = config
                        .encoder_override
                        .map_or("Auto (NVENC / AMF / QSV / CPU)", EncoderKind::display_name);
                    egui::ComboBox::from_id_salt("encoder_combo")
                        .selected_text(current)
                        .show_ui(ui, |ui| {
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
                            ] {
                                if ui
                                    .selectable_label(
                                        config.encoder_override == Some(kind),
                                        kind.display_name(),
                                    )
                                    .clicked()
                                {
                                    config.encoder_override = Some(kind);
                                }
                            }
                        });
                });
            });

        ui.add_space(12.0);

        // Audio Tracks
        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("AUDIO DEVICES (SEPARATE TRACKS)")
                        .size(11.0)
                        .strong()
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);
                ui.checkbox(&mut config.mic_enabled, "Record Microphone on Track 2");
                ui.checkbox(&mut config.toast_enabled, "Show In-Game Corner Toast on Clip Save");
            });

        ui.add_space(12.0);

        // Hotkeys & Storage
        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("HOTKEYS & STORAGE")
                        .size(11.0)
                        .strong()
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Save Instant Replay");
                    ui.add_sized(
                        [110.0, 26.0],
                        egui::TextEdit::singleline(&mut config.clip_hotkey),
                    );
                    ui.add_space(16.0);
                    ui.label("Start / Stop Recording");
                    ui.add_sized(
                        [110.0, 26.0],
                        egui::TextEdit::singleline(&mut config.record_hotkey),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Save Folder");
                    let mut dir_str = config.clips_dir.to_string_lossy().into_owned();
                    if ui
                        .add_sized([420.0, 26.0], egui::TextEdit::singleline(&mut dir_str))
                        .changed()
                    {
                        config.clips_dir = std::path::PathBuf::from(dir_str);
                    }
                });
            });

        ui.add_space(14.0);
        let save_btn = egui::Button::new(
            RichText::new("Save Settings")
                .strong()
                .color(BG_CANVAS),
        )
        .fill(ACCENT_AMBER);
        if ui.add(save_btn).clicked() {
            action = SettingsAction::SaveAndSync;
        }
    });

    action
}
