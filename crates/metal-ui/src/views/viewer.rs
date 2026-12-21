use crate::icons::{icon_button, paint_level_meter, VectorIcon};
use crate::theme::{
    format_bytes, format_duration, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, BORDER_SUBTLE,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::library::get_or_load_thumbnail;
use egui::{Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, Stroke, TextureHandle, Ui};
use metal_core::bitrate::{compute_target_bitrate_kbps, estimate_size_mb};
use metal_core::models::{AudioMix, ClipMetadata, EncoderKind, ExportTarget};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct ViewerState {
    pub clip_id: String,
    pub playhead_secs: f64,
    pub hover_secs: Option<f64>,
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
        let dur = clip.duration_secs.max(0.2);
        Self {
            clip_id: clip.id.clone(),
            playhead_secs: 0.0,
            hover_secs: None,
            trim_start_secs: 0.0,
            trim_end_secs: dur,
            playing: true,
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewerAction {
    None,
    TogglePlay,
    Seek(f64),
    SaveTrim,
    OpenPrepShare,
    DeleteClip,
}

fn format_timestamp_precise(secs: f64) -> String {
    let clamped = secs.max(0.0);
    let mins = (clamped / 60.0).floor() as u64;
    let rem = clamped - (mins as f64 * 60.0);
    format!("{mins:02}:{rem:05.2}")
}

#[allow(clippy::too_many_arguments)]
pub fn show_viewer(
    ui: &mut Ui,
    ctx: &egui::Context,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    encoder: EncoderKind,
    game_level: f32,
    mic_level: f32,
    live_video: Option<&TextureHandle>,
    filmstrip: &[TextureHandle],
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
) -> ViewerAction {
    let mut action = ViewerAction::None;
    let total_dur = clip.duration_secs.max(0.2);
    let frame_step = 1.0 / f64::from(clip.fps.max(30));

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
            if icon_button(ui, VectorIcon::Trash, 28.0, false, "Delete clip").clicked() {
                action = ViewerAction::DeleteClip;
            }
        });
    });

    ui.add_space(6.0);

    // Live 16:9 video preview stage (fills available height cleanly)
    let stage_h = (ui.available_height() * 0.56).clamp(240.0, 480.0);
    let stage_w = (stage_h * 16.0 / 9.0).min(ui.available_width());
    ui.vertical_centered(|ui| {
        let (rect, stage_resp) =
            ui.allocate_exact_size(egui::vec2(stage_w, stage_h), egui::Sense::click());
        ui.painter().rect_filled(rect, 8.0, BG_SURFACE);

        let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
        if let Some(tex) = live_video {
            ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
        } else if let Some(tp) = &clip.thumbnail_path {
            if let Some(tex) = get_or_load_thumbnail(ctx, thumbs, tp) {
                ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
            }
        }
        ui.painter().rect_stroke(
            rect,
            8.0,
            Stroke::new(1.0_f32, BORDER_SUBTLE),
            egui::StrokeKind::Inside,
        );
        if stage_resp.clicked() {
            state.playing = !state.playing;
            action = ViewerAction::TogglePlay;
        }
    });

    ui.add_space(8.0);

    // Transport bar (Play/Pause, Frame Back, Frame Forward, Loop)
    ui.horizontal(|ui| {
        let play_icon = if state.playing {
            VectorIcon::Pause
        } else {
            VectorIcon::Play
        };
        if icon_button(ui, play_icon, 28.0, state.playing, "Play / Pause").clicked() {
            state.playing = !state.playing;
            action = ViewerAction::TogglePlay;
        }
        if icon_button(ui, VectorIcon::StepBack, 28.0, false, "Frame Back (-1 frame)").clicked() {
            state.playing = false;
            state.playhead_secs = (state.playhead_secs - frame_step).max(state.trim_start_secs);
            action = ViewerAction::Seek(state.playhead_secs);
        }
        if icon_button(ui, VectorIcon::StepForward, 28.0, false, "Frame Forward (+1 frame)").clicked()
        {
            state.playing = false;
            state.playhead_secs = (state.playhead_secs + frame_step).min(state.trim_end_secs);
            action = ViewerAction::Seek(state.playhead_secs);
        }
        if icon_button(ui, VectorIcon::Loop, 28.0, state.looping, "Loop Trim Range").clicked() {
            state.looping = !state.looping;
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!(
                    "{} / {} ({:.1}s trimmed)",
                    format_timestamp_precise(state.playhead_secs),
                    format_duration(total_dur),
                    state.trimmed_duration()
                ))
                .monospace()
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
        });
    });

    ui.add_space(8.0);

    // Interactive filmstrip + trim timeline with click/drag seek & hover hairline tooltip
    let timeline_h = 56.0_f32;
    let (tl_rect, tl_resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), timeline_h),
        egui::Sense::click_and_drag(),
    );
    let p = ui.painter();
    p.rect_filled(tl_rect, 6.0, BG_SURFACE);

    // Draw real filmstrip thumbnails edge-to-edge (or subtle dark slots while loading)
    if !filmstrip.is_empty() {
        let count = filmstrip.len();
        let cell_w = tl_rect.width() / count as f32;
        let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
        for (i, tex) in filmstrip.iter().enumerate() {
            let x = tl_rect.left() + i as f32 * cell_w;
            let cell_r = Rect::from_min_size(
                Pos2::new(x, tl_rect.top() + 2.0),
                egui::vec2(cell_w, timeline_h - 4.0),
            );
            p.image(tex.id(), cell_r, uv, Color32::WHITE);
        }
    } else {
        let cells = 9usize;
        let cell_w = tl_rect.width() / cells as f32;
        for i in 0..cells {
            let cx = tl_rect.left() + i as f32 * cell_w;
            let cell_r = Rect::from_min_size(
                Pos2::new(cx + 1.0, tl_rect.top() + 3.0),
                egui::vec2(cell_w - 2.0, timeline_h - 6.0),
            );
            p.rect_filled(cell_r, 2.0, Color32::from_rgb(0x1B, 0x1E, 0x26));
        }
    }

    p.rect_stroke(
        tl_rect,
        6.0,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let in_frac = (state.trim_start_secs / total_dur).clamp(0.0, 1.0) as f32;
    let out_frac = (state.trim_end_secs / total_dur).clamp(0.0, 1.0) as f32;
    let ph_frac = (state.playhead_secs / total_dur).clamp(0.0, 1.0) as f32;

    let in_x = tl_rect.left() + in_frac * tl_rect.width();
    let out_x = tl_rect.left() + out_frac * tl_rect.width();
    let ph_x = tl_rect.left() + ph_frac * tl_rect.width();

    // Dimmed regions outside trim range
    if in_x > tl_rect.left() {
        p.rect_filled(
            Rect::from_min_max(tl_rect.min, Pos2::new(in_x, tl_rect.bottom())),
            0.0,
            Color32::from_rgba_unmultiplied(0x0E, 0x0F, 0x12, 175),
        );
    }
    if out_x < tl_rect.right() {
        p.rect_filled(
            Rect::from_min_max(Pos2::new(out_x, tl_rect.top()), tl_rect.max),
            0.0,
            Color32::from_rgba_unmultiplied(0x0E, 0x0F, 0x12, 175),
        );
    }

    // Active trim border + amber handles
    let active_r = Rect::from_min_max(
        Pos2::new(in_x, tl_rect.top()),
        Pos2::new(out_x, tl_rect.bottom()),
    );
    p.rect_stroke(
        active_r,
        2.0,
        Stroke::new(2.0_f32, ACCENT_AMBER),
        egui::StrokeKind::Inside,
    );

    let left_handle =
        Rect::from_center_size(Pos2::new(in_x, tl_rect.center().y), egui::vec2(10.0, timeline_h));
    let right_handle =
        Rect::from_center_size(Pos2::new(out_x, tl_rect.center().y), egui::vec2(10.0, timeline_h));
    p.rect_filled(left_handle, 3.0, ACCENT_AMBER);
    p.rect_filled(right_handle, 3.0, ACCENT_AMBER);

    // Playhead line
    p.line_segment(
        [
            Pos2::new(ph_x, tl_rect.top()),
            Pos2::new(ph_x, tl_rect.bottom()),
        ],
        Stroke::new(2.0_f32, TEXT_PRIMARY),
    );

    // Hover vertical hairline + floating timestamp pill (does NOT mutate playhead_secs)
    state.hover_secs = None;
    if tl_resp.hovered() && tl_rect.width() > 1.0 {
        if let Some(pos) = tl_resp.hover_pos() {
            let frac = ((pos.x - tl_rect.left()) / tl_rect.width()).clamp(0.0, 1.0) as f64;
            let h_secs = frac * total_dur;
            state.hover_secs = Some(h_secs);

            p.line_segment(
                [
                    Pos2::new(pos.x, tl_rect.top()),
                    Pos2::new(pos.x, tl_rect.bottom()),
                ],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0xF1, 0xF3, 0xF5, 160)),
            );

            let tip_text = format_timestamp_precise(h_secs);
            let tip_w = 64.0_f32;
            let tip_x = (pos.x - tip_w * 0.5).clamp(tl_rect.left(), tl_rect.right() - tip_w);
            let tip_r = Rect::from_min_size(
                Pos2::new(tip_x, tl_rect.top() - 22.0),
                egui::vec2(tip_w, 18.0),
            );
            p.rect_filled(tip_r, 4.0, Color32::from_rgba_unmultiplied(0x12, 0x14, 0x19, 240));
            p.rect_stroke(
                tip_r,
                4.0,
                Stroke::new(1.0_f32, BORDER_SUBTLE),
                egui::StrokeKind::Inside,
            );
            p.text(
                tip_r.center(),
                egui::Align2::CENTER_CENTER,
                tip_text,
                egui::FontId::monospace(10.5),
                TEXT_PRIMARY,
            );
        }
    }

    // Click or drag to seek / adjust trim handles
    if (tl_resp.dragged() || tl_resp.clicked()) && tl_rect.width() > 1.0 {
        if let Some(pos) = tl_resp.interact_pointer_pos() {
            let frac = ((pos.x - tl_rect.left()) / tl_rect.width()).clamp(0.0, 1.0) as f64;
            let secs = frac * total_dur;
            let dist_in = (pos.x - in_x).abs();
            let dist_out = (pos.x - out_x).abs();
            if tl_resp.dragged() && dist_in < 14.0 && dist_in <= dist_out {
                state.trim_start_secs = secs.min(state.trim_end_secs - 0.2).max(0.0);
                if state.playhead_secs < state.trim_start_secs {
                    state.playhead_secs = state.trim_start_secs;
                    action = ViewerAction::Seek(state.playhead_secs);
                }
            } else if tl_resp.dragged() && dist_out < 14.0 {
                state.trim_end_secs = secs.max(state.trim_start_secs + 0.2).min(total_dur);
                if state.playhead_secs > state.trim_end_secs {
                    state.playhead_secs = state.trim_end_secs;
                    action = ViewerAction::Seek(state.playhead_secs);
                }
            } else {
                state.playhead_secs = secs.clamp(0.0, total_dur);
                action = ViewerAction::Seek(state.playhead_secs);
            }
        }
    }

    ui.add_space(10.0);

    // Bottom 2-column strip: Audio Tracks (left) + Compress & Export (right)
    ui.columns(2, |cols| {
        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(&mut cols[0], |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("AUDIO TRACKS")
                        .size(11.0)
                        .strong()
                        .color(TEXT_MUTED),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    let g_icon = if state.audio_mix.game_muted {
                        VectorIcon::SpeakerMuted
                    } else {
                        VectorIcon::Speaker
                    };
                    if icon_button(ui, g_icon, 24.0, false, "Mute Game Audio").clicked() {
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
                    paint_level_meter(ui, game_level, 110.0, 10.0);
                });

                ui.horizontal(|ui| {
                    let m_icon = if state.audio_mix.mic_muted {
                        VectorIcon::MicMuted
                    } else {
                        VectorIcon::Mic
                    };
                    if icon_button(ui, m_icon, 24.0, false, "Mute Microphone").clicked() {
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
                    paint_level_meter(ui, mic_level, 110.0, 10.0);
                });
            });

        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(&mut cols[1], |ui| {
                ui.set_min_width(ui.available_width());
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
                        (ExportTarget::Original, "Orig"),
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
