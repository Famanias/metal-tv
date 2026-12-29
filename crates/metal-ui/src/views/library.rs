use crate::drive::{DriveBadge, DriveLink};
use crate::big_picture::BigPicture;
use crate::hover::HoverPreview;
use crate::icons::{ghost_icon_button, icon_button, paint_icon, VectorIcon};
use crate::theme::{
    format_bytes, format_duration, format_when, mono, semibold, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_HOVER,
    BG_SURFACE, BORDER_ACTIVE, STATUS_DANGER, TEXT_FAINT, TEXT_MUTED, TEXT_ON_PICTURE, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::views::album_strip::show_album_strip;
use crate::views::clip_rows::{headings, ClipRows, HEADING_H};
use crate::views::details::{albums, favorite_look, same_tag};
use crate::views::drive_card::count_clips;
use crate::views::selection::{Drag, Selection};
use crate::widgets::{
    combo, combo_width, fit_poster, fit_text, hint, paint_fade, paint_focus, paint_image_cover,
    paint_text_left, poster_label, Button, ButtonKind, CONTROL_H,
};
use egui::{
    popup_above_or_below_widget, vec2, AboveOrBelow, Color32, CornerRadius, CursorIcon, Event, FontId, Id, Key, Margin, Modifiers,
    PointerButton, PopupCloseBehavior, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui,
    WidgetInfo, WidgetType,
};
use crate::window_resize::EDGE_CLEARANCE;
use metal_cloud::state::CloudState;
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipKind, ClipMetadata};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipTypeFilter {
    All,
    Clips,
    Sessions,
    Exports,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveFilter {
    All,
    There,
    NotThere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Newest,
    Longest,
    Biggest,
    Game,
}

#[derive(Debug, Clone)]
pub struct LibraryFilterState {
    pub search_query: String,
    pub clip_type: ClipTypeFilter,
    pub selected_game: Option<String>,
    pub selected_album: Option<String>,
    pub favorites_only: bool,
    /// Back to `All` when Google Drive is disconnected.
    pub drive: DriveFilter,
    pub sort: SortBy,
    pub grid_mode: bool,
    pub selection: Selection,
    /// The clip that was opened last.
    pub selected_clip_id: Option<String>,
    /// A card's right-click menu was open in the last frame.
    pub menu_open: bool,
    /// How dark the title bar is: 0 over the big picture, 1 once something else is under it.
    pub bar_shade: f32,
    /// The search field is open, also while it's empty.
    pub searching: bool,
    /// The mouse press under way closed that menu, so it must not also open a clip.
    pub closing_menu: bool,
}

impl Default for LibraryFilterState {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            clip_type: ClipTypeFilter::All,
            selected_game: None,
            selected_album: None,
            favorites_only: false,
            drive: DriveFilter::All,
            sort: SortBy::Newest,
            grid_mode: true,
            selection: Selection::default(),
            selected_clip_id: None,
            menu_open: false,
            bar_shade: 1.0,
            searching: false,
            closing_menu: false,
        }
    }
}

pub enum LibraryAction {
    None,
    OpenClip(String),
    ToggleFavorite(String),
    Trim(String),
    Share(String),
    Copy(String),
    ShowInFolder(String),
    Rename(String),
    AddToAlbum(String),
    UploadToDrive(String),
    Delete(String),
    /// Something to do with every selected clip.
    Selected(GroupAction),
    /// Clips were dropped on an album, or on "New album".
    Dropped(Vec<PathBuf>, Option<String>),
    /// Clips are being dragged out of the window.
    DragOut(Vec<PathBuf>),
    /// A click that selects. Handled in here.
    Pick(PathBuf),
    OpenStorageModal,
    Import,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupAction {
    Copy,
    /// Take them out of the favorites, if they all are.
    Favorite,
    AddToAlbum,
    Delete,
}

/// Loads and caches local thumbnail JPEG/PNG files directly via `image::open` into `egui::TextureHandle`
/// so thumbnails always render crisply without `file://` URI failures.
pub fn get_or_load_thumbnail<'a>(
    ctx: &egui::Context,
    cache: &'a mut HashMap<PathBuf, TextureHandle>,
    path: &Path,
) -> Option<&'a TextureHandle> {
    if !cache.contains_key(path) {
        let img = image::open(path).ok()?.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        let handle = ctx.load_texture(
            path.to_string_lossy().into_owned(),
            color_img,
            egui::TextureOptions::LINEAR,
        );
        cache.insert(path.to_path_buf(), handle);
    }
    cache.get(path)
}

pub fn filter_clips<'a>(
    clips: &'a [ClipMetadata],
    filter: &LibraryFilterState,
    drive: Option<&CloudState>,
) -> Vec<&'a ClipMetadata> {
    let query = filter.search_query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().map(|w| w.trim_start_matches('#')).collect();
    let mut found: Vec<&ClipMetadata> = clips
        .iter()
        .filter(|c| match filter.clip_type {
            ClipTypeFilter::All => true,
            ClipTypeFilter::Clips => FsLibraryStore::kind_of(c) == ClipKind::Clip,
            ClipTypeFilter::Sessions => FsLibraryStore::kind_of(c) == ClipKind::Session,
            ClipTypeFilter::Exports => FsLibraryStore::kind_of(c) == ClipKind::Export,
        })
        .filter(|c| {
            filter
                .selected_game
                .as_deref()
                .is_none_or(|g| c.game.eq_ignore_ascii_case(g))
        })
        .filter(|c| {
            let picked = filter.selected_album.as_deref();
            picked.is_none_or(|name| c.tags.iter().any(|t| same_tag(t, name)))
        })
        .filter(|c| c.favorite || !filter.favorites_only)
        .filter(|c| match (filter.drive, drive) {
            (DriveFilter::All, _) | (_, None) => true,
            (wanted, Some(drive)) => drive.has_video(&c.id) == (wanted == DriveFilter::There),
        })
        .filter(|c| {
            // Every word has to be somewhere, so "valorant clutch" finds a game and a tag.
            words.is_empty() || {
                let tags = c.tags.join("\n");
                let text = format!("{}\n{}\n{tags}\n{}", c.title, c.game, c.note).to_lowercase();
                words.iter().all(|w| text.contains(w))
            }
        })
        .collect();
    // The library lists the newest first, and clips that are equal stay in that order.
    match filter.sort {
        SortBy::Newest => {}
        SortBy::Longest => found.sort_by(|a, b| b.duration_secs.total_cmp(&a.duration_secs)),
        SortBy::Biggest => found.sort_by_key(|c| std::cmp::Reverse(c.size_bytes)),
        SortBy::Game => found.sort_by_cached_key(|c| c.game.to_lowercase()),
    }
    found
}

/// The clips the library shows, in its order.
pub fn shown_clips<'a>(clips: &'a [ClipMetadata], filter: &LibraryFilterState, drive: &DriveLink) -> Vec<&'a ClipMetadata> {
    filter_clips(clips, filter, drive.connected.then_some(&drive.cloud))
}

pub const SEARCH_FIELD: &str = "library_search";

/// The search field in the title bar.
pub fn search_box(ui: &mut Ui, query: &mut String, width: f32) -> egui::Response {
    search_field(ui, SEARCH_FIELD, "Search clips, tags or notes", query, width)
}

pub fn search_field(ui: &mut Ui, id: &str, hint: &str, query: &mut String, width: f32) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, CONTROL_H), Sense::hover());
    let id = egui::Id::new(id);
    let focused = ui.memory(|m| m.has_focus(id));
    ui.painter().rect_filled(rect, 4.0, BG_CONTROL);
    if focused {
        let line = Rect::from_min_max(rect.left_bottom() - vec2(0.0, 1.5), rect.max);
        ui.painter().rect_filled(line, 0.0, TEXT_PRIMARY);
    }
    let icon = Rect::from_center_size(rect.left_center() + vec2(17.0, 0.0), vec2(15.0, 15.0));
    paint_icon(ui.painter(), icon, VectorIcon::Search, TEXT_MUTED);

    let clear_w = if query.is_empty() { 8.0 } else { 28.0 };
    let field = Rect::from_min_max(
        rect.min + vec2(32.0, 0.0),
        rect.max - vec2(clear_w, 0.0),
    );
    // A child ui, so the field's own width never shifts the rest of the toolbar.
    let resp = ui.new_child(egui::UiBuilder::new().max_rect(field)).add_sized(
        field.size(),
        egui::TextEdit::singleline(query)
            .id(id)
            .frame(false)
            .margin(Margin::ZERO)
            .vertical_align(egui::Align::Center)
            .hint_text(RichText::new(hint).color(TEXT_MUTED)),
    );
    if !query.is_empty() {
        let r = Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), vec2(20.0, 20.0));
        let clear = ui
            .interact(r, id.with("clear"), Sense::click())
            .on_hover_text("Clear search");
        let color = if clear.hovered() { TEXT_PRIMARY } else { TEXT_SECONDARY };
        paint_icon(ui.painter(), r.shrink(4.0), VectorIcon::Close, color);
        if clear.clicked() {
            query.clear();
        }
    }
    resp
}

/// What the filter line says about the whole library.
pub struct LibraryTotals<'a> {
    pub clips: &'a [ClipMetadata],
    pub folder: &'a str,
    pub used_bytes: u64,
    /// The part of `used_bytes` the storage limit applies to, and the part of that it can't delete.
    pub capped_bytes: u64,
    pub protected_bytes: u64,
    pub cap_gb: Option<u32>,
}

/// How many clips there are, the space they use and, when a cap is set, how full it is. Opens
/// storage management.
fn storage_meter(ui: &mut Ui, totals: &LibraryTotals<'_>, shown: usize) -> egui::Response {
    let count = totals.clips.len();
    let noun = if count == 1 { "clip" } else { "clips" };
    let some = if shown == count { String::new() } else { format!("{shown} of ") };
    let text = format!("{some}{count} {noun}, {}", format_bytes(totals.used_bytes));
    let g = fit_text(ui, &text, FontId::proportional(13.0), TEXT_SECONDARY, (ui.available_width() - 16.0).min(260.0));
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 16.0, CONTROL_H), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Manage storage"));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 4.0, BG_HOVER);
    }
    paint_focus(ui, &resp, rect);
    let inner = rect.shrink2(vec2(8.0, 0.0));
    paint_text_left(ui, g, inner.left(), rect.center().y);

    let mut stuck = false;
    if let Some(cap) = totals.cap_gb {
        let cap_bytes = u64::from(cap.max(1)) * 1024 * 1024 * 1024;
        stuck = totals.protected_bytes > cap_bytes;
        let frac = (totals.capped_bytes as f64 / cap_bytes as f64).clamp(0.0, 1.0) as f32;
        // Only once it's nearly full. Until then the tooltip says how much is left.
        if stuck || frac >= 0.8 {
            let y = rect.bottom() - 4.0;
            let track = Rect::from_min_size(egui::pos2(inner.left(), y), vec2(inner.width(), 2.0));
            ui.painter().rect_filled(track, 0.0, BORDER_ACTIVE);
            let fill = Rect::from_min_size(track.min, vec2(track.width() * frac, 2.0));
            let color = if stuck { STATUS_DANGER } else { TEXT_ON_PICTURE };
            ui.painter().rect_filled(fill, 0.0, color);
        }
    }
    let folder = totals.folder;
    let tip = match totals.cap_gb {
        Some(_) if stuck => format!("Favorites are over the storage limit. Manage storage in {folder}"),
        Some(cap) => {
            format!("{} of {cap} GB used in {folder}. Manage storage", format_bytes(totals.capped_bytes))
        }
        None => format!("Saved in {folder}. Manage storage"),
    };
    resp.on_hover_text(tip)
}

/// Only an icon, because a small window has no room for a third wide drop-down.
fn icon_menu<T: Copy + PartialEq>(
    ui: &mut Ui,
    (id, icon, tip): (&str, VectorIcon, &str),
    options: &[(T, &str)],
    picked: &mut T,
) {
    let button = icon_button(ui, icon, CONTROL_H, *picked != options[0].0, tip);
    let menu = Id::new(id);
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(menu));
    }
    // With only one clip, or in a small window, the filters are at the very bottom.
    let height = options.len() as f32 * 40.0 + 16.0;
    let fits = button.rect.bottom() + height < ui.ctx().screen_rect().bottom();
    let side = if fits { AboveOrBelow::Below } else { AboveOrBelow::Above };
    popup_above_or_below_widget(ui, menu, &button, side, PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_width(160.0);
        for (option, text) in options {
            if ui.selectable_label(picked == option, *text).clicked() {
                *picked = *option;
            }
        }
    });
}

pub const SORT_MENU: &str = "sort_menu";

fn sort_menu(ui: &mut Ui, sort: &mut SortBy) {
    let options = [
        (SortBy::Newest, "Newest first"),
        (SortBy::Longest, "Longest first"),
        (SortBy::Biggest, "Biggest first"),
        (SortBy::Game, "By game"),
    ];
    let now = options.iter().find(|o| o.0 == *sort).map_or("", |o| o.1);
    icon_menu(ui, (SORT_MENU, VectorIcon::Sort, &format!("Sort: {now}")), &options, sort);
}

pub const DRIVE_FILTER_MENU: &str = "drive_filter_menu";

fn drive_filter(ui: &mut Ui, picked: &mut DriveFilter) {
    let options = [
        (DriveFilter::All, "All Clips"),
        (DriveFilter::There, "On Google Drive"),
        (DriveFilter::NotThere, "Not on Google Drive"),
    ];
    let tip = match picked {
        DriveFilter::All => "Filter by Google Drive",
        DriveFilter::There => "Only clips on Google Drive",
        DriveFilter::NotThere => "Only clips not on Google Drive",
    };
    icon_menu(ui, (DRIVE_FILTER_MENU, VectorIcon::HardDrive, tip), &options, picked);
}

fn show_filter_controls(
    ui: &mut Ui,
    clips: &[ClipMetadata],
    filter: &mut LibraryFilterState,
    drive_connected: bool,
) {
    let combo_max = if ui.available_width() < 700.0 { 150.0 } else { 220.0 };
    let games: BTreeSet<&str> = clips.iter().map(|c| c.game.as_str()).collect();
    let current = filter.selected_game.as_deref().unwrap_or("All games").to_owned();
    combo("game_filter_combo", combo_width(ui, &current, combo_max), &current).show_ui(ui, |ui| {
        if ui
            .selectable_label(filter.selected_game.is_none(), "All games")
            .clicked()
        {
            filter.selected_game = None;
        }
        for g in games {
            let selected = filter.selected_game.as_deref() == Some(g);
            if ui.selectable_label(selected, g).clicked() {
                filter.selected_game = Some(g.to_string());
            }
        }
    });

    let current = filter
        .selected_album
        .as_deref()
        .unwrap_or("All albums")
        .to_owned();
    combo("album_filter_combo", combo_width(ui, &current, combo_max), &current).show_ui(ui, |ui| {
        let picked = &mut filter.selected_album;
        if ui.selectable_label(picked.is_none(), "All albums").clicked() {
            *picked = None;
        }
        let names = albums(clips);
        if names.is_empty() {
            hint(ui, "Right-click a clip to add it to one.");
        }
        for name in names {
            let selected = picked.as_deref().is_some_and(|p| same_tag(p, &name));
            if ui.selectable_label(selected, &name).clicked() {
                *picked = Some(name);
            }
        }
    });

    let (icon, color, tip) = if filter.favorites_only {
        (VectorIcon::StarFilled, ACCENT_AMBER, "Show all clips")
    } else {
        (VectorIcon::Star, TEXT_PRIMARY, "Show only favorites")
    };
    let g = fit_text(ui, "Favorites", FontId::proportional(13.0), TEXT_PRIMARY, 100.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 42.0, CONTROL_H), Sense::click());
    resp.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, true, filter.favorites_only, "Favorites")
    });
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 4.0, BG_HOVER);
    }
    paint_focus(ui, &resp, rect);
    let star = Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(16.0, 16.0));
    paint_icon(ui.painter(), star, icon, color);
    paint_text_left(ui, g, rect.left() + 32.0, rect.center().y);
    if resp.on_hover_text(tip).clicked() {
        filter.favorites_only = !filter.favorites_only;
    }
    if drive_connected {
        drive_filter(ui, &mut filter.drive);
    }
}

pub const IMPORT: &str = "Import videos";

/// The line of small text between the big picture and the clips.
fn show_filter_line(
    ui: &mut Ui,
    totals: &LibraryTotals<'_>,
    shown: usize,
    filter: &mut LibraryFilterState,
    drive_connected: bool,
) -> LibraryAction {
    let mut action = LibraryAction::None;
    ui.spacing_mut().item_spacing.x = 4.0;
    show_filter_controls(ui, totals.clips, filter, drive_connected);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let view = |ui: &mut Ui, icon, on: bool, tip: &str| {
            let color = if on { TEXT_PRIMARY } else { TEXT_MUTED };
            ghost_icon_button(ui, icon, CONTROL_H, color, BG_HOVER, tip).clicked()
        };
        if view(ui, VectorIcon::List, !filter.grid_mode, "List view") {
            filter.grid_mode = false;
        }
        if view(ui, VectorIcon::Grid, filter.grid_mode, "Grid view") {
            filter.grid_mode = true;
        }
        sort_menu(ui, &mut filter.sort);
        if view(ui, VectorIcon::Plus, true, IMPORT) {
            action = LibraryAction::Import;
        }
        if storage_meter(ui, totals, shown).clicked() {
            action = LibraryAction::OpenStorageModal;
        }
    });
    action
}

const GROUP: [(VectorIcon, &str, GroupAction); 4] = [
    (VectorIcon::Clipboard, "Copy", GroupAction::Copy),
    (VectorIcon::Star, "Favorite", GroupAction::Favorite),
    (VectorIcon::Plus, "Add to album", GroupAction::AddToAlbum),
    (VectorIcon::Trash, "Delete", GroupAction::Delete),
];

fn group_name(selection: &Selection, name: &'static str, action: GroupAction) -> &'static str {
    if action == GroupAction::Favorite && selection.all_favorites { "Unfavorite" } else { name }
}

/// Takes the place of the filters while clips are selected.
fn show_selection_line(ui: &mut Ui, selection: &mut Selection) -> LibraryAction {
    let mut action = LibraryAction::None;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(8.0);
    let text = format!("{}, {}", count_clips(selection.len() as u32), format_bytes(selection.bytes));
    let text = fit_text(ui, &text, semibold(13.5), ACCENT_AMBER, 220.0);
    let (rect, _) = ui.allocate_exact_size(vec2(text.size().x + 12.0, CONTROL_H), Sense::hover());
    paint_text_left(ui, text, rect.left(), rect.center().y);
    for (icon, name, what) in GROUP {
        let name = group_name(selection, name, what);
        if ui.add(Button::new(ButtonKind::Secondary, name).icon(icon)).clicked() {
            action = LibraryAction::Selected(what);
        }
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let clear = ghost_icon_button(ui, VectorIcon::Close, CONTROL_H, TEXT_PRIMARY, BG_HOVER, "Clear selection");
        if clear.clicked() {
            selection.clear();
        }
    });
    action
}

/// As high as the title bar, which lies over the library.
const TOP: f32 = 48.0;
const FILTER_H: f32 = 52.0;
const CARD_GAP: f32 = 8.0;
const LIST_ROW_H: f32 = 60.0;
const MENU_W: f32 = 190.0;
/// Room below the last clip.
const BOTTOM: f32 = 16.0;
/// Dark enough behind an icon to see it on a white picture.
const PLATE: Color32 = Color32::from_black_alpha(190);

const DRIVE_BADGE_H: f32 = 20.0;

/// How a clip stands with Google Drive, with its middle left (or right) at `anchor`. On a
/// thumbnail it needs a `plate`.
fn drive_badge(ui: &Ui, badge: DriveBadge, card: &egui::Response, anchor: Pos2, right: bool, plate: bool) {
    let (icon, color, tip) = match badge {
        DriveBadge::Waiting => (VectorIcon::Clock, TEXT_ON_PICTURE, "Waiting to upload to Google Drive"),
        DriveBadge::Uploading { .. } => (VectorIcon::Upload, TEXT_PRIMARY, "Uploading to Google Drive"),
        DriveBadge::Done => (VectorIcon::HardDrive, TEXT_ON_PICTURE, "On Google Drive"),
        DriveBadge::Failed => (VectorIcon::Warning, STATUS_DANGER, "Couldn't be uploaded to Google Drive"),
    };
    let percent = match badge {
        DriveBadge::Uploading { percent } => {
            Some(fit_text(ui, &format!("{percent}%"), mono(11.0), TEXT_PRIMARY, 40.0))
        }
        _ => None,
    };
    let width = 24.0 + percent.as_ref().map_or(0.0, |g| g.size().x + 5.0);
    let left = if right { anchor.x - width } else { anchor.x };
    let rect = Rect::from_min_size(Pos2::new(left, anchor.y - DRIVE_BADGE_H / 2.0), vec2(width, DRIVE_BADGE_H));
    if plate {
        ui.painter().rect_filled(rect, 4.0, PLATE);
    }
    let glyph = Rect::from_center_size(rect.left_center() + vec2(12.0, 0.0), vec2(13.0, 13.0));
    paint_icon(ui.painter(), glyph, icon, color);
    if let Some(percent) = percent {
        paint_text_left(ui, percent, rect.left() + 22.0, rect.center().y);
    }
    let resp = ui.interact(rect, card.id.with("drive"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, tip));
    resp.on_hover_text(tip);
}

/// Pictures read from disk in one frame. More would hold up scrolling.
const LOADS_PER_FRAME: u32 = 3;
/// Pictures kept besides the ones on screen, about 0.9 MB each.
const KEPT_PICTURES: usize = 24;

/// The clip's picture, or `None` while it isn't there or hasn't been read yet.
fn thumbnail(ctx: &egui::Context, pictures: &mut Pictures<'_>, clip: &ClipMetadata) -> Option<TextureHandle> {
    let thumbs = &mut *pictures.thumbs;
    let path = clip.thumbnail_path.as_ref().filter(|_| pictures.uncovered.as_ref() != Some(&clip.id))?;
    if !thumbs.contains_key(path) {
        let id = egui::Id::new("thumbnails_read");
        let now = ctx.cumulative_pass_nr();
        let read = ctx.data(|d| d.get_temp::<(u64, u32)>(id)).filter(|(at, _)| *at == now);
        let read = read.map_or(0, |(_, n)| n);
        if read >= LOADS_PER_FRAME {
            ctx.request_repaint();
            return None;
        }
        ctx.data_mut(|d| d.insert_temp(id, (now, read + 1)));
    }
    get_or_load_thumbnail(ctx, thumbs, path).cloned()
}

fn paint_thumbnail(ui: &Ui, pictures: &mut Pictures<'_>, clip: &ClipMetadata, rect: Rect) {
    if let Some(tex) = thumbnail(ui.ctx(), pictures, clip) {
        paint_image_cover(ui, &tex, rect, CornerRadius::ZERO);
        return;
    }
    ui.painter().rect_filled(rect, 0.0, BG_SURFACE);
    if clip.thumbnail_path.is_none() {
        let side = (rect.height() * 0.3).min(32.0);
        let icon = Rect::from_center_size(rect.center(), vec2(side, side));
        paint_icon(ui.painter(), icon, VectorIcon::Filmstrip, TEXT_FAINT);
    }
}

const SELECTED_TINT: f32 = 0.16;

/// The round box that selects a clip. An empty one shows only when there's a reason to look for it.
fn select_box(ui: &Ui, clip: &ClipMetadata, card: &egui::Response, center: Pos2, selection: &Selection) -> bool {
    let on = selection.contains(clip);
    let rect = Rect::from_center_size(center, vec2(28.0, 28.0));
    let resp = ui.interact(rect, card.id.with("select"), Sense::click());
    let tip = if on { "Selected" } else { "Select" };
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, tip));
    if on || !selection.is_empty() || card.contains_pointer() || resp.hovered() || resp.has_focus() {
        let p = ui.painter();
        p.circle_filled(center, 10.0, if on { ACCENT_AMBER } else { PLATE });
        if on {
            let check = Rect::from_center_size(center, vec2(14.0, 14.0));
            paint_icon(p, check, VectorIcon::Check, BG_CANVAS);
        }
        if !on || resp.has_focus() {
            let lit = resp.hovered() || resp.has_focus();
            let color = if lit { TEXT_PRIMARY } else { TEXT_ON_PICTURE };
            p.circle_stroke(center, 10.0, Stroke::new(1.5_f32, color));
        }
    }
    resp.on_hover_text(tip).clicked()
}

/// Beside a clip that was never opened.
fn new_dot(ui: &Ui, clip: &ClipMetadata, card: &egui::Response, center: Pos2) {
    if clip.is_new {
        ui.painter().circle_filled(center, 3.5, TEXT_PRIMARY);
        let area = Rect::from_center_size(center, vec2(16.0, 16.0));
        let resp = ui.interact(area, card.id.with("new"), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, "New"));
        resp.on_hover_text("New: you haven't opened it yet");
    }
}

/// Star over a card or row. An empty one shows only when there's a reason to look for it.
fn favorite_star(ui: &Ui, clip: &ClipMetadata, card: &egui::Response, center: Pos2, plate: bool) -> bool {
    let rect = Rect::from_center_size(center, vec2(28.0, 28.0));
    let resp = ui.interact(rect, card.id.with("favorite"), Sense::click());
    let (icon, tip) = favorite_look(clip.favorite);
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, clip.favorite, tip));
    let lit = resp.hovered() || resp.has_focus();
    if clip.favorite || lit || card.contains_pointer() || card.has_focus() {
        if plate {
            ui.painter().circle_filled(center, 13.0, PLATE);
        }
        let color = match (clip.favorite, lit) {
            (true, _) => ACCENT_AMBER,
            (false, true) => TEXT_PRIMARY,
            (false, false) => TEXT_ON_PICTURE,
        };
        paint_icon(ui.painter(), rect.shrink(6.0), icon, color);
        if resp.has_focus() {
            ui.painter().circle_stroke(center, 13.0, Stroke::new(1.5_f32, TEXT_PRIMARY));
        }
    }
    resp.on_hover_text(tip).clicked()
}

fn menu_item(ui: &mut Ui, icon: VectorIcon, text: &str, enabled: bool) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(MENU_W, 30.0), sense);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    let lit = enabled && (resp.hovered() || resp.has_focus());
    if lit {
        ui.painter().rect_filled(rect, 4.0, BG_HOVER);
    }
    let (icon_color, text_color) = match (icon, lit) {
        _ if !enabled => (TEXT_MUTED, TEXT_MUTED),
        (VectorIcon::Trash, _) => (STATUS_DANGER, STATUS_DANGER),
        (_, true) => (TEXT_PRIMARY, TEXT_PRIMARY),
        (_, false) => (TEXT_SECONDARY, TEXT_PRIMARY),
    };
    let y = rect.center().y;
    let glyph = Rect::from_center_size(Pos2::new(rect.left() + 17.0, y), vec2(16.0, 16.0));
    paint_icon(ui.painter(), glyph, icon, icon_color);
    let text = fit_text(ui, text, FontId::proportional(13.0), text_color, MENU_W - 44.0);
    paint_text_left(ui, text, rect.left() + 36.0, y);
    if resp.clicked() {
        ui.close_menu();
    }
    resp.clicked()
}

/// What can be done with a clip without opening it first. `drive` is what's on Google Drive, if
/// it's connected.
fn clip_menu(ui: &mut Ui, clip: &ClipMetadata, drive: Option<&CloudState>) -> LibraryAction {
    ui.spacing_mut().item_spacing.y = 2.0;
    let (star, favorite) = favorite_look(clip.favorite);
    type Make = fn(String) -> LibraryAction;
    let groups: [&[(VectorIcon, &str, Make)]; 3] = [
        &[
            (VectorIcon::Play, "Open", LibraryAction::OpenClip),
            (VectorIcon::Scissors, "Trim", LibraryAction::Trim),
            (VectorIcon::Upload, "Share", LibraryAction::Share),
        ],
        &[
            (VectorIcon::Clipboard, "Copy", LibraryAction::Copy),
            (VectorIcon::Folder, "Show in folder", LibraryAction::ShowInFolder),
            (VectorIcon::Pencil, "Rename", LibraryAction::Rename),
            (VectorIcon::Plus, "Add to album", LibraryAction::AddToAlbum),
            (star, favorite, LibraryAction::ToggleFavorite),
        ],
        &[(VectorIcon::Trash, "Delete", LibraryAction::Delete)],
    ];
    let mut action = LibraryAction::None;
    for (i, group) in groups.into_iter().enumerate() {
        if i > 0 {
            ui.add(egui::Separator::default().spacing(8.0));
        }
        for (icon, text, make) in group {
            if menu_item(ui, *icon, text, true) {
                action = make(clip.id.clone());
            }
        }
        if let Some(drive) = drive.filter(|_| i == 1) {
            let there = drive.has_video(&clip.id);
            let text = if there { "On Google Drive" } else { "Upload to Google Drive" };
            if menu_item(ui, VectorIcon::HardDrive, text, !there) {
                action = LibraryAction::UploadToDrive(clip.id.clone());
            }
        }
    }
    action
}

/// The same for every selected clip.
fn group_menu(ui: &mut Ui, selection: &Selection) -> LibraryAction {
    ui.spacing_mut().item_spacing.y = 2.0;
    hint(ui, &format!("{} selected", count_clips(selection.len() as u32)));
    let mut action = LibraryAction::None;
    for (icon, name, what) in GROUP {
        if menu_item(ui, icon, group_name(selection, name, what), true) {
            action = LibraryAction::Selected(what);
        }
    }
    action
}

/// The whole card as a button. Known by its clip rather than its place, so an open menu stays with
/// the clip it was opened on when a new one arrives.
fn card_response(ui: &mut Ui, clip: &ClipMetadata, rect: Rect) -> egui::Response {
    let resp = ui.interact(rect, egui::Id::new(("clip_card", &clip.file_path)), Sense::click_and_drag());
    resp.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, true, format!("Open {} clip", clip.game))
    });
    if resp.gained_focus() {
        // The keyboard can go to a clip that's only partly on screen.
        ui.scroll_to_rect(rect.expand2(vec2(0.0, TOP + FILTER_H)), None);
    }
    resp
}

fn clicked_action(
    clip: &ClipMetadata,
    card: &egui::Response,
    (star, select): (bool, bool),
    filter: &mut LibraryFilterState,
    drive: Option<&DriveLink>,
) -> LibraryAction {
    let mut picked = LibraryAction::None;
    let in_group = filter.selection.len() > 1 && filter.selection.contains(clip);
    card.context_menu(|ui| {
        picked = match in_group {
            true => group_menu(ui, &filter.selection),
            false => clip_menu(ui, clip, drive.map(|d| &d.cloud)),
        }
    });
    let from = dragged_from(card).filter(|_| filter.selection.drag.is_none() && !filter.closing_menu);
    if let Some(from) = from {
        filter.selection.drag(clip, from);
    }
    filter.menu_open |= card.context_menu_opened();
    if !matches!(picked, LibraryAction::None) || filter.closing_menu {
        picked
    } else if star {
        LibraryAction::ToggleFavorite(clip.id.clone())
    } else if select {
        LibraryAction::Pick(clip.file_path.clone())
    } else if card.clicked() {
        let keys = card.ctx.input(|i| i.modifiers);
        match keys.command || keys.shift || !filter.selection.is_empty() {
            true => LibraryAction::Pick(clip.file_path.clone()),
            false => LibraryAction::OpenClip(clip.id.clone()),
        }
    } else {
        LibraryAction::None
    }
}

/// The file name says nothing the rest doesn't, so only the user's titles show.
fn heading(clip: &ClipMetadata) -> &str {
    if FsLibraryStore::is_auto_title(&clip.title) { &clip.game } else { &clip.title }
}

/// `Export` or `Session`. A clip needs no name.
fn kind_name(clip: &ClipMetadata) -> Option<&'static str> {
    match FsLibraryStore::kind_of(clip) {
        ClipKind::Export => Some("Export"),
        ClipKind::Session => Some("Session"),
        ClipKind::Clip => None,
    }
}

/// Details in one line, set apart by space alone.
fn details_line(parts: impl IntoIterator<Item = String>) -> String {
    let parts: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    parts.join("    ")
}

fn tags_text(clip: &ClipMetadata) -> String {
    clip.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join("  ")
}

/// Nothing until the clip's length is known.
fn length(clip: &ClipMetadata) -> String {
    if clip.duration_secs > 0.0 { format_duration(clip.duration_secs) } else { String::new() }
}

fn when(clip: &ClipMetadata) -> String {
    format_when(clip.created_at, chrono::Local::now())
}

fn clip_card(
    ui: &mut Ui,
    clip: &ClipMetadata,
    place: Rect,
    filter: &mut LibraryFilterState,
    pictures: &mut Pictures<'_>,
    drive: Option<&DriveLink>,
) -> LibraryAction {
    let resp = card_response(ui, clip, place);
    let lit = resp.contains_pointer() || resp.has_focus();
    let t = ui.ctx().animate_bool_responsive(resp.id.with("lit"), lit);
    // It grows into the gap around it, and no further.
    let rect = place.expand(t * (CARD_GAP * 0.5 - 1.0));
    paint_thumbnail(ui, pictures, clip, rect);
    pictures.hover.show(ui, clip, &resp, place, rect);

    // Clear of the amber line that comes with the details.
    let inner = rect.shrink2(vec2(12.0, 11.0 + 2.0 * t));
    let duration = details_line([
        kind_name(clip).unwrap_or_default().to_owned(),
        length(clip),
    ]);
    let duration = fit_text(ui, &duration, FontId::proportional(12.5), TEXT_PRIMARY, inner.width() * 0.6);
    let title_w = inner.width() - duration.size().x - 14.0;
    let title = fit_poster(ui, heading(clip), &[25.0, 21.0, 18.0], TEXT_PRIMARY, title_w, 2);
    // What's below the title only shows while the clip is looked at.
    let more = if t > 0.0 { 19.0 * t } else { 0.0 };
    let title_h = title.height();
    let shade = (title_h + 56.0 + more).min(rect.height());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    paint_scrim(&p, rect.with_min_y(rect.bottom() - shade), 215);
    title.paint(&p, Pos2::new(inner.left(), inner.bottom() - title_h - more));
    let g_pos = Pos2::new(
        inner.right() - duration.size().x,
        inner.bottom() - duration.size().y + 3.0 - more,
    );
    new_dot(ui, clip, &resp, g_pos + vec2(-10.0, duration.size().y * 0.5));
    p.galley(g_pos, duration, TEXT_PRIMARY);
    if t > 0.0 {
        let game = if FsLibraryStore::is_auto_title(&clip.title) { "" } else { &clip.game };
        let meta = [game.to_owned(), format_bytes(clip.size_bytes), when(clip), tags_text(clip)];
        let font = FontId::proportional(12.0);
        let color = TEXT_ON_PICTURE.gamma_multiply(t);
        let meta = fit_text(ui, &details_line(meta), font, color, inner.width());
        p.galley(Pos2::new(inner.left(), inner.bottom() - meta.size().y + 3.0), meta, color);
    }

    let selected = filter.selected_clip_id.as_ref() == Some(&clip.id);
    let line = if selected { 1.0 } else { t };
    if line > 0.0 {
        let line = Rect::from_min_size(rect.left_bottom() - vec2(0.0, 3.0), vec2(rect.width() * line, 3.0));
        p.rect_filled(line, 0.0, ACCENT_AMBER);
    }
    if filter.selection.contains(clip) {
        p.rect_filled(rect, 0.0, ACCENT_AMBER.gamma_multiply(SELECTED_TINT));
        p.rect_stroke(rect, 0.0, Stroke::new(3.0_f32, ACCENT_AMBER), StrokeKind::Inside);
    }
    if resp.has_focus() {
        p.rect_stroke(rect, 0.0, Stroke::new(2.0_f32, TEXT_PRIMARY), StrokeKind::Inside);
    }
    if let Some(badge) = drive.and_then(|d| d.badge(clip)) {
        drive_badge(ui, badge, &resp, rect.right_top() + vec2(-40.0, 22.0), true, true);
    }
    let star = favorite_star(ui, clip, &resp, rect.right_top() + vec2(-22.0, 22.0), true);
    let select = select_box(ui, clip, &resp, rect.left_top() + vec2(22.0, 22.0), &filter.selection);
    clicked_action(clip, &resp, (star, select), filter, drive)
}

/// Darkens the lower part of a picture, so that white text can be read on any.
fn paint_scrim(p: &egui::Painter, rect: Rect, alpha: u8) {
    let (top, bottom) = rect.split_top_bottom_at_fraction(0.6);
    let middle = Color32::from_black_alpha((f32::from(alpha) * 0.72) as u8);
    paint_fade(p, top, Color32::TRANSPARENT, middle, false);
    paint_fade(p, bottom, middle, Color32::from_black_alpha(alpha), false);
}

fn clip_row(
    ui: &mut Ui,
    clip: &ClipMetadata,
    rect: Rect,
    filter: &mut LibraryFilterState,
    pictures: &mut Pictures<'_>,
    drive: Option<&DriveLink>,
) -> LibraryAction {
    let resp = card_response(ui, clip, rect);
    if resp.contains_pointer() || resp.has_focus() {
        ui.painter().rect_filled(rect, 0.0, BG_SURFACE);
    }
    let selected = filter.selection.contains(clip);
    if selected {
        ui.painter().rect_filled(rect, 0.0, ACCENT_AMBER.gamma_multiply(SELECTED_TINT));
    }
    let thumb = Rect::from_min_size(rect.min, vec2(LIST_ROW_H * 16.0 / 9.0, LIST_ROW_H));
    paint_thumbnail(ui, pictures, clip, thumb.shrink2(vec2(0.0, 2.0)));
    if selected || filter.selected_clip_id.as_ref() == Some(&clip.id) {
        let mark = Rect::from_min_size(rect.min + vec2(0.0, 2.0), vec2(3.0, LIST_ROW_H - 4.0));
        ui.painter().rect_filled(mark, 0.0, ACCENT_AMBER);
    }
    paint_focus(ui, &resp, rect);

    // Fixed right-hand columns, so values line up from row to row.
    let y = rect.center().y;
    let star = favorite_star(ui, clip, &resp, Pos2::new(rect.right() - 22.0, y), false);
    let mut x = rect.right() - 48.0;
    if let Some(drive) = drive {
        if let Some(badge) = drive.badge(clip) {
            drive_badge(ui, badge, &resp, Pos2::new(x + 6.0, y), true, false);
        }
        x -= 54.0;
    }
    let when_w = if rect.width() < 760.0 { 118.0 } else { 150.0 };
    for (text, col_w, color) in [
        (length(clip), 64.0, TEXT_PRIMARY),
        (format_bytes(clip.size_bytes), 84.0, TEXT_SECONDARY),
        (when(clip), when_w, TEXT_SECONDARY),
    ] {
        let g = fit_text(ui, &text, FontId::proportional(13.0), color, col_w - 8.0);
        let left = x - g.size().x;
        paint_text_left(ui, g, left, y);
        x -= col_w;
    }

    new_dot(ui, clip, &resp, Pos2::new(thumb.right() + 9.0, y - 10.0));
    let left = thumb.right() + 18.0;
    let text_w = (x - left - 12.0).max(40.0);
    let title = fit_poster(ui, heading(clip), &[19.0], TEXT_PRIMARY, text_w, 1);
    title.paint(ui.painter(), Pos2::new(left, y - 19.0));
    let about = [
        kind_name(clip).unwrap_or_default().to_owned(),
        if heading(clip) == clip.game { String::new() } else { clip.game.clone() },
        tags_text(clip),
    ];
    let font = FontId::proportional(12.5);
    let about = fit_text(ui, &details_line(about), font, TEXT_SECONDARY, text_w);
    paint_text_left(ui, about, left, y + 13.0);
    let select = select_box(ui, clip, &resp, rect.left_center() + vec2(20.0, 0.0), &filter.selection);
    clicked_action(clip, &resp, (star, select), filter, drive)
}

/// The newest clip, over the whole width and under the title bar.
fn show_hero(
    ui: &mut Ui,
    clip: &ClipMetadata,
    rect: Rect,
    margin: f32,
    filter: &mut LibraryFilterState,
    pictures: &mut Pictures<'_>,
    drive: Option<&DriveLink>,
) -> LibraryAction {
    // The window is resized at its edges, which the picture runs into, and moved by its title bar.
    let below_bar = ui.clip_rect().top() + TOP;
    let free = rect.shrink2(vec2(EDGE_CLEARANCE, 0.0)).with_min_y(rect.top().max(below_bar));
    let resp = card_response(ui, clip, free);
    let p = ui.painter().clone();
    if let Some(small) = thumbnail(ui.ctx(), pictures, clip) {
        let seek = crate::app::usual_moment(clip.duration_secs);
        let big = pictures.big.get(ui.ctx(), clip, small.id(), seek, rect.width());
        paint_image_cover(ui, big.unwrap_or(&small), rect, CornerRadius::ZERO);
        // The title may be on snow, so what's behind it is always dark.
        let side = rect.with_max_x(rect.left() + rect.width() * 0.62);
        paint_fade(&p, side, Color32::from_black_alpha(205), Color32::TRANSPARENT, true);
        paint_scrim(&p, rect.with_min_y(rect.center().y), 170);
        let end = rect.with_min_y(rect.bottom() - rect.height() * 0.2);
        paint_fade(&p, end, BG_CANVAS.gamma_multiply(0.0), BG_CANVAS, false);
    }

    let inner = rect.shrink2(vec2(margin, 0.0));
    let mut y = rect.bottom() - 24.0 - HERO_BUTTON_H;
    let row = Rect::from_min_size(Pos2::new(inner.left(), y), vec2(inner.width(), HERO_BUTTON_H));
    let mut action = LibraryAction::None;
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(layout));
    let ui = &mut buttons;
    ui.set_clip_rect(ui.clip_rect().with_min_y(below_bar));
    ui.spacing_mut().item_spacing.x = 6.0;
    let button = |kind, text| Button::new(kind, text).height(HERO_BUTTON_H);
    if ui.add(button(ButtonKind::Primary, "Play").icon(VectorIcon::Play)).clicked() {
        action = LibraryAction::OpenClip(clip.id.clone());
    }
    ui.add_space(4.0);
    if ui.add(button(ButtonKind::Secondary, "Trim")).clicked() {
        action = LibraryAction::Trim(clip.id.clone());
    }
    if ui.add(button(ButtonKind::Secondary, "Share")).clicked() {
        action = LibraryAction::Share(clip.id.clone());
    }
    let (icon, tip) = favorite_look(clip.favorite);
    let color = if clip.favorite { ACCENT_AMBER } else { TEXT_PRIMARY };
    let star = ghost_icon_button(ui, icon, HERO_BUTTON_H, color, BG_HOVER, tip).clicked();

    y -= 24.0;
    let meta = details_line([
        kind_name(clip).unwrap_or_default().to_owned(),
        clip.game.clone(),
        length(clip),
        when(clip),
        tags_text(clip),
    ]);
    let max_w = (inner.width() * 0.56).max(320.0).min(inner.width());
    let meta = fit_text(ui, &meta, FontId::proportional(13.5), TEXT_ON_PICTURE, max_w);
    let left = inner.left() + if clip.is_new { 14.0 } else { 0.0 };
    new_dot(ui, clip, &resp, Pos2::new(inner.left() + 4.0, y));
    let badge_at = Pos2::new(left + meta.size().x + 14.0, y);
    paint_text_left(ui, meta, left, y);
    if let Some(badge) = drive.and_then(|d| d.badge(clip)) {
        drive_badge(ui, badge, &resp, badge_at, false, true);
    }
    y -= 20.0;
    // Two short lines are read faster than one across the picture, and leave more of it.
    let title_w = (inner.width() * 0.4).max(300.0).min(inner.width());
    let full = (rect.height() * 0.165).clamp(40.0, 136.0);
    let sizes = [1.0, 0.82, 0.66, 0.52].map(|part| (full * part).round());
    let room = y - rect.top() - TOP;
    let rows = if room > full * 2.2 { 2 } else { 1 };
    let title = fit_poster(ui, heading(clip), &sizes, TEXT_PRIMARY, title_w, rows);
    let at = Pos2::new(inner.left(), y - title.height());
    title.paint(&p, at);
    if filter.selection.contains(clip) {
        p.rect_filled(rect, 0.0, ACCENT_AMBER.gamma_multiply(SELECTED_TINT));
        p.rect_stroke(rect, 0.0, Stroke::new(3.0_f32, ACCENT_AMBER), StrokeKind::Inside);
    }
    if resp.has_focus() {
        let stroke = Stroke::new(2.0_f32, TEXT_PRIMARY);
        p.rect_stroke(rect.shrink(1.0), 0.0, stroke, StrokeKind::Inside);
    }
    let select = select_box(ui, clip, &resp, Pos2::new(inner.left() + 10.0, rect.top() + TOP + 22.0), &filter.selection);
    let picked = clicked_action(clip, &resp, (star, select), filter, drive);
    if matches!(picked, LibraryAction::None) && !filter.closing_menu { action } else { picked }
}

const HERO_BUTTON_H: f32 = 34.0;

/// Where the library's pictures come from.
pub struct Pictures<'a> {
    pub thumbs: &'a mut HashMap<PathBuf, TextureHandle>,
    pub big: &'a mut BigPicture,
    pub hover: &'a mut HoverPreview,
    /// The clip whose pictures may still show what's hidden by now, so they aren't used.
    pub uncovered: Option<String>,
}

fn show_no_matches(ui: &mut Ui, filter: &mut LibraryFilterState) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.28).max(24.0));
        poster_label(ui, "No clips match", 44.0);
        ui.add_space(10.0);
        ui.label(RichText::new("Try a different search or filter.").color(TEXT_SECONDARY));
        ui.add_space(8.0);
        if ui.add(Button::new(ButtonKind::Primary, "Clear Filters")).clicked() {
            filter.search_query.clear();
            filter.clip_type = ClipTypeFilter::All;
            filter.selected_game = None;
            filter.selected_album = None;
            filter.favorites_only = false;
            filter.drive = DriveFilter::All;
        }
    });
}

/// Columns and the width of a card. Larger windows show larger pictures, not only more.
fn grid(width: f32) -> (usize, f32) {
    let wanted = (width * 0.2).clamp(228.0, 420.0);
    let cols = ((width + CARD_GAP) / (wanted + CARD_GAP)).floor().max(1.0);
    (cols as usize, ((width - (cols - 1.0) * CARD_GAP) / cols).floor())
}

fn use_keys(ui: &Ui, clips: &[&ClipMetadata], selection: &mut Selection) -> LibraryAction {
    let ctx = ui.ctx();
    let elsewhere = ctx.memory(|m| {
        m.any_popup_open() || m.top_modal_layer().is_some() || m.has_focus(Id::new(SEARCH_FIELD))
    });
    if elsewhere {
        return LibraryAction::None;
    }
    let pressed = |keys, key| ctx.input_mut(|i| i.consume_key(keys, key));
    if pressed(Modifiers::COMMAND, Key::A) {
        selection.all(clips);
    }
    if pressed(Modifiers::NONE, Key::Escape) {
        match selection.drag {
            Some(_) => selection.drag = Some(Drag::Over),
            None => selection.clear(),
        }
    }
    if selection.is_empty() {
        LibraryAction::None
    } else if pressed(Modifiers::NONE, Key::Delete) {
        LibraryAction::Selected(GroupAction::Delete)
    } else if ctx.input(|i| i.events.contains(&Event::Copy)) {
        LibraryAction::Selected(GroupAction::Copy)
    } else {
        LibraryAction::None
    }
}

/// Where the mouse began to drag this, if it does. Only holding it still isn't dragging.
fn dragged_from(resp: &egui::Response) -> Option<Pos2> {
    let (from, to) = resp.ctx.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos()));
    // Without a place, the mouse has left the window.
    from.filter(|from| resp.dragged_by(PointerButton::Primary) && to.is_none_or(|to| from.distance(to) > 6.0))
}

/// Draws the box that selects the clips it touches, and scrolls when the mouse gets near an end of
/// the list. `top` is where the scrolled contents start.
fn follow_box(
    ui: &Ui,
    empty: &egui::Response,
    selection: &mut Selection,
    clips: &[&ClipMetadata],
    top: f32,
    area: Rect,
    touched: &mut dyn FnMut(Rect) -> HashSet<PathBuf>,
) {
    let (at, keys) = ui.input(|i| (i.pointer.interact_pos(), i.modifiers));
    let Some(at) = at else { return };
    if let Some(start) = dragged_from(empty).filter(|_| selection.drag.is_none()) {
        let kept = if keys.command || keys.shift { selection.files().clone() } else { HashSet::new() };
        selection.drag = Some(Drag::Box { from: start - vec2(0.0, top), kept });
    }
    let Some(Drag::Box { from, kept }) = &selection.drag else { return };
    let drawn = Rect::from_two_pos(*from + vec2(0.0, top), at);
    let picked = touched(drawn).union(kept).cloned().collect();
    selection.set(picked, clips);

    let list = area.with_min_y(area.top() + TOP);
    let p = ui.painter().with_clip_rect(list);
    p.rect_filled(drawn, 0.0, ACCENT_AMBER.gamma_multiply(0.12));
    p.rect_stroke(drawn, 0.0, Stroke::new(1.0_f32, ACCENT_AMBER), StrokeKind::Inside);

    let (above, below) = (list.top() + FILTER_H + 24.0 - at.y, at.y - (list.bottom() - 40.0));
    let speed = above.max(0.0) - below.max(0.0);
    if speed != 0.0 {
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        let by = (speed * 14.0).clamp(-1600.0, 1600.0) * dt;
        ui.scroll_with_delta_animation(vec2(0.0, by), egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }
}

/// Shows the albums while clips are dragged, and notices when they're dropped or taken out of the
/// window.
fn follow_clip_drag(
    ui: &Ui,
    all: &[ClipMetadata],
    selection: &mut Selection,
    area: Rect,
    action: &mut LibraryAction,
) {
    let Some(Drag::Clips { files, from }) = &selection.drag else { return };
    let ctx = ui.ctx();
    let (at, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    let inside = at.filter(|at| !selection.covered && ctx.screen_rect().contains(*at));
    let Some(at) = inside else {
        if down {
            *action = LibraryAction::DragOut(files.clone());
            selection.drag = Some(Drag::Over);
        }
        return;
    };
    ctx.set_cursor_icon(CursorIcon::Grabbing);
    // Away from where the drag began, or letting go at once could already be a drop.
    let at_top = from.y > area.center().y;
    let list = area.with_min_y(area.top() + TOP);
    let album = show_album_strip(ctx, list, &albums(all), files.len(), at, at_top);
    if !down {
        if let Some(album) = album {
            *action = LibraryAction::Dropped(files.clone(), album);
        }
        selection.drag = Some(Drag::Over);
    }
}

/// The whole library: the newest clip as a big picture, the filters, and all other clips. It runs
/// under the title bar.
pub fn show_library(
    ui: &mut Ui,
    clips: &[&ClipMetadata],
    totals: &LibraryTotals<'_>,
    filter: &mut LibraryFilterState,
    mut pictures: Pictures<'_>,
    drive: Option<&DriveLink>,
) -> LibraryAction {
    if drive.is_none() {
        filter.drive = DriveFilter::All;
    }
    let menu_was_open = std::mem::take(&mut filter.menu_open);
    let (pressed, held) = ui.input(|i| {
        let p = &i.pointer;
        (p.primary_pressed(), p.primary_down() || p.primary_released())
    });
    filter.closing_menu = if pressed { menu_was_open } else { filter.closing_menu && held };
    filter.selection.follow(clips);
    if !held {
        filter.selection.drag = None;
    }
    let from_keys = if menu_was_open { LibraryAction::None } else { use_keys(ui, clips, &mut filter.selection) };

    let area = ui.max_rect();
    let margin = if area.width() < 1000.0 { 20.0 } else { 32.0 };
    // Someone who searches or reads a list wants to see all of it at once.
    let hero = clips.first().copied().filter(|_| {
        filter.sort == SortBy::Newest && filter.grid_mode && filter.search_query.trim().is_empty()
    });
    let rest = if hero.is_some() { &clips[1..] } else { clips };
    let hero_h = match hero {
        None => TOP,
        Some(_) if rest.is_empty() => area.height() - FILTER_H - BOTTOM,
        Some(_) => (area.height() * 0.58).round(),
    };
    let width = area.width() - 2.0 * margin;
    let (cols, card_w) = if filter.grid_mode { grid(width) } else { (1, width) };
    let (row_h, gap) = match filter.grid_mode {
        true => ((card_w * 9.0 / 16.0).round(), CARD_GAP),
        false => (LIST_ROW_H, 4.0),
    };
    let under = headings(rest, filter.sort, &chrono::Local::now());
    let rows = ClipRows::new(under, rest.len(), cols, vec2(card_w, row_h), gap);

    // A box can be drawn in it, so the list ends before the edges where the window is resized.
    // What's in it doesn't.
    let list = area.shrink2(vec2(EDGE_CLEARANCE, 0.0)).with_min_y(area.top() + EDGE_CLEARANCE);
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(list));
    let mut on_screen: HashSet<&PathBuf> = hero.iter().filter_map(|c| c.thumbnail_path.as_ref()).collect();
    let mut action = from_keys;
    // Behind the clips, so it only gets what misses them.
    let empty = list.with_min_y(area.top() + TOP).with_max_y(area.bottom() - EDGE_CLEARANCE);
    let empty = ui.interact(empty, Id::new("library_empty"), Sense::click_and_drag());
    if empty.clicked() && !filter.closing_menu {
        filter.selection.clear();
    }
    let mut take = |picked: LibraryAction| {
        if !matches!(picked, LibraryAction::None) {
            action = picked;
        }
    };
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .drag_to_scroll(false)
        .scroll_bar_rect(list.with_min_y(area.top() + TOP))
        .show_viewport(ui, |ui, view| {
            ui.set_clip_rect(area);
            let top = ui.max_rect().top() - EDGE_CLEARANCE;
            ui.set_height(hero_h + FILTER_H + rows.height + BOTTOM - EDGE_CLEARANCE);
            // The filters stay below the title bar while the clips scroll by.
            let line_y = hero_h.max(view.top() + TOP);
            // Dark before the title gets there, which would run into the words in the bar.
            filter.bar_shade = if hero.is_some() { (view.top() / 70.0).clamp(0.0, 1.0) } else { 1.0 };
            let line = Rect::from_min_size(Pos2::new(area.left(), top + line_y), vec2(area.width(), FILTER_H));

            if let Some(clip) = hero.filter(|_| view.top() < hero_h) {
                let rect = Rect::from_min_size(Pos2::new(area.left(), top), vec2(area.width(), hero_h));
                take(show_hero(ui, clip, rect, margin, filter, &mut pictures, drive));
            }
            let mut cards = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()));
            cards.set_clip_rect(ui.clip_rect().with_min_y(line.bottom()));
            let first = vec2(area.left() + margin, top + hero_h + FILTER_H);
            for (heading, y) in rows.headings() {
                let text = fit_poster(&cards, heading, &[21.0], TEXT_PRIMARY, width, 1);
                let bottom = Pos2::new(first.x, first.y + y + HEADING_H - 12.0);
                let high = text.height();
                text.paint(cards.painter(), bottom - vec2(0.0, high));
            }
            // Only clips on screen are laid out, so their pictures load as they scroll into view.
            let from = view.top() - hero_h - FILTER_H;
            for (i, place) in rows.between(from, from + area.height()) {
                let clip = rest[i];
                on_screen.extend(&clip.thumbnail_path);
                let show = if filter.grid_mode { clip_card } else { clip_row };
                take(show(&mut cards, clip, place.translate(first), filter, &mut pictures, drive));
            }
            let mut touched = |drawn: Rect| {
                let in_hero = hero.filter(|_| drawn.top() < top + hero_h);
                let in_rows = rows.touched(drawn.translate(-first)).map(|i| rest[i]);
                in_hero.into_iter().chain(in_rows).map(|c| c.file_path.clone()).collect()
            };
            follow_box(ui, &empty, &mut filter.selection, clips, top, area, &mut touched);
            if clips.is_empty() {
                let below = Rect::from_min_max(line.left_bottom(), area.max);
                show_no_matches(&mut ui.new_child(egui::UiBuilder::new().max_rect(below)), filter);
            }

            if line_y > hero_h || hero.is_none() {
                ui.painter().rect_filled(line, 0.0, BG_CANVAS);
            }
            // The text of the first filter lines up with the pictures.
            let inner = line.shrink2(vec2(margin - 8.0, 0.0));
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            let mut line = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(layout));
            take(match filter.selection.is_empty() {
                true => show_filter_line(&mut line, totals, clips.len(), filter, drive.is_some()),
                false => show_selection_line(&mut line, &mut filter.selection),
            });
        });
    follow_clip_drag(ui, totals.clips, &mut filter.selection, area, &mut action);

    if pictures.thumbs.len() > on_screen.len() + KEPT_PICTURES {
        pictures.thumbs.retain(|path, _| on_screen.contains(path));
    }
    if let LibraryAction::Pick(clip) = &action {
        filter.selection.pick(clips, clip, ui.input(|i| i.modifiers));
        ui.ctx().request_repaint();
        return LibraryAction::None;
    }
    if let LibraryAction::OpenClip(id) | LibraryAction::Trim(id) | LibraryAction::Share(id) = &action {
        filter.selected_clip_id = Some(id.clone());
    }
    action
}
