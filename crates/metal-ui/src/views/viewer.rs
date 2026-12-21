use crate::icons::paint_level_meter;
use crate::theme::{
    format_bytes, format_duration, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, BORDER_SUBTLE,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use metal_core::bitrate::{compute_target_bitrate_kbps, estimate_size_mb};
use metal_core::models::{AudioMix, ClipMetadata, EncoderKind, ExportTarget};

#[derive(Debug, Clone)]
pub struct ViewerState {
    pub clip_id: String,
    pub playhead_secs: f64,
    pub trim_start_secs: f64,
    pub trim_end_secs: f64,
    pub playing: bool,
    pub looping: bool,
    pub audio_mix: AudioMix,
    pub target: ExportTarget,
    pub status_message: Option<String>,
}

impl ViewerState {
    pub fn for_clip(clip: &ClipMetadata) -> Self {
        let dur = clip.duration_secs.max(1.0);
        Self {
            clip_id: clip.id.clone(),
            playhead_secs: 0.0,
            trim_start_secs: 0.0,
            trim_end_secs: dur,
            playing: false,
            looping: true,
            audio_mix: clip.audio_mix,
            target: ExportTarget::Discord25Mb,
            status_message: None,
        }
    }

    pub fn trimmed_duration(&self) -> f64 {
        (self.trim_end_secs - self.trim_start_secs).max(0.1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerAction {
    None,
    SaveTrim,
    OpenPrepShare,
    DeleteClip,
}

pub fn show_viewer(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    encoder: EncoderKind,
    game_level: f32,
    mic_level: f32,
) -> ViewerAction {
    let mut action = ViewerAction::None;
    let total_dur = clip.duration_secs.max(1.0);

    // Clip metadata header row
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&clip.game)
                .strong()
                .size(16.0)
                .color(TEXT_PRIMARY),
        );
        ui.label(
            RichText::new(format!(
                "{}p{} • {} • {}",
                clip.height,
                clip.fps,
                format_bytes(clip.size_bytes),
                format_duration(clip.duration_secs)
            ))
            .size(12.5)
            .color(TEXT_SECONDARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .button(RichText::new("🗑 Delete").color(TEXT_SECONDARY))
                .clicked()
            {
                action = ViewerAction::DeleteClip;
            }
        });
    });

    ui.add_space(8.0);

    // Video preview stage (16:9 centered)
    let stage_h = (ui.available_height() * 0.48).clamp(200.0, 420.0);
    let stage_w = (stage_h * 16.0 / 9.0).min(ui.available_width());
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(stage_w, stage_h), egui::Sense::hover());
        ui.painter().rect_filled(rect, 8.0, BG_SURFACE);
        ui.painter()
            .rect_stroke(rect, 8.0, Stroke::new(1.0_f32, BORDER_SUBTLE), egui::StrokeKind::Inside);

        if let Some(tp) = &clip.thumbnail_path {
            if tp.exists() {
                let uri = format!("file://{}", tp.to_string_lossy().replace('\\', "/"));
                egui::Image::new(uri)
                    .fit_to_exact_size(rect.size())
                    .corner_radius(CornerRadius::same(8))
                    .paint_at(ui, rect);
            }
        }
    });

    ui.add_space(8.0);

    // Transport bar
    ui.horizontal(|ui| {
        let play_lbl = if state.playing { "⏸ Pause" } else { "▶ Play" };
        if ui.button(play_lbl).clicked() {
            state.playing = !state.playing;
        }
        if ui
            .selectable_label(state.looping, "🔁 Loop")
            .clicked()
        {
            state.looping = !state.looping;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!(
                    "{} / {} ({:.1}s trimmed)",
                    format_duration(state.playhead_secs),
                    format_duration(total_dur),
                    state.trimmed_duration()
                ))
                .monospace()
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
        });
    });

    ui.add_space(6.0);

    // Trim timeline strip
    Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("In").size(11.5).color(ACCENT_AMBER));
                ui.add(
                    egui::Slider::new(&mut state.trim_start_secs, 0.0..=(state.trim_end_secs - 0.2).max(0.0))
                        .show_value(true)
                        .suffix("s"),
                );
                ui.add_space(12.0);
                ui.label(RichText::new("Out").size(11.5).color(ACCENT_AMBER));
                ui.add(
                    egui::Slider::new(&mut state.trim_end_secs, (state.trim_start_secs + 0.2).min(total_dur)..=total_dur)
                        .show_value(true)
                        .suffix("s"),
                );
            });
        });

    ui.add_space(10.0);

    // Bottom 2-column strip: Audio Tracks (left) + Compress & Export (right)
    ui.columns(2, |cols| {
        // Left: Audio Tracks
        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(&mut cols[0], |ui| {
                ui.label(
                    RichText::new("AUDIO TRACKS")
                        .size(11.0)
                        .strong()
                        .color(TEXT_MUTED),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    let g_icon = if state.audio_mix.game_muted { "🔇" } else { "🔊" };
                    if ui.button(g_icon).clicked() {
                        state.audio_mix.game_muted = !state.audio_mix.game_muted;
                    }
                    ui.label(RichText::new("Game Audio").size(12.5).color(TEXT_PRIMARY));
                    ui.add(
                        egui::Slider::new(&mut state.audio_mix.game_gain, 0.0..=1.5)
                            .show_value(false),
                    );
                    ui.label(
                        RichText::new(format!("{:.0}%", state.audio_mix.game_gain * 100.0))
                            .monospace()
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                    paint_level_meter(ui, game_level, 96.0, 10.0);
                });

                ui.horizontal(|ui| {
                    let m_icon = if state.audio_mix.mic_muted { "🔇" } else { "🎙" };
                    if ui.button(m_icon).clicked() {
                        state.audio_mix.mic_muted = !state.audio_mix.mic_muted;
                    }
                    ui.label(RichText::new("Microphone").size(12.5).color(TEXT_PRIMARY));
                    ui.add(
                        egui::Slider::new(&mut state.audio_mix.mic_gain, 0.0..=1.5)
                            .show_value(false),
                    );
                    ui.label(
                        RichText::new(format!("{:.0}%", state.audio_mix.mic_gain * 100.0))
                            .monospace()
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                    paint_level_meter(ui, mic_level, 96.0, 10.0);
                });
            });

        // Right: Compress & Export
        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(&mut cols[1], |ui| {
                ui.label(
                    RichText::new("COMPRESS & EXPORT")
                        .size(11.0)
                        .strong()
                        .color(TEXT_MUTED),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    for (t, lbl) in [
                        (ExportTarget::Discord10Mb, "10 MB"),
                        (ExportTarget::Discord25Mb, "25 MB"),
                        (ExportTarget::Discord50Mb, "50 MB"),
                        (ExportTarget::CustomMb(100), "100 MB"),
                    ] {
                        let active = state.target == t;
                        let btn = egui::Button::new(
                            RichText::new(lbl)
                                .size(12.0)
                                .color(if active { ACCENT_AMBER } else { TEXT_SECONDARY }),
                        )
                        .fill(if active { BG_CANVAS } else { BG_CONTROL })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if active { ACCENT_AMBER } else { BORDER_SUBTLE },
                        ));
                        if ui.add(btn).clicked() {
                            state.target = t;
                        }
                    }
                });

                ui.add_space(6.0);
                let est_mb = state
                    .target
                    .target_mb()
                    .and_then(|mb| compute_target_bitrate_kbps(state.trimmed_duration(), mb, 128))
                    .map(|kbps| estimate_size_mb(state.trimmed_duration(), kbps, 128))
                    .unwrap_or(clip.size_bytes as f64 / (1024.0 * 1024.0));

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Est. {:.1} MB • {} • {}p{}",
                            est_mb,
                            encoder.display_name(),
                            clip.height,
                            clip.fps
                        ))
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let share_btn = egui::Button::new(
                            RichText::new("Prep & Share").strong().color(BG_CANVAS),
                        )
                        .fill(ACCENT_AMBER);
                        if ui.add(share_btn).clicked() {
                            action = ViewerAction::OpenPrepShare;
                        }
                        if ui.button("Save Trim").clicked() {
                            action = ViewerAction::SaveTrim;
                        }
                    });
                });
            });
    });

    if let Some(msg) = &state.status_message {
        ui.add_space(6.0);
        ui.label(RichText::new(msg).size(12.0).color(ACCENT_AMBER));
    }

    action
}
