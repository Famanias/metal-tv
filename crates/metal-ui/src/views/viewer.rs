use crate::audio_player::TrackMixer;
use crate::icons::{ghost_icon_button, paint_icon, paint_level_line, VectorIcon};
use crate::jobs::Export;
use crate::theme::{
    format_bytes, mono, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_HOVER, BG_SURFACE, BORDER_ACTIVE,
    TEXT_FAINT, TEXT_MUTED, TEXT_ON_PICTURE, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::player::ClipPlayer;
use crate::views::blur::{blur_card, show_blur_overlay, BlurUi};
use crate::views::details::{show_details, DetailsAction};
use crate::views::editor::{
    editor_height, paint_frames, paint_playhead, paint_waveform, show_editor, show_markers, track_color, EditorUi,
    Scale,
};
use crate::views::library::get_or_load_thumbnail;
use crate::views::titlebar::TITLEBAR_H;
use crate::widgets::{
    combo, combo_width, fit_text, paint_focus, paint_image_contain, paint_text_left, primary_button,
    secondary_button, section_label,
};
use egui::{
    vec2, Align, Color32, CornerRadius, FontId, Layout, Pos2, Rect, Sense, Stroke, TextureHandle, Ui,
    UiBuilder, Vec2,
};
use crate::window_resize::EDGE_CLEARANCE;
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
    format!("{mins}:{rem:05.2}")
}

/// Export sizes offered in the viewer and in the Share panel.
pub const TARGET_OPTIONS: [(ExportTarget, &str); 5] = [
    (ExportTarget::Discord10Mb, "10 MB"),
    (ExportTarget::Discord20Mb, "20 MB"),
    (ExportTarget::Discord50Mb, "50 MB"),
    (ExportTarget::CustomMb(100), "100 MB"),
    (ExportTarget::Original, "Original"),
];

const SPEEDS: [f64; 5] = [0.25, 0.5, 1.0, 1.5, 2.0];

const TRANSPORT_H: f32 = 44.0;
/// The strip of pictures, the sound below it, and the room for bookmarks and the playhead above.
const FILM_H: f32 = 62.0;
const WAVE_H: f32 = 26.0;
const TIMELINE_TOP: f32 = 10.0;
const TRACK_ROW_H: f32 = 34.0;
const BLUR_H: f32 = 68.0;
const HANDLE_W: f32 = 12.0;

fn child(ui: &mut Ui, rect: Rect, layout: Layout) -> Ui {
    ui.new_child(UiBuilder::new().max_rect(rect).layout(layout))
}

/// Where everything goes.
struct Places {
    video: Rect,
    /// The title and everything else about the clip.
    details: Rect,
    timeline: Rect,
    controls: Rect,
    /// The sounds, or the tools for hiding parts of the picture.
    bottom: Rect,
    tracks_per_row: usize,
}

/// The video touches the top and the right edge, and is never cropped: what's cut off couldn't be
/// hidden or judged. The title gets the room that leaves at the left, or below in a tall window.
fn places(area: Rect, state: &ViewerState) -> Places {
    let margin = if area.width() < 1000.0 { 20.0 } else { 32.0 };
    let low = area.height() < 640.0;
    let gap = if low { 4.0 } else { 8.0 };
    let tracks_per_row = if area.width() < 700.0 { 2 } else { 3 };
    let bottom_h = if state.blur.open {
        BLUR_H
    } else {
        state.tracks.len().div_ceil(tracks_per_row).max(1) as f32 * TRACK_ROW_H
    };
    let timeline_h = match state.is_editing() {
        true => editor_height(state.tracks.len()),
        false if low => TIMELINE_TOP + (FILM_H + WAVE_H) * 0.7,
        false => TIMELINE_TOP + FILM_H + WAVE_H,
    };
    let inner = area.shrink2(vec2(margin, 0.0));
    let row = |bottom: f32, h: f32| Rect::from_min_max(Pos2::new(inner.left(), bottom - h), Pos2::new(inner.right(), bottom));
    let bottom = row(area.bottom() - gap * 1.5, bottom_h);
    let controls = row(bottom.top() - gap * 0.5, TRANSPORT_H);
    let timeline = row(controls.top() - gap * 0.5, timeline_h);

    let stage = area.with_max_y((timeline.top() - gap).max(area.top() + 48.0));
    // While parts are being hidden, none of the picture may be out of reach under the title bar.
    let video_top = area.top() + if state.blur.open { TITLEBAR_H } else { 0.0 };
    let stage_h = stage.bottom() - video_top;
    let beside = (area.width() * 0.24).clamp(224.0, 460.0);
    let shaped = |w: f32| vec2(w.round(), (w * 9.0 / 16.0).round());
    let at_side = shaped((stage_h * 16.0 / 9.0).min(area.width() - beside));
    let corner = |size: Vec2| Rect::from_min_size(Pos2::new(area.right() - size.x, video_top), size);
    let (video, details) = if at_side.y > stage_h * 0.72 {
        let video = corner(at_side);
        (video, stage.with_max_x(video.left() - 24.0).with_min_y(stage.top() + TITLEBAR_H))
    } else {
        let video = corner(shaped(((stage_h - 190.0) * 16.0 / 9.0).min(area.width())));
        (video, stage.with_min_y(video.bottom() + 8.0))
    };
    let details = details.with_min_x(inner.left()).with_max_x(details.right().min(inner.right()));
    Places { video, details, timeline, controls, bottom, tracks_per_row }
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
) -> (ViewerAction, Option<DetailsAction>) {
    let mut action = ViewerAction::None;
    let before = (state.trim_start_secs, state.trim_end_secs, state.tracks.clone());

    // The controls under the video have fixed heights; the video takes everything that's left.
    let area = ui.max_rect();
    ui.allocate_rect(area, Sense::hover());
    let Places { video, details, timeline, controls, bottom, tracks_per_row } = places(area, state);

    // Video
    ui.painter().rect_filled(video, 0.0, Color32::BLACK);
    if let Some(tex) = clip_picture(ctx, clip, player, thumbs) {
        paint_image_contain(ui, &tex, video, CornerRadius::ZERO);
    }
    if state.blur.open {
        show_blur_overlay(ui, picture_rect(video, state, player), state);
    } else if ui
        // The window is resized at its edges, which the video touches, and moved by its title bar.
        .interact(
            Rect::from_min_max(video.min + vec2(0.0, TITLEBAR_H), video.max - vec2(EDGE_CLEARANCE, 0.0)), egui::Id::new(VIDEO),
            Sense::click(),
        )
        .clicked()
    {
        state.playing = !state.playing;
        action = ViewerAction::TogglePlay;
    }
    let about = show_details(ui, clip, state, details);

    control_row(ui, controls, clip, state, encoder, exporting, &mut action);

    let typing = ui.memory(|m| m.focused().is_some());
    if !typing && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
        state.undo();
    }
    if state.is_editing() {
        show_editor(ui, timeline, clip, state, player, &mut action);
    } else {
        show_timeline(ui, timeline, clip, state, player, &mut action);
    }

    if state.blur.open {
        let mut tools = child(ui, bottom, Layout::top_down(Align::Min));
        if blur_card(&mut tools, &clip.game, state, presets) {
            action = ViewerAction::SavePresets;
        }
    } else {
        show_sounds(ui, bottom, tracks_per_row, state, mixer);
    }

    if before != (state.trim_start_secs, state.trim_end_secs, state.tracks.clone()) {
        // An older export no longer sounds the same, or isn't the same stretch.
        state.exported = None;
    }
    (action, about)
}

pub const VIDEO: &str = "video_stage";

/// The picture the video is at, or the clip's thumbnail until there is one.
pub fn clip_picture(
    ctx: &egui::Context,
    clip: &ClipMetadata,
    player: &ClipPlayer,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
) -> Option<TextureHandle> {
    let still = || get_or_load_thumbnail(ctx, thumbs, clip.thumbnail_path.as_ref()?).cloned();
    player.video_texture.clone().or_else(still)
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

/// Everything between the timeline and the sounds: playing at the left, changing the clip in the
/// middle, making a file of it at the right.
fn control_row(
    ui: &mut Ui,
    row: Rect,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    encoder: EncoderKind,
    exporting: bool,
    action: &mut ViewerAction,
) {
    let roomy = row.width() > 1000.0;
    // The first icon lines up with the timeline, not the space around it.
    let mut left = child(ui, row.with_min_x(row.left() - 6.0), Layout::left_to_right(Align::Center));
    transport(&mut left, clip, state, roomy, action);
    let from = left.min_rect().right();
    let mut right = child(ui, row, Layout::right_to_left(Align::Center));
    export_buttons(&mut right, clip, state, encoder, exporting, roomy, action);
    let to = right.min_rect().left();

    let id = egui::Id::new("clip_tools");
    let known: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    let middle = (row.center().x - known * 0.5).min(to - known - 8.0).max(from + 8.0);
    let mut tools = child(ui, row.with_min_x(middle), Layout::left_to_right(Align::Center));
    clip_tools(&mut tools, clip, state, roomy, action);
    let width = tools.min_rect().width();
    if (width - known).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, width));
        ui.ctx().request_discard("the clip's tools changed their width");
    }
}

fn transport(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState, roomy: bool, action: &mut ViewerAction) {
    let frame_step = 1.0 / f64::from(clip.fps.max(30));
    ui.spacing_mut().item_spacing.x = if roomy { 8.0 } else { 2.0 };
    let (icon, tip) = if state.playing {
        (VectorIcon::Pause, "Pause")
    } else {
        (VectorIcon::Play, "Play")
    };
    if ghost_icon_button(ui, icon, 30.0, TEXT_PRIMARY, BG_HOVER, tip).clicked() {
        state.playing = !state.playing;
        *action = ViewerAction::TogglePlay;
    }
    if ghost_icon_button(ui, VectorIcon::StepBack, 30.0, TEXT_PRIMARY, BG_HOVER, "Back one frame").clicked() {
        state.playing = false;
        let back = snap_to_frame(state.playhead_secs - frame_step, clip.fps);
        state.playhead_secs = back.max(state.range().0);
        *action = ViewerAction::Seek(state.playhead_secs);
    }
    if ghost_icon_button(ui, VectorIcon::StepForward, 30.0, TEXT_PRIMARY, BG_HOVER, "Forward one frame").clicked() {
        state.playing = false;
        let on = snap_to_frame(state.playhead_secs + frame_step, clip.fps);
        state.playhead_secs = on.min(state.range().1);
        *action = ViewerAction::Seek(state.playhead_secs);
    }
    let (loop_color, loop_tip) = if state.looping {
        (TEXT_PRIMARY, "Loop trimmed range: on")
    } else {
        (TEXT_FAINT, "Loop trimmed range: off")
    };
    if ghost_icon_button(ui, VectorIcon::Loop, 30.0, loop_color, BG_HOVER, loop_tip).clicked() {
        state.looping = !state.looping;
    }
    let speed = format!("{}x", state.speed);
    combo("playback_speed", combo_width(ui, &speed, 90.0), &speed)
        .show_ui(ui, |ui| {
            for speed in SPEEDS {
                ui.selectable_value(&mut state.speed, speed, format!("{speed}x"));
            }
        })
        .response
        .on_hover_text("Playback speed. Exports stay at normal speed.");

    let full = clip.duration_secs.max(0.2);
    let total = if state.is_editing() { state.trimmed_duration() } else { full };
    ui.spacing_mut().item_spacing.x = 7.0;
    let mut readout = |text: String, color| {
        let g = fit_text(ui, &text, mono(12.5), color, ui.available_width());
        let (r, _) = ui.allocate_exact_size(vec2(g.size().x, 20.0), Sense::hover());
        paint_text_left(ui, g, r.left(), r.center().y);
    };
    readout(format_timestamp_precise(state.playhead_secs), TEXT_PRIMARY);
    readout(format!("/ {}", format_timestamp_precise(total)), TEXT_SECONDARY);
    // In a small window the times matter more than how long the trim is.
    if roomy && state.trimmed_duration() < total - 0.05 {
        readout(format!("({:.1}s kept)", state.trimmed_duration()), TEXT_MUTED);
    }
}

/// An icon with a word when there's room for it. The word is what it does, `tip` says it in full.
fn tool(ui: &mut Ui, icon: VectorIcon, text: &str, tip: &str, color: Color32, roomy: bool) -> egui::Response {
    if !roomy {
        return ghost_icon_button(ui, icon, 30.0, color, BG_HOVER, tip);
    }
    let g = fit_text(ui, text, FontId::proportional(13.0), color, 160.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 42.0, 30.0), Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tip));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 4.0, BG_HOVER);
    }
    paint_focus(ui, &resp, rect);
    let glyph = Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(17.0, 17.0));
    paint_icon(ui.painter(), glyph, icon, color);
    paint_text_left(ui, g, rect.left() + 32.0, rect.center().y);
    resp.on_hover_text(tip)
}

fn clip_tools(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState, roomy: bool, action: &mut ViewerAction) {
    ui.spacing_mut().item_spacing.x = if roomy { 8.0 } else { 2.0 };
    if !state.is_editing() {
        let tip = "Split, reorder and join clips";
        if tool(ui, VectorIcon::Scissors, "Split", tip, TEXT_PRIMARY, roomy).clicked() {
            state.start_editing(clip);
        }
    }
    let (color, tip) = match (state.blur.open, state.edit.blur.is_empty()) {
        (true, _) => (ACCENT_AMBER, "Finish hiding parts of the picture"),
        (_, false) => (ACCENT_AMBER, "Parts of the picture are hidden. Only exports can be shared."),
        _ => (TEXT_PRIMARY, "Hide parts of the picture"),
    };
    let text = if state.edit.blur.is_empty() { "Hide part" } else { "Parts hidden" };
    if tool(ui, VectorIcon::EyeOff, text, tip, color, roomy).clicked() {
        state.blur.open = !state.blur.open;
        if state.blur.open && state.playing {
            state.playing = false;
            *action = ViewerAction::TogglePlay;
        }
    }

    let moment = state.moment_of(clip);
    ui.add_enabled_ui(moment.is_some(), |ui| {
        let tip = "Use as thumbnail";
        let pick = tool(ui, VectorIcon::Picture, "Cover picture", tip, TEXT_PRIMARY, roomy)
            .on_disabled_hover_text("This part is from another clip");
        if pick.clicked() {
            state.edit.thumbnail_at = moment;
            state.thumbnail_of = None;
        }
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
    let strip = panel.with_min_y(panel.top() + TIMELINE_TOP);
    let film = strip.with_max_y(strip.top() + (strip.height() * FILM_H / (FILM_H + WAVE_H)).round());
    let resp = ui.interact(
        strip.expand2(vec2(HANDLE_W, 4.0)),
        ui.id().with("trim_timeline"),
        Sense::click_and_drag(),
    );
    let x_of = |secs: f64| strip.left() + (secs / total).clamp(0.0, 1.0) as f32 * strip.width();
    let secs_at =
        |x: f32| f64::from(((x - strip.left()) / strip.width().max(1.0)).clamp(0.0, 1.0)) * total;

    // The middle of each handle. It's outside the kept stretch, but never off the strip.
    let start_x = |x: f32| (x - HANDLE_W * 0.5).max(strip.left() + HANDLE_W * 0.5);
    let end_x = |x: f32| (x + HANDLE_W * 0.5).min(strip.right() - HANDLE_W * 0.5);

    // Input first, so what's painted below is never a frame behind the pointer.
    let near = |x: f32| {
        let (from_in, from_out) = (
            (x - start_x(x_of(state.trim_start_secs))).abs(),
            (x - end_x(x_of(state.trim_end_secs))).abs(),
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

    let scale = Scale { area: film, start: 0.0, secs: total };
    let whole = Segment::new(&clip.file_path, 0.0, total);
    paint_frames(ui, player, scale, 0.0, &whole);
    let sound = strip.with_min_y(film.bottom());
    ui.painter().rect_filled(sound, 0.0, BG_SURFACE);
    let heard: Vec<TrackKind> =
        state.tracks.iter().filter(|t| t.volume() > 0.0).map(|t| t.kind).collect();
    paint_waveform(ui, player, scale, 0.0, &whole, sound.shrink2(vec2(0.0, 2.0)), &heard, TEXT_ON_PICTURE);

    // What's cut away is a quarter as bright.
    let (in_x, out_x) = (x_of(state.trim_start_secs), x_of(state.trim_end_secs));
    let p = ui.painter();
    let shade = Color32::from_rgba_unmultiplied(0x0A, 0x0A, 0x0B, 191);
    p.rect_filled(strip.with_max_x(in_x), 0.0, shade);
    p.rect_filled(strip.with_min_x(out_x), 0.0, shade);
    for (x, edge) in [(start_x(in_x), in_x), (end_x(out_x), out_x)] {
        let grip = Rect::from_center_size(Pos2::new(x, film.center().y), vec2(HANDLE_W, film.height()));
        p.rect_filled(grip, 3.0, ACCENT_AMBER);
        for dx in [-1.5, 1.5] {
            let line = (film.center().y - 7.0)..=(film.center().y + 7.0);
            p.vline(x + dx, line, Stroke::new(1.0_f32, BG_CANVAS));
        }
        let edge = edge.clamp(strip.left() + 1.0, strip.right() - 1.0);
        p.vline(edge, film.bottom()..=strip.bottom(), Stroke::new(2.0_f32, ACCENT_AMBER));
    }

    let playhead = x_of(state.playhead_secs);
    show_markers(ui, scale, film.bottom() - 4.0, clip, state, action);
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
        p.rect_filled(tip, 4.0, BG_CONTROL);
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
    let (icon, tip) = if *muted {
        (icons.1, format!("Unmute {label}"))
    } else {
        (icons.0, format!("Mute {label}"))
    };
    if ghost_icon_button(ui, icon, 30.0, tint, BG_HOVER, &tip).clicked() {
        *muted = !*muted;
    }
    let color = if *muted { TEXT_MUTED } else { TEXT_PRIMARY };
    let label_w = if ui.available_width() < 260.0 { 78.0 } else { 88.0 };
    let (r, _) = ui.allocate_exact_size(vec2(label_w, 28.0), Sense::hover());
    let g = fit_text(ui, label, FontId::proportional(13.0), color, r.width());
    paint_text_left(ui, g, r.left(), r.center().y);

    // The slider gets whatever the fixed columns leave.
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - 50.0).max(50.0);
        volume_slider(ui, gain, *muted, level, label);
    });
    let value = if *muted { "Muted".to_owned() } else { format!("{:.0}%", *gain * 100.0) };
    let (r, _) = ui.allocate_exact_size(vec2(40.0, 28.0), Sense::hover());
    let g = fit_text(ui, &value, FontId::proportional(13.0), TEXT_SECONDARY, r.width());
    paint_text_left(ui, g, r.left(), r.center().y);
}

/// A thin white slider, with how loud the sound is right now in a line below it.
fn volume_slider(ui: &mut Ui, gain: &mut f32, muted: bool, level: f32, label: &str) {
    ui.spacing_mut().interact_size.y = 18.0;
    ui.spacing_mut().slider_rail_height = 3.0;
    let slider = ui.add(egui::Slider::new(gain, 0.0..=1.5).show_value(false));
    slider.widget_info(|| {
        egui::WidgetInfo::slider(ui.is_enabled(), f64::from(*gain), format!("Volume of {label}"))
    });
    // Painted over egui's own, which has another shape.
    let range = slider.rect.x_range().shrink(slider.rect.height() / 2.5);
    let x = egui::lerp(range.min..=range.max, (*gain / 1.5).clamp(0.0, 1.0));
    let y = slider.rect.center().y;
    let color = if muted { TEXT_FAINT } else { TEXT_PRIMARY };
    let p = ui.painter();
    p.rect_filled(slider.rect.expand(1.0), 0.0, BG_CANVAS);
    let rail = Rect::from_x_y_ranges(slider.rect.x_range(), y - 1.5..=y + 1.5);
    p.rect_filled(rail, 0.0, BORDER_ACTIVE);
    p.rect_filled(rail.with_max_x(x), 0.0, color);
    let lit = slider.hovered() || slider.dragged();
    let knob = Rect::from_center_size(Pos2::new(x, y), if lit { vec2(8.0, 18.0) } else { vec2(6.0, 15.0) });
    p.rect_filled(knob, 1.0, color);
    paint_focus(ui, &slider, slider.rect.expand2(vec2(2.0, 1.0)));
    let line = Rect::from_x_y_ranges(slider.rect.x_range(), y + 9.0..=y + 10.5);
    paint_level_line(ui, if muted { 0.0 } else { level }, line);
}

fn show_sounds(ui: &mut Ui, area: Rect, per_row: usize, state: &mut ViewerState, mixer: &TrackMixer) {
    if state.tracks.is_empty() {
        let text = fit_text(ui, "This video has no sound.", FontId::proportional(13.0), TEXT_MUTED, area.width());
        paint_text_left(ui, text, area.left(), area.center().y);
        return;
    }
    const GAP: f32 = 28.0;
    let editing = state.is_editing();
    // One or two sounds don't stretch over a whole window.
    let columns = state.tracks.len().clamp(2, per_row.max(2)).min(per_row) as f32;
    let width = ((area.width() - GAP * (columns - 1.0)) / columns).floor();
    for (i, track) in state.tracks.iter_mut().enumerate() {
        let min = area.min + vec2((i % per_row) as f32 * (width + GAP), (i / per_row) as f32 * TRACK_ROW_H);
        let cell = Rect::from_min_size(min - vec2(6.0, 0.0), vec2(width + 6.0, TRACK_ROW_H));
        let mut ui = child(ui, cell, Layout::left_to_right(Align::Center));
        // The colour of its waveform in the editor.
        let tint = if editing { track_color(track.kind) } else { TEXT_PRIMARY };
        track_row(&mut ui, track, mixer.peak(i), tint);
    }
}

/// From right to left: share, save, and what kind of file.
fn export_buttons(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    encoder: EncoderKind,
    exporting: bool,
    roomy: bool,
    action: &mut ViewerAction,
) {
    ui.spacing_mut().item_spacing.x = if roomy { 6.0 } else { 0.0 };
    if primary_button(ui, "Share").clicked() {
        *action = ViewerAction::OpenPrepShare;
    }
    ui.add_enabled_ui(!exporting, |ui| {
        let label = match (exporting, state.is_editing()) {
            (true, _) => "Saving...",
            (_, true) => "Save edit",
            _ => "Save trim",
        };
        if secondary_button(ui, label).clicked() {
            *action = ViewerAction::SaveTrim;
        }
        animation_menu(ui, state, action);
    });
    export_options(ui, clip, state, encoder, roomy);
}

/// How large the file may get and its shape. Closed, it says what comes out.
fn export_options(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState, encoder: EncoderKind, roomy: bool) {
    let picked = TARGET_OPTIONS.iter().find(|(target, _)| *target == state.target);
    let mut text = match picked {
        Some((_, short)) if !roomy => (*short).to_owned(),
        _ => size_estimate(clip, state.trimmed_duration(), state.target),
    };
    if state.frame == FrameShape::Vertical {
        text += ", 9:16";
    }
    let details = format!("{}, {}", output_label(clip, state.frame), encoder.display_name());
    combo("export_options", combo_width(ui, &text, 220.0), &text)
        .show_ui(ui, |ui| {
            section_label(ui, "FILE SIZE");
            for (target, label) in TARGET_OPTIONS {
                ui.selectable_value(&mut state.target, target, label);
            }
            ui.separator();
            section_label(ui, "SHAPE");
            ui.selectable_value(&mut state.frame, FrameShape::Original, "Wide");
            ui.selectable_value(&mut state.frame, FrameShape::Vertical, "Vertical 9:16");
            ui.separator();
            crate::widgets::hint(ui, &details);
        })
        .response
        .on_hover_text(format!("What Save and Share make: {details}"));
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
