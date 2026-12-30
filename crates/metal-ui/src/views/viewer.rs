use crate::audio_player::TrackMixer;
use crate::icons::{ghost_icon_button, paint_icon, paint_level_line, VectorIcon};
use crate::jobs::Export;
use crate::theme::{
    format_bytes, mono, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_HOVER, BG_SURFACE, BORDER_ACTIVE,
    TEXT_FAINT, TEXT_MUTED, TEXT_ON_PICTURE, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::playback::room_for;
use crate::player::ClipPlayer;
use crate::views::blur::{blur_card, show_blur_overlay, BlurUi};
use crate::views::details::{show_details, DetailsAction};
use crate::views::editor::{
    editor_height, marker_name, paint_frames, paint_playhead, paint_waveform, show_editor, show_markers, track_color, EditorUi,
    Scale,
};
use crate::views::full_screen::{play_look, show_full_screen, FullScreen, SAVE_PICTURE};
use crate::views::library::get_or_load_thumbnail;
use crate::views::titlebar::TITLEBAR_H;
use crate::views::viewer_keys::viewer_keys;
use crate::widgets::{
    combo, combo_width, fit_text, hint, keys_are_free, paint_fade, paint_focus, paint_image_contain, paint_text_left, poster_label,
    segmented, Button, ButtonKind,
};
use egui::{
    vec2, Align, Color32, CornerRadius, FontId, Layout, Pos2, Rect, Sense, Stroke, TextureHandle, Ui,
    UiBuilder,
};
use metal_core::edit::{BlurBox, BlurPreset, Crop, EditList, FrameShape, Segment};
use metal_core::models::{AudioTrack, ClipMetadata, EncoderKind, ExportTarget, TrackKind};
use metal_ffmpeg::animation::{AnimationFormat, MAX_ANIMATION_SECS};
use metal_ffmpeg::render::{cropped_size, fit};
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
    /// What the video is decoded for: how large it is on screen.
    pub room: (u32, u32),
    pub tracks: Vec<AudioTrack>,
    pub target: ExportTarget,
    pub frame: FrameShape,
    /// Cuts and blur, saved beside the clip. Its volumes and trim are only what was saved when the
    /// clip was opened, so Undo leaves them alone: `tracks` and `trim_*` are the current ones.
    pub edit: EditList,
    /// The edit as last saved. `None` if the saved one couldn't be read: it may hide something,
    /// so it isn't replaced until something is hidden again.
    pub saved_edit: Option<EditList>,
    /// The last try to save it failed.
    pub edit_failed: bool,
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
    /// The video was clicked then, which may still become a double-click.
    pub clicked_at: Option<f64>,
    /// When an arrow key last skipped.
    pub skipped_at: f64,
    /// A few words over the video, and when they came.
    pub said: Option<(String, f64)>,
}

impl ViewerState {
    /// Keeps the video as sharp as its place in `area` can show. Call before the player is used.
    pub fn follow_window(&mut self, area: Rect, pixels_per_point: f32, full_screen: bool) {
        let editing = self.is_editing().then_some(self.tracks.len());
        let video = if full_screen { area } else { places(area, editing, self.blur.open).video };
        let video = video.size() * pixels_per_point;
        self.room = room_for(video.x, video.y);
    }

    pub fn for_clip(clip: &ClipMetadata) -> Self {
        let dur = clip.duration_secs.max(0.2);
        Self {
            clip_id: clip.id.clone(),
            clip_secs: clip.duration_secs,
            room: (0, 0),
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
            edit_failed: false,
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
            clicked_at: None,
            skipped_at: 0.0,
            said: None,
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
    /// The clip before (-1) or after (1) this one in the library.
    OtherClip(isize),
    /// Into full screen, or out of it.
    FullScreen,
    SavePicture,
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
/// The least the timeline and the controls need.
const NARROWEST: f32 = 470.0;

fn child(ui: &mut Ui, rect: Rect, layout: Layout) -> Ui {
    ui.new_child(UiBuilder::new().max_rect(rect).layout(layout))
}

/// Where everything goes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Places {
    video: Rect,
    timeline: Rect,
    controls: Rect,
    /// The tools for hiding parts of the picture.
    tools: Rect,
    /// The title, sounds, moments and export choices.
    column: Rect,
}

/// The video is at the left with the timeline and the controls below it, all with the same edges.
/// It's never cropped: what's cut off couldn't be hidden or judged.
fn places(area: Rect, editing: Option<usize>, hiding: bool) -> Places {
    let small = area.width() < 1000.0;
    let margin = if small { 20.0 } else { 32.0 };
    let gap = if area.height() < 640.0 { 6.0 } else { 14.0 };
    let column_w = (area.width() * 0.21).clamp(256.0, 400.0).round();
    let below = area.with_min_y(area.top() + TITLEBAR_H).with_max_y(area.bottom() - margin * 0.5);
    let column = below.with_max_x(area.right() - margin).with_min_x(area.right() - margin - column_w);
    let left = below.with_min_x(area.left() + margin).with_max_x(column.left() - margin * 1.1);

    let tools_h = if hiding { BLUR_H + gap } else { 0.0 };
    let timeline_h = match editing {
        Some(lanes) => editor_height(lanes),
        None if area.height() < 640.0 => TIMELINE_TOP + (FILM_H + WAVE_H) * 0.7,
        None => TIMELINE_TOP + FILM_H + WAVE_H,
    };
    let rest = gap + timeline_h + TRANSPORT_H + tools_h;
    let video_h = (left.height() - rest).max(48.0);
    let video_w = (video_h * 16.0 / 9.0).min(left.width()).round();
    let video_size = vec2(video_w, (video_w * 9.0 / 16.0).round());
    // Below a certain width the controls wouldn't fit any more.
    let w = video_w.max(left.width().min(NARROWEST));
    let row = |top: f32, h: f32| Rect::from_center_size(Pos2::new(left.center().x, top + h * 0.5), vec2(w, h));

    // What's left over goes into the timeline first, and then around everything.
    let spare = (left.height() - rest - video_size.y).max(0.0);
    let taller = if editing.is_none() { spare.min(36.0) } else { 0.0 };
    let video = Rect::from_center_size(
        Pos2::new(left.center().x, left.top() + (spare - taller) * 0.5 + video_size.y * 0.5),
        video_size,
    );
    let timeline = row(video.bottom() + gap, timeline_h + taller);
    let controls = row(timeline.bottom(), TRANSPORT_H);
    let tools = row(controls.bottom() + gap, BLUR_H);
    Places { video, timeline, controls, tools, column: column.with_max_y(controls.bottom().max(column.bottom())) }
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
    full: &FullScreen,
    ends: (bool, bool),
) -> (ViewerAction, Option<DetailsAction>) {
    let mut action = ViewerAction::None;
    let before = (state.trim_start_secs, state.trim_end_secs, state.tracks.clone());
    viewer_keys(ctx, clip, state, full.is_on(), &mut action);
    let about = if full.is_on() {
        let picture = clip_picture(ctx, clip, player, thumbs);
        show_full_screen(ui, clip, state, picture.as_ref(), full, ends, &mut action);
        None
    } else {
        show_page(ui, clip, state, encoder, exporting, mixer, player, thumbs, presets, &mut action)
    };
    if before != (state.trim_start_secs, state.trim_end_secs, state.tracks.clone()) {
        // An older export no longer sounds the same, or isn't the same stretch.
        state.exported = None;
    }
    (action, about)
}

/// The video with everything around it.
#[allow(clippy::too_many_arguments)]
fn show_page(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    encoder: EncoderKind,
    exporting: bool,
    mixer: &TrackMixer,
    player: &mut ClipPlayer,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
    presets: &mut Vec<BlurPreset>,
    action: &mut ViewerAction,
) -> Option<DetailsAction> {

    let area = ui.max_rect();
    ui.allocate_rect(area, Sense::hover());
    let editing = state.is_editing().then_some(state.tracks.len());
    let Places { video, timeline, controls, tools, column } = places(area, editing, state.blur.open);

    // Video
    ui.painter().rect_filled(video, 0.0, Color32::BLACK);
    if let Some(tex) = clip_picture(ui.ctx(), clip, player, thumbs) {
        paint_image_contain(ui, &tex, video, CornerRadius::ZERO);
    }
    if state.blur.open {
        state.clicked_at = None;
        show_blur_overlay(ui, picture_rect(video, state, player), state);
    } else {
        video_clicks(ui, video, state, action);
    }
    paint_said(ui, video, state);
    let about = show_column(ui, column, clip, state, encoder, exporting, mixer, player, action);
    control_row(ui, controls, clip, state, action);

    if keys_are_free(ui.ctx()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
        state.undo();
    }
    if state.is_editing() {
        show_editor(ui, timeline, clip, state, player, action);
    } else {
        show_timeline(ui, timeline, clip, state, player, action);
    }

    if state.blur.open {
        let mut tools = child(ui, tools, Layout::top_down(Align::Min));
        if blur_card(&mut tools, &clip.game, state, presets) {
            *action = ViewerAction::SavePresets;
        }
    }
    about
}

pub const VIDEO: &str = "video_stage";

/// A double-click is for full screen. A single one plays or pauses, once it's sure to be one.
pub fn video_clicks(ui: &Ui, video: Rect, state: &mut ViewerState, action: &mut ViewerAction) {
    let resp = ui.interact(video, egui::Id::new(VIDEO), Sense::click());
    let now = ui.input(|i| i.time);
    if resp.double_clicked() {
        state.clicked_at = None;
        *action = ViewerAction::FullScreen;
    } else if resp.clicked() && !resp.triple_clicked() {
        state.clicked_at = Some(now);
    }
    let Some(at) = state.clicked_at else { return };
    let left = at + ui.ctx().options(|o| o.input_options.max_double_click_delay) - now;
    if left > 0.0 {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
        return;
    }
    state.clicked_at = None;
    state.playing = !state.playing;
    *action = ViewerAction::TogglePlay;
}

const SAID_SECS: f64 = 1.8;

/// What `ViewerState::say` was told, at the top of the video.
pub fn paint_said(ui: &Ui, video: Rect, state: &mut ViewerState) {
    let now = ui.input(|i| i.time);
    let Some((text, since)) = &state.said else { return };
    let left = since + SAID_SECS - now;
    if left <= 0.0 {
        state.said = None;
        return;
    }
    let text = fit_text(ui, text, FontId::proportional(14.0), TEXT_PRIMARY, video.width() - 48.0);
    let plate = Rect::from_center_size(
        Pos2::new(video.center().x, video.top() + 28.0),
        text.size() + vec2(28.0, 14.0),
    );
    ui.painter().rect_filled(plate, 4.0, Color32::from_black_alpha(200));
    paint_text_left(ui, text, plate.left() + 14.0, plate.center().y);
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
}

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

/// Everything beside the video: the clip itself, its sounds and moments, and at the bottom, always
/// in reach, making a file of it.
#[allow(clippy::too_many_arguments)]
fn show_column(
    ui: &mut Ui,
    column: Rect,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    encoder: EncoderKind,
    exporting: bool,
    mixer: &TrackMixer,
    player: &mut ClipPlayer,
    action: &mut ViewerAction,
) -> Option<DetailsAction> {
    const EXPORT_H: f32 = 172.0;
    // Larger in a large window, so the column stays filled.
    let (roomy, large) = (column.height() > 560.0, column.height() > 820.0);
    let (space, heading) = if large { (40.0, 24.0) } else if roomy { (22.0, 19.0) } else { (14.0, 19.0) };
    let export = column.with_min_y(column.bottom() - EXPORT_H);
    export_group(&mut child(ui, export, Layout::top_down(Align::Min)), clip, state, encoder, exporting, action);

    let above = column.with_min_y(column.top() + if roomy { 14.0 } else { 0.0 }).with_max_y(export.top() - space * 0.5);
    let mut inner = child(ui, above, Layout::top_down(Align::Min));
    // The icons of the sounds reach a little out of the column.
    inner.set_clip_rect(above.expand2(vec2(8.0, 0.0)).intersect(ui.clip_rect()));
    // A long note, many tags or many moments can be too much for the window.
    let shown = egui::ScrollArea::vertical().id_salt("clip_column").auto_shrink([false, false]).show(&mut inner, |ui| {
        ui.set_width(column.width());
        let about = show_details(ui, clip, state, if large { 330.0 } else if roomy { 290.0 } else { 225.0 });
        ui.add_space(space);
        poster_label(ui, "Sound", heading);
        ui.add_space(4.0);
        show_sounds(ui, state, mixer, if large { 44.0 } else { TRACK_ROW_H });
        ui.add_space(space);
        poster_label(ui, "Moments", heading);
        ui.add_space(8.0);
        show_moments(ui, clip, state, player, if large { 45.0 } else { 28.0 }, action);
        about
    });
    if shown.content_size.y - shown.state.offset.y > shown.inner_rect.height() + 2.0 {
        // More to scroll to.
        let edge = above.with_min_y(above.bottom() - 26.0).expand2(vec2(8.0, 0.0));
        paint_fade(ui.painter(), edge, Color32::TRANSPARENT, BG_CANVAS, false);
    }
    shown.inner
}

/// The marked moments of the clip, to jump to.
fn show_moments(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    player: &mut ClipPlayer,
    picture_h: f32,
    action: &mut ViewerAction,
) {
    let markers = state.markers(clip);
    if markers.is_empty() {
        hint(ui, "Press your bookmark key while you play, and the moment is listed here.");
        return;
    }
    let current = current_moment(&markers.iter().map(|m| m.0).collect::<Vec<_>>(), state.playhead_secs);
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, (at, moment, event)) in markers.into_iter().enumerate() {
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), picture_h), Sense::click());
        let name = marker_name(event);
        let time = format!("{}:{:02}", at as u64 / 60, at as u64 % 60);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Go to {name} at {time}"))
        });
        if resp.hovered() {
            ui.painter().rect_filled(row, 0.0, BG_HOVER);
        }
        paint_focus(ui, &resp, row);
        let picture = Rect::from_min_size(row.min, vec2((picture_h * 16.0 / 9.0).round(), picture_h));
        let part = Segment::new(&clip.file_path, moment, moment + 0.2);
        paint_frames(ui, player, Scale { area: picture, start: 0.0, secs: 0.2 }, 0.0, &part);
        let color = if current == Some(i) { ACCENT_AMBER } else { TEXT_SECONDARY };
        let left = picture.right() + 12.0;
        let text = fit_text(ui, &format!("{time}   {name}"), FontId::proportional(13.0), color, row.right() - left);
        paint_text_left(ui, text, left, row.center().y);
        if resp.clicked() {
            state.playhead_secs = at;
            *action = ViewerAction::Seek(at);
        }
    }
}

/// The last of these moments that has been reached.
fn current_moment(moments: &[f64], playhead: f64) -> Option<usize> {
    let reached = moments.iter().enumerate().filter(|(_, at)| **at <= playhead + 0.05);
    reached.max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i)
}

/// Under the video: playing at the left, changing the clip at the right.
fn control_row(ui: &mut Ui, row: Rect, clip: &ClipMetadata, state: &mut ViewerState, action: &mut ViewerAction) {
    let roomy = row.width() > 760.0;
    // The first icon lines up with the timeline, not the space around it.
    let mut left = child(ui, row.with_min_x(row.left() - 6.0), Layout::left_to_right(Align::Center));
    transport(&mut left, clip, state, roomy, action);

    let id = egui::Id::new("clip_tools");
    let known: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    let start = (row.right() - known).max(left.min_rect().right() + 8.0);
    let mut tools = child(ui, row.with_min_x(start), Layout::left_to_right(Align::Center));
    clip_tools(&mut tools, clip, state, roomy, action);
    // The space around the last one doesn't count.
    let width = tools.min_rect().width() - 6.0;
    if (width - known).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, width));
        ui.ctx().request_discard("the clip's tools changed their width");
    }
}

fn transport(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState, roomy: bool, action: &mut ViewerAction) {
    ui.spacing_mut().item_spacing.x = if roomy { 8.0 } else { 2.0 };
    let (icon, tip) = play_look(state.playing);
    if ghost_icon_button(ui, icon, 30.0, TEXT_PRIMARY, BG_HOVER, tip).clicked() {
        state.playing = !state.playing;
        *action = ViewerAction::TogglePlay;
    }
    if ghost_icon_button(ui, VectorIcon::StepBack, 30.0, TEXT_PRIMARY, BG_HOVER, "Back one frame (,)").clicked() {
        state.step_frame(clip, -1.0, action);
    }
    if ghost_icon_button(ui, VectorIcon::StepForward, 30.0, TEXT_PRIMARY, BG_HOVER, "Forward one frame (.)").clicked() {
        state.step_frame(clip, 1.0, action);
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
    // Without a word, or a window of the usual size has no room for the others'.
    if ghost_icon_button(ui, VectorIcon::Camera, 30.0, TEXT_PRIMARY, BG_HOVER, SAVE_PICTURE).clicked() {
        *action = ViewerAction::SavePicture;
    }
    if ghost_icon_button(ui, VectorIcon::FullScreen, 30.0, TEXT_PRIMARY, BG_HOVER, "Full screen (F)").clicked() {
        *action = ViewerAction::FullScreen;
    }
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
                TimelineDrag::TrimStart => state.trim_from(secs, action),
                TimelineDrag::TrimEnd => state.trim_to(secs, total, action),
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

fn show_sounds(ui: &mut Ui, state: &mut ViewerState, mixer: &TrackMixer, row_h: f32) {
    if state.tracks.is_empty() {
        hint(ui, "This video has no sound.");
        return;
    }
    let editing = state.is_editing();
    ui.spacing_mut().item_spacing.y = 0.0;
    for (i, track) in state.tracks.iter_mut().enumerate() {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
        let mut ui = child(ui, row.with_min_x(row.left() - 6.0), Layout::left_to_right(Align::Center));
        ui.spacing_mut().item_spacing.x = 6.0;
        // The colour of its waveform in the editor.
        let tint = if editing { track_color(track.kind) } else { TEXT_PRIMARY };
        track_row(&mut ui, track, mixer.peak(i), tint);
    }
}

/// How large the file gets, its shape, and what to do with it.
fn export_group(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    encoder: EncoderKind,
    exporting: bool,
    action: &mut ViewerAction,
) {
    ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
    poster_label(ui, "Export", 19.0);
    if let Some(target) = segmented(ui, &TARGET_OPTIONS, Some(state.target)) {
        state.target = target;
    }
    let shape = ui.scope(|ui| segmented(ui, &frame_shapes(state.edit.crop), Some(state.frame)));
    if let Some(frame) = shape.inner {
        state.frame = frame;
    }
    // Beside the shape: what comes out.
    let from = shape.response.rect.right() + 14.0;
    let place = shape.response.rect.with_min_x(from).with_max_x(ui.max_rect().right());
    let size = size_estimate(clip, state.trimmed_duration(), state.target);
    let text = if state.target == ExportTarget::Original { size.clone() } else { output_label(clip, state.frame) };
    let text = fit_text(ui, &text, FontId::proportional(12.0), TEXT_MUTED, place.width().max(0.0));
    let left = place.right() - text.size().x;
    paint_text_left(ui, text, left, place.center().y);
    let details = format!("{size}, {}, {}", output_label(clip, state.frame), encoder.display_name());
    ui.interact(place, ui.id().with("output"), Sense::hover()).on_hover_text(format!("What Save and Share make: {details}"));

    let width = ui.available_width();
    if ui.add(Button::new(ButtonKind::Primary, "Share").width(width).height(34.0)).clicked() {
        *action = ViewerAction::OpenPrepShare;
    }
    ui.add_enabled_ui(!exporting, |ui| {
        ui.horizontal(|ui| {
            let label = match (exporting, state.is_editing()) {
                (true, _) => "Saving...",
                (_, true) => "Save edit",
                _ => "Save trim",
            };
            let half = width * 0.5;
            if ui.add(Button::new(ButtonKind::Secondary, label).width(half)).clicked() {
                *action = ViewerAction::SaveTrim;
            }
            animation_menu(ui, state, half, action);
        });
    });
}

fn animation_menu(ui: &mut Ui, state: &ViewerState, width: f32, action: &mut ViewerAction) {
    let popup = ui.id().with("animation_menu");
    let resp = ui.add(Button::new(ButtonKind::Secondary, "GIF").width(width));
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
        hint(ui, &note);
    });
}

/// The shapes to choose from. The crop is only there if one was made on the phone.
pub fn frame_shapes(crop: Option<Crop>) -> Vec<(FrameShape, &'static str)> {
    let mut shapes = vec![(FrameShape::Original, "Wide"), (FrameShape::Vertical, "Vertical 9:16")];
    shapes.extend(crop.map(|crop| (FrameShape::Cropped(crop), crop.label())));
    shapes
}

pub fn output_label(clip: &ClipMetadata, frame: FrameShape) -> String {
    match frame {
        FrameShape::Cropped(crop) => {
            let (w, h) = cropped_size(crop, (clip.width, clip.height));
            format!("{w}x{h} {} fps", clip.fps)
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_video_the_timeline_and_the_controls_share_their_edges() {
        for (w, h) in [(800.0, 540.0), (1280.0, 760.0), (1920.0, 1030.0), (2560.0, 1000.0), (1000.0, 1400.0)] {
            let area = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            for (editing, hiding) in [(None, false), (None, true), (Some(3), false)] {
                let p = places(area, editing, hiding);
                let shape = p.video.width() / p.video.height();
                assert!((shape - 16.0 / 9.0).abs() < 0.02, "{w}x{h}: {p:?}");
                assert_eq!(p.timeline.x_range(), p.controls.x_range());
                if p.video.width() >= NARROWEST {
                    assert!((p.video.left() - p.timeline.left()).abs() < 1.0, "{w}x{h}: {p:?}");
                    assert!((p.video.right() - p.timeline.right()).abs() < 1.0, "{w}x{h}: {p:?}");
                }
                // Nothing under the title bar, on something else or outside the window.
                assert!(p.video.top() >= TITLEBAR_H && p.video.bottom() <= p.timeline.top());
                assert!(p.timeline.bottom() <= p.controls.top() + 0.5 && p.controls.right() < p.column.left());
                let last = if hiding { p.tools } else { p.controls };
                assert!(last.bottom() <= h && p.column.right() < w, "{w}x{h}: {p:?}");
            }
        }
    }

    #[test]
    fn the_current_moment_is_the_last_one_reached() {
        let moments = [42.0, 12.0, 65.0];
        assert_eq!(current_moment(&moments, 3.0), None);
        assert_eq!(current_moment(&moments, 12.0), Some(1));
        assert_eq!(current_moment(&moments, 50.0), Some(0));
        assert_eq!(current_moment(&moments, 80.0), Some(2));
    }
}
