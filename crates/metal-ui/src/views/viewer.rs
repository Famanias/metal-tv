use crate::audio_player::TrackMixer;
use crate::icons::{ghost_icon_button, paint_level_meter, VectorIcon};
use crate::jobs::Export;
use crate::theme::{
    format_bytes, mono, ACCENT_AMBER, BG_CANVAS, BG_HOVER, BG_SURFACE,
    BORDER_ACTIVE, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::player::ClipPlayer;
use crate::views::blur::{blur_card, show_blur_overlay, BlurUi};
use crate::views::editor::{
    editor_height, paint_frames, paint_playhead, paint_waveform, show_editor, show_markers, track_color, EditorUi,
    Scale,
};
use crate::views::library::get_or_load_thumbnail;
use crate::widgets::{
    combo, fit_text, paint_image_contain, paint_text_left, primary_button,
    secondary_button, section_label, segmented, segmented_fit,
};
use egui::{
    vec2, Align, Color32, CornerRadius, FontId, Layout, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, Ui, UiBuilder,
};
use metal_core::edit::{snap_to_frame, BlurBox, BlurPreset, EditList, FrameShape, Segment};
use metal_core::models::{AudioTrack, ClipMetadata, EncoderKind, ExportTarget, TrackKind};
use metal_ffmpeg::animation::{AnimationFormat, MAX_ANIMATION_SECS};
use metal_ffmpeg::render::fit;
use std::collections::HashMap;
use std::path::PathBuf;

/// What a press on the timeline grabbed. Held for the whole drag, so a fast pointer can't
/// slip off a trim handle and a scrub can't pick one up on the way past.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineDrag {
    TrimStart,
    TrimEnd,
    Playhead,
}

#[derive(Debug, Clone)]
pub struct ViewerState {
    pub clip_id: String,
    /// The clip's length, or 0 while that isn't known.
    pub clip_secs: f64,
    pub playhead_secs: f64,
    pub hover_secs: Option<f64>,
    pub trim_start_secs: f64,
    pub trim_end_secs: f64,
    pub playing: bool,
    pub looping: bool,
    /// Only for watching. Exports stay at normal speed.
    pub speed: f64,
    pub tracks: Vec<AudioTrack>,
    pub target: ExportTarget,
    pub frame: FrameShape,
    /// Cuts and blur, saved beside the clip. Its volumes and trim are only what was saved when the
    /// clip was opened, so Undo leaves them alone: `tracks` and `trim_*` are the current ones.
    pub edit: EditList,
    /// The edit as last saved. `None` if the saved one couldn't be read: it may hide something,
    /// so it isn't replaced until something is hidden again.
    pub saved_edit: Option<EditList>,
    pub undo: Vec<EditList>,
    pub editor: EditorUi,
    pub blur: BlurUi,
    /// The hidden parts and the moment the thumbnail was last made with. `None` asks for a new one.
    pub thumbnail_of: Option<(Vec<BlurBox>, Option<f64>)>,
    /// Last export of the edit as it is now.
    pub exported: Option<Export>,
    pub status_message: Option<String>,
    pub drag: Option<TimelineDrag>,
    pub title_draft: String,
    pub tag_draft: String,
    pub note_draft: String,
    /// The note as it was last read or saved. If the draft differs, it still has to be saved.
    pub note_saved: String,
    /// Saving the draft went wrong, so it isn't tried again on every frame.
    pub note_failed: bool,
}

impl ViewerState {
    pub fn for_clip(clip: &ClipMetadata) -> Self {
        let dur = clip.duration_secs.max(0.2);
        Self {
            clip_id: clip.id.clone(),
            clip_secs: clip.duration_secs,
            playhead_secs: 0.0,
            hover_secs: None,
            trim_start_secs: 0.0,
            trim_end_secs: dur,
            playing: true,
            looping: true,
            speed: 1.0,
            tracks: clip.tracks.clone(),
            target: ExportTarget::Discord20Mb,
            frame: FrameShape::Original,
            edit: EditList::default(),
            saved_edit: Some(EditList::default()),
            undo: Vec::new(),
            editor: EditorUi::default(),
            blur: BlurUi::default(),
            thumbnail_of: Some((Vec::new(), None)),
            exported: None,
            status_message: None,
            drag: None,
            title_draft: clip.title.clone(),
            tag_draft: String::new(),
            note_draft: clip.note.clone(),
            note_saved: clip.note.clone(),
            note_failed: false,
        }
    }

    pub fn trimmed_duration(&self) -> f64 {
        let (start, end) = self.range();
        (end - start).max(0.1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewerAction {
    None,
    TogglePlay,
    Seek(f64),
    SaveTrim,
    SaveAnimation(AnimationFormat),
    OpenPrepShare,
    AddClip,
    SavePresets,
}

pub fn format_timestamp_precise(secs: f64) -> String {
    let clamped = secs.max(0.0);
    let mins = (clamped / 60.0).floor() as u64;
    let rem = clamped - (mins as f64 * 60.0);
    format!("{mins:02}:{rem:05.2}")
}

/// Export sizes offered in the viewer and in Prep & Share.
pub const TARGET_OPTIONS: [(ExportTarget, &str); 5] = [
    (ExportTarget::Discord10Mb, "10 MB"),
    (ExportTarget::Discord20Mb, "20 MB"),
    (ExportTarget::Discord50Mb, "50 MB"),
    (ExportTarget::CustomMb(100), "100 MB"),
    (ExportTarget::Original, "Original"),
];

const SPEEDS: [f64; 5] = [0.25, 0.5, 1.0, 1.5, 2.0];

const GAP: f32 = 12.0;
const TRANSPORT_H: f32 = 40.0;
const TIMELINE_H: f32 = 64.0;
const TRACK_ROW_H: f32 = 30.0;
/// Height of the audio and export cards with two tracks or fewer.
const CARDS_H: f32 = 112.0;
const HANDLE_W: f32 = 10.0;

pub fn paint_panel(ui: &Ui, rect: Rect) {
    ui.painter().rect(
        rect,
        8.0,
        BG_SURFACE,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );
}

fn child(ui: &mut Ui, rect: Rect, layout: Layout) -> Ui {
    ui.new_child(UiBuilder::new().max_rect(rect).layout(layout))
}

/// Heights of the cards at the bottom and of the timeline above them.
fn panel_heights(state: &ViewerState) -> (f32, f32) {
    let extra_rows = state.tracks.len().saturating_sub(2) as f32;
    let timeline = match state.is_editing() {
        true => editor_height(state.tracks.len()),
        false => TIMELINE_H,
    };
    (CARDS_H + extra_rows * TRACK_ROW_H, timeline)
}

/// What the panels under the video leave for it.
pub fn video_room(state: &ViewerState, height: f32) -> f32 {
    let (cards, timeline) = panel_heights(state);
    height - cards - timeline - 2.0 * GAP - TRANSPORT_H
}

#[allow(clippy::too_many_arguments)]
pub fn show_viewer(
    ui: &mut Ui,
    ctx: &egui::Context,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    encoder: EncoderKind,
    exporting: bool,
    mixer: &TrackMixer,
    player: &mut ClipPlayer,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
    presets: &mut Vec<BlurPreset>,
) -> ViewerAction {
    let mut action = ViewerAction::None;
    let before = (state.trim_start_secs, state.trim_end_secs, state.tracks.clone());

    // The panels under the video have fixed heights; the video takes everything that's left.
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, Sense::hover());
    let (cards_h, timeline_h) = panel_heights(state);
    let cards = Rect::from_min_max(Pos2::new(area.left(), area.bottom() - cards_h), area.max);
    let timeline = Rect::from_min_size(
        Pos2::new(area.left(), cards.top() - GAP - timeline_h),
        vec2(area.width(), timeline_h),
    );
    let max_video_h = (timeline.top() - GAP - TRANSPORT_H - area.top()).max(48.0);
    let video_w = (max_video_h * 16.0 / 9.0).min(area.width()).round();
    let video_h = (video_w * 9.0 / 16.0).round().min(max_video_h);
    // Room for the controls below it. A low picture gets black sides instead.
    let video_w = video_w.max(600.0_f32.min(area.width()));
    let stage = Rect::from_min_size(
        Pos2::new((area.center().x - video_w * 0.5).round(), area.top()),
        vec2(video_w, video_h + TRANSPORT_H),
    );
    let video = Rect::from_min_size(stage.min, vec2(video_w, video_h));

    // Video
    paint_panel(ui, stage);
    let top = CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
    ui.painter().rect_filled(video, top, Color32::BLACK);
    let live_video = player.video_texture.clone();
    let still = match (&live_video, &clip.thumbnail_path) {
        (None, Some(path)) => get_or_load_thumbnail(ctx, thumbs, path),
        _ => None,
    };
    if let Some(tex) = live_video.as_ref().or(still) {
        paint_image_contain(ui, tex, video, top);
    }
    ui.painter().rect_stroke(
        stage,
        8.0,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );
    if state.blur.open {
        show_blur_overlay(ui, picture_rect(video, state, player), state);
    } else if ui
        .interact(video, ui.id().with("video_stage"), Sense::click())
        .clicked()
    {
        state.playing = !state.playing;
        action = ViewerAction::TogglePlay;
    }

    // Transport
    let bar = Rect::from_min_max(video.left_bottom(), stage.max).shrink2(vec2(8.0, 0.0));
    let mut bar_ui = child(ui, bar, Layout::left_to_right(Align::Center));
    transport(&mut bar_ui, clip, state, &mut action);

    let typing = ui.memory(|m| m.focused().is_some());
    if !typing && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
        state.undo();
    }
    if state.is_editing() {
        show_editor(ui, timeline, clip, state, player, &mut action);
    } else {
        show_timeline(ui, timeline, clip, state, player, &mut action);
    }

    // Audio and export
    let half = ((cards.width() - GAP) * 0.5).floor();
    let left = Rect::from_min_size(cards.min, vec2(half, cards_h));
    let right = Rect::from_min_max(Pos2::new(left.right() + GAP, cards.top()), cards.max);
    paint_panel(ui, left);
    paint_panel(ui, right);
    let column = Layout::top_down(Align::Min);
    let mut audio_ui = child(ui, left.shrink2(vec2(14.0, 12.0)), column);
    if state.blur.open {
        if blur_card(&mut audio_ui, &clip.game, state, presets) {
            action = ViewerAction::SavePresets;
        }
    } else {
        audio_card(&mut audio_ui, state, mixer);
    }
    let mut export_ui = child(ui, right.shrink2(vec2(14.0, 12.0)), column);
    export_card(&mut export_ui, clip, state, encoder, exporting, &mut action);

    if before != (state.trim_start_secs, state.trim_end_secs, state.tracks.clone()) {
        // An older export no longer sounds the same, or isn't the same stretch.
        state.exported = None;
    }
    action
}

/// Where the current part's own picture is inside the video area.
fn picture_rect(video: Rect, state: &ViewerState, player: &ClipPlayer) -> Rect {
    let inside = |area: Rect, size: (u32, u32)| {
        let shape = vec2(size.0 as f32, size.1 as f32);
        let scale = (area.width() / shape.x).min(area.height() / shape.y);
        Rect::from_center_size(area.center(), shape * scale)
    };
    let timeline = player.timeline();
    let canvas = timeline.canvas();
    let on_screen = inside(video, canvas);
    let part = metal_core::edit::locate(&timeline.segments, state.playhead_secs)
        .and_then(|(i, _)| timeline.sources.get(&timeline.segments[i].source));
    match part {
        Some(source) => {
            let (w, h) = fit(source.size, canvas);
            let scale = on_screen.width() / canvas.0 as f32;
            Rect::from_center_size(on_screen.center(), vec2(w as f32, h as f32) * scale)
        }
        None => on_screen,
    }
}

fn transport(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState, action: &mut ViewerAction) {
    let frame_step = 1.0 / f64::from(clip.fps.max(30));
    ui.spacing_mut().item_spacing.x = 4.0;

    let (icon, tip) = if state.playing {
        (VectorIcon::Pause, "Pause")
    } else {
        (VectorIcon::Play, "Play")
    };
    if ghost_icon_button(ui, icon, 28.0, TEXT_PRIMARY, BG_HOVER, tip).clicked() {
        state.playing = !state.playing;
        *action = ViewerAction::TogglePlay;
    }
    if ghost_icon_button(ui, VectorIcon::StepBack, 28.0, TEXT_SECONDARY, BG_HOVER, "Back one frame")
        .clicked()
    {
        state.playing = false;
        let back = snap_to_frame(state.playhead_secs - frame_step, clip.fps);
        state.playhead_secs = back.max(state.range().0);
        *action = ViewerAction::Seek(state.playhead_secs);
    }
    if ghost_icon_button(
        ui,
        VectorIcon::StepForward,
        28.0,
        TEXT_SECONDARY,
        BG_HOVER,
        "Forward one frame",
    )
    .clicked()
    {
        state.playing = false;
        let on = snap_to_frame(state.playhead_secs + frame_step, clip.fps);
        state.playhead_secs = on.min(state.range().1);
        *action = ViewerAction::Seek(state.playhead_secs);
    }
    let (loop_color, loop_tip) = if state.looping {
        (ACCENT_AMBER, "Loop trimmed range: on")
    } else {
        (TEXT_SECONDARY, "Loop trimmed range: off")
    };
    if ghost_icon_button(ui, VectorIcon::Loop, 28.0, loop_color, BG_HOVER, loop_tip).clicked() {
        state.looping = !state.looping;
    }
    combo("playback_speed", 73.0, &format!("{}x", state.speed))
        .show_ui(ui, |ui| {
            for speed in SPEEDS {
                ui.selectable_value(&mut state.speed, speed, format!("{speed}x"));
            }
        })
        .response
        .on_hover_text("Playback speed. Exports stay at normal speed.");
    ui.add_space(8.0);
    if !state.is_editing() {
        let tip = "Split, reorder and join clips";
        let cut = ghost_icon_button(ui, VectorIcon::Scissors, 28.0, TEXT_SECONDARY, BG_HOVER, tip);
        if cut.clicked() {
            state.start_editing(clip);
        }
    }
    let (color, tip) = match (state.blur.open, state.edit.blur.is_empty()) {
        (true, _) => (ACCENT_AMBER, "Finish hiding parts of the picture"),
        (_, false) => (ACCENT_AMBER, "Parts of the picture are hidden. Only exports can be shared."),
        _ => (TEXT_SECONDARY, "Hide parts of the picture"),
    };
    if ghost_icon_button(ui, VectorIcon::EyeOff, 28.0, color, BG_HOVER, tip).clicked() {
        state.blur.open = !state.blur.open;
        if state.blur.open && state.playing {
            state.playing = false;
            *action = ViewerAction::TogglePlay;
        }
    }

    let moment = state.moment_of(clip);
    ui.add_enabled_ui(moment.is_some(), |ui| {
        let tip = "Use as thumbnail";
        let pick = ghost_icon_button(ui, VectorIcon::Picture, 28.0, TEXT_SECONDARY, BG_HOVER, tip)
            .on_disabled_hover_text("This part is from another clip");
        if pick.clicked() {
            state.edit.thumbnail_at = moment;
            state.thumbnail_of = None;
        }
    });

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_space(6.0);
        ui.spacing_mut().item_spacing.x = 8.0;
        let full = clip.duration_secs.max(0.2);
        let total = if state.is_editing() { state.trimmed_duration() } else { full };
        // In a small window the times matter more than how long the trim is.
        let roomy = ui.available_width() > 275.0;
        let mut readout = |text: String, color| {
            let g = fit_text(ui, &text, mono(12.0), color, ui.available_width());
            let (r, _) = ui.allocate_exact_size(vec2(g.size().x, 20.0), Sense::hover());
            paint_text_left(ui, g, r.left(), r.center().y);
        };
        if roomy && state.trimmed_duration() < total - 0.05 {
            readout(format!("({:.1}s trimmed)", state.trimmed_duration()), TEXT_MUTED);
        }
        readout(format!("/ {}", format_timestamp_precise(total)), TEXT_SECONDARY);
        readout(format_timestamp_precise(state.playhead_secs), TEXT_PRIMARY);
    });
}

fn show_timeline(
    ui: &mut Ui,
    panel: Rect,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    player: &mut ClipPlayer,
    action: &mut ViewerAction,
) {
    let total = clip.duration_secs.max(0.2);
    paint_panel(ui, panel);
    // Handles sit outside the kept range, so leave them room at both ends of the strip.
    let strip = panel.shrink2(vec2(8.0 + HANDLE_W, 8.0));
    let resp = ui.interact(
        strip.expand2(vec2(HANDLE_W, 4.0)),
        ui.id().with("trim_timeline"),
        Sense::click_and_drag(),
    );
    let x_of = |secs: f64| strip.left() + (secs / total).clamp(0.0, 1.0) as f32 * strip.width();
    let secs_at =
        |x: f32| f64::from(((x - strip.left()) / strip.width().max(1.0)).clamp(0.0, 1.0)) * total;

    // Input first, so what's painted below is never a frame behind the pointer.
    let near = |x: f32| {
        let (from_in, from_out) = (
            (x - (x_of(state.trim_start_secs) - HANDLE_W * 0.5)).abs(),
            (x - (x_of(state.trim_end_secs) + HANDLE_W * 0.5)).abs(),
        );
        if from_in.min(from_out) > 12.0 {
            TimelineDrag::Playhead
        } else if from_in <= from_out {
            TimelineDrag::TrimStart
        } else {
            TimelineDrag::TrimEnd
        }
    };
    if resp.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin());
        state.drag = origin.map(|p| near(p.x));
    }
    let hover_target = resp.hover_pos().map(|p| near(p.x));
    if (resp.dragged() || resp.clicked()) && strip.width() > 1.0 {
        if let Some(pos) = resp.interact_pointer_pos() {
            let secs = secs_at(pos.x);
            let target = if resp.clicked() {
                TimelineDrag::Playhead
            } else {
                state.drag.unwrap_or(TimelineDrag::Playhead)
            };
            match target {
                TimelineDrag::TrimStart => {
                    state.trim_start_secs = secs.min(state.trim_end_secs - 0.2).max(0.0);
                    if state.playhead_secs < state.trim_start_secs {
                        state.playhead_secs = state.trim_start_secs;
                        *action = ViewerAction::Seek(state.playhead_secs);
                    }
                }
                TimelineDrag::TrimEnd => {
                    state.trim_end_secs = secs.max(state.trim_start_secs + 0.2).min(total);
                    if state.playhead_secs > state.trim_end_secs {
                        state.playhead_secs = state.trim_end_secs;
                        *action = ViewerAction::Seek(state.playhead_secs);
                    }
                }
                TimelineDrag::Playhead => {
                    state.playhead_secs = secs;
                    *action = ViewerAction::Seek(secs);
                }
            }
        }
    }
    if resp.drag_stopped() && state.drag.take() == Some(TimelineDrag::Playhead) {
        *action = ViewerAction::Seek(state.playhead_secs);
    }
    let grabbed = state.drag.or(hover_target);
    if matches!(grabbed, Some(TimelineDrag::TrimStart | TimelineDrag::TrimEnd)) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }

    let scale = Scale { area: strip, start: 0.0, secs: total };
    let whole = Segment::new(&clip.file_path, 0.0, total);
    paint_frames(ui, player, scale, 0.0, &whole);
    let sound = strip.with_min_y(strip.bottom() - 18.0);
    ui.painter().rect_filled(sound, 0.0, Color32::from_black_alpha(130));
    let heard: Vec<TrackKind> =
        state.tracks.iter().filter(|t| t.volume() > 0.0).map(|t| t.kind).collect();
    let color = Color32::from_white_alpha(190);
    paint_waveform(ui, player, scale, 0.0, &whole, sound, &heard, color);

    let (in_x, out_x) = (x_of(state.trim_start_secs), x_of(state.trim_end_secs));
    let p = ui.painter();
    let shade = Color32::from_rgba_unmultiplied(0x0E, 0x0F, 0x12, 185);
    if in_x > strip.left() {
        let r = Rect::from_min_max(strip.min, Pos2::new(in_x, strip.bottom()));
        p.rect_filled(r, 0.0, shade);
    }
    if out_x < strip.right() {
        let r = Rect::from_min_max(Pos2::new(out_x, strip.top()), strip.max);
        p.rect_filled(r, 0.0, shade);
    }

    // Kept range: bars above and below joined to a grip at each end.
    for y in [strip.top() - 2.0, strip.bottom()] {
        let r = Rect::from_min_max(Pos2::new(in_x, y), Pos2::new(out_x, y + 2.0));
        p.rect_filled(r, 0.0, ACCENT_AMBER);
    }
    let start_grip = Rect::from_min_max(
        Pos2::new(in_x - HANDLE_W, strip.top() - 2.0),
        Pos2::new(in_x, strip.bottom() + 2.0),
    );
    let end_grip = Rect::from_min_max(
        Pos2::new(out_x, strip.top() - 2.0),
        Pos2::new(out_x + HANDLE_W, strip.bottom() + 2.0),
    );
    p.rect_filled(start_grip, CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, ACCENT_AMBER);
    p.rect_filled(end_grip, CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 }, ACCENT_AMBER);
    for grip in [start_grip, end_grip] {
        for dx in [-1.5, 1.5] {
            let x = grip.center().x + dx;
            let y = grip.center().y;
            p.vline(x, (y - 6.0)..=(y + 6.0), Stroke::new(1.0_f32, BG_CANVAS));
        }
    }

    let playhead = x_of(state.playhead_secs);
    show_markers(ui, scale, strip.top() + 12.0, clip, state, action);
    paint_playhead(ui, playhead, strip.top(), strip.bottom());

    // Time under the pointer. Hovering never moves the playhead.
    state.hover_secs = None;
    if let Some(pos) = resp.hover_pos() {
        let secs = secs_at(pos.x);
        state.hover_secs = Some(secs);
        let x = x_of(secs);
        let text = format_timestamp_precise(secs);
        let text = fit_text(ui, &text, mono(11.0), TEXT_PRIMARY, 260.0);
        let tip_w = (text.size().x + 16.0).max(72.0);
        let p = ui.painter();
        p.vline(
            x,
            strip.y_range(),
            Stroke::new(1.0_f32, Color32::from_white_alpha(140)),
        );
        let tip = Rect::from_center_size(
            Pos2::new(
                x.clamp(panel.left() + tip_w * 0.5, panel.right() - tip_w * 0.5),
                panel.top() - 13.0,
            ),
            vec2(tip_w, 20.0),
        );
        p.rect(
            tip,
            4.0,
            BG_CANVAS,
            Stroke::new(1.0_f32, BORDER_ACTIVE),
            StrokeKind::Inside,
        );
        let left = tip.center().x - text.size().x * 0.5;
        paint_text_left(ui, text, left, tip.center().y);
    }
}

fn track_row(ui: &mut Ui, track: &mut AudioTrack, level: f32, tint: Color32) {
    let label = track.kind.label();
    let icons = match track.kind {
        TrackKind::Mic => (VectorIcon::Mic, VectorIcon::MicMuted),
        _ => (VectorIcon::Speaker, VectorIcon::SpeakerMuted),
    };
    let AudioTrack { gain, muted, .. } = track;
    ui.horizontal(|ui| {
        ui.set_height(28.0);
        let (icon, tip) = if *muted {
            (icons.1, format!("Unmute {label}"))
        } else {
            (icons.0, format!("Mute {label}"))
        };
        if ghost_icon_button(ui, icon, 28.0, tint, BG_HOVER, &tip).clicked() {
            *muted = !*muted;
        }
        let color = if *muted { TEXT_MUTED } else { TEXT_PRIMARY };
        let (r, _) = ui.allocate_exact_size(vec2(82.0, 28.0), Sense::hover());
        let g = fit_text(ui, label, FontId::proportional(13.0), color, r.width());
        paint_text_left(ui, g, r.left(), r.center().y);

        // Slider and meter share whatever the fixed columns leave.
        let rest = (ui.available_width() - 44.0 - 3.0 * 8.0).max(60.0);
        ui.scope(|ui| {
            ui.spacing_mut().slider_width = (rest * 0.5).min(220.0);
            ui.visuals_mut().selection.bg_fill = if *muted { BORDER_ACTIVE } else { ACCENT_AMBER };
            ui.spacing_mut().interact_size.y = 18.0;
            let slider = ui.add(
                egui::Slider::new(gain, 0.0..=1.5)
                    .show_value(false)
                    .trailing_fill(true),
            );
            // egui fills the knob with the rail colour; cover it with a solid one.
            let knob_r = slider.rect.height() / 2.5;
            let range = slider.rect.x_range().shrink(knob_r);
            let x = egui::lerp(range.min..=range.max, (*gain / 1.5).clamp(0.0, 1.0));
            let knob = if ui.is_enabled() && !*muted { TEXT_PRIMARY } else { TEXT_MUTED };
            let r = if slider.hovered() || slider.dragged() || slider.has_focus() { 8.5 } else { 7.5 };
            ui.painter()
                .circle_filled(Pos2::new(x, slider.rect.center().y), r, knob);
        });
        let (r, _) = ui.allocate_exact_size(vec2(40.0, 28.0), Sense::hover());
        let value = if *muted { "Muted".to_owned() } else { format!("{:.0}%", *gain * 100.0) };
        let g = fit_text(ui, &value, mono(11.5), TEXT_SECONDARY, r.width());
        paint_text_left(ui, g, r.left(), r.center().y);
        let meter_w = ui.available_width().clamp(0.0, 260.0);
        if meter_w >= 16.0 {
            paint_level_meter(ui, if *muted { 0.0 } else { level }, meter_w, 10.0);
        }
    });
}

fn audio_card(ui: &mut Ui, state: &mut ViewerState, mixer: &TrackMixer) {
    section_label(ui, "AUDIO TRACKS");
    ui.spacing_mut().item_spacing.y = 2.0;
    if state.tracks.is_empty() {
        ui.label("This video has no sound.");
    }
    let editing = state.is_editing();
    for (i, track) in state.tracks.iter_mut().enumerate() {
        // The colour of its waveform in the editor.
        let tint = if editing { track_color(track.kind) } else { TEXT_SECONDARY };
        track_row(ui, track, mixer.peak(i), tint);
    }
}

fn export_card(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    encoder: EncoderKind,
    exporting: bool,
    action: &mut ViewerAction,
) {
    section_label(ui, "COMPRESS & EXPORT");
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.horizontal(|ui| {
        let targets_max_w = (ui.available_width() - 60.0).max(160.0);
        if let Some(target) = segmented_fit(ui, &TARGET_OPTIONS, Some(state.target), targets_max_w) {
            state.target = target;
        }
        frame_toggle(ui, &mut state.frame);
    });

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if primary_button(ui, "Prep & Share").clicked() {
            *action = ViewerAction::OpenPrepShare;
        }
        ui.add_enabled_ui(!exporting, |ui| {
            let label = match (exporting, state.is_editing()) {
                (true, _) => "Saving...",
                (_, true) => "Save Edit",
                _ => "Save Trim",
            };
            if secondary_button(ui, label).clicked() {
                *action = ViewerAction::SaveTrim;
            }
            animation_menu(ui, state, action);
        });

        // The left side reports the last export, or the estimate when there's nothing to report.
        let (text, color) = match &state.status_message {
            Some(msg) => (msg.clone(), ACCENT_AMBER),
            None => {
                let secs = state.trimmed_duration();
                let est = size_estimate(clip, secs, state.target);
                let name = encoder.display_name();
                let mut text = format!("{est} • {name} • {}", output_label(clip, state.frame));
                if !state.edit.blur.is_empty() {
                    text = format!("Parts hidden • {text}");
                }
                (text, TEXT_SECONDARY)
            }
        };
        let (r, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let g = fit_text(ui, &text, mono(11.0), color, r.width() - 8.0);
        let elided = g.elided;
        paint_text_left(ui, g, r.left(), r.center().y);
        if elided {
            resp.on_hover_text(text);
        }
    });
}

fn animation_menu(ui: &mut Ui, state: &ViewerState, action: &mut ViewerAction) {
    let popup = ui.id().with("animation_menu");
    let resp = secondary_button(ui, "GIF");
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    let above = egui::AboveOrBelow::Above;
    let close = egui::PopupCloseBehavior::CloseOnClick;
    egui::popup_above_or_below_widget(ui, popup, &resp, above, close, |ui| {
        ui.set_min_width(230.0);
        for (format, text) in [
            (AnimationFormat::Webp, "Copy as WebP (small)"),
            (AnimationFormat::Gif, "Copy as GIF (works everywhere)"),
        ] {
            if ui.button(text).clicked() {
                *action = ViewerAction::SaveAnimation(format);
            }
        }
        let note = if state.trimmed_duration() > MAX_ANIMATION_SECS {
            format!("Only the first {MAX_ANIMATION_SECS:.0} seconds. No sound.")
        } else {
            "No sound.".to_owned()
        };
        crate::widgets::hint(ui, &note);
    });
}

/// One click for a vertical video, another to go back.
pub fn frame_toggle(ui: &mut Ui, frame: &mut FrameShape) {
    let picked = segmented(ui, &[(FrameShape::Vertical, "9:16")], Some(*frame));
    if picked.is_some() {
        *frame = match frame {
            FrameShape::Original => FrameShape::Vertical,
            FrameShape::Vertical => FrameShape::Original,
        };
    }
}

pub fn output_label(clip: &ClipMetadata, frame: FrameShape) -> String {
    match frame {
        FrameShape::Original => format!("{}p{}", clip.height, clip.fps),
        FrameShape::Vertical => format!("1080x1920 {} fps", clip.fps),
    }
}

/// Expected export size. A size target is a ceiling, not a prediction: simple footage comes out
/// far smaller.
pub fn size_estimate(clip: &ClipMetadata, secs: f64, target: ExportTarget) -> String {
    match target.target_mb() {
        Some(mb) => format!("Up to {mb} MB"),
        None => {
            let share = (secs / clip.duration_secs.max(0.1)).clamp(0.0, 1.0);
            let bytes = (clip.size_bytes as f64 * share) as u64;
            format!("About {}", format_bytes(bytes))
        }
    }
}
