use crate::drive::{DriveBadge, DriveLink};
use crate::icons::{icon_button, paint_icon, VectorIcon};
use crate::theme::{
    format_bytes, format_duration, format_when, mono, semibold, ACCENT_AMBER, BG_CANVAS, BG_CONTROL,
    BG_HOVER, BG_SURFACE, BORDER_ACTIVE, BORDER_SUBTLE, STATUS_DANGER, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::views::details::{collections, favorite_look, same_tag};
use crate::widgets::{
    combo, fit_text, hint, paint_image_cover, paint_text_left, secondary_button, segmented, CONTROL_H,
};
use egui::{
    popup_below_widget, vec2, Color32, CornerRadius, FontId, Margin, PopupCloseBehavior, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureHandle, Ui, WidgetInfo, WidgetType,
};
use metal_cloud::state::CloudState;
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipKind, ClipMetadata};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipTypeFilter {
    All,
    Clips,
    Sessions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveFilter {
    All,
    There,
    NotThere,
}

#[derive(Debug, Clone)]
pub struct LibraryFilterState {
    pub search_query: String,
    pub clip_type: ClipTypeFilter,
    pub selected_game: Option<String>,
    pub selected_collection: Option<String>,
    pub favorites_only: bool,
    /// Back to `All` when Google Drive is disconnected.
    pub drive: DriveFilter,
    pub grid_mode: bool,
    pub selected_clip_id: Option<String>,
    /// A card's right-click menu was open in the last frame.
    pub menu_open: bool,
    /// The mouse press under way closed that menu, so it must not also open a clip.
    pub closing_menu: bool,
}

impl Default for LibraryFilterState {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            clip_type: ClipTypeFilter::All,
            selected_game: None,
            selected_collection: None,
            favorites_only: false,
            drive: DriveFilter::All,
            grid_mode: true,
            selected_clip_id: None,
            menu_open: false,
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
    AddToCollection(String),
    UploadToDrive(String),
    Delete(String),
    OpenStorageModal,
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
    clips
        .iter()
        .filter(|c| match filter.clip_type {
            ClipTypeFilter::All => true,
            ClipTypeFilter::Clips => !c.is_full_recording,
            ClipTypeFilter::Sessions => c.is_full_recording,
        })
        .filter(|c| {
            filter
                .selected_game
                .as_deref()
                .is_none_or(|g| c.game.eq_ignore_ascii_case(g))
        })
        .filter(|c| {
            let picked = filter.selected_collection.as_deref();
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
        .collect()
}

fn search_box(ui: &mut Ui, query: &mut String, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, CONTROL_H), Sense::hover());
    let id = ui.make_persistent_id("library_search");
    let focused = ui.memory(|m| m.has_focus(id));
    ui.painter().rect(
        rect,
        6.0,
        BG_CONTROL,
        Stroke::new(1.0_f32, if focused { ACCENT_AMBER } else { BORDER_SUBTLE }),
        StrokeKind::Inside,
    );
    let icon = Rect::from_center_size(rect.left_center() + vec2(17.0, 0.0), vec2(15.0, 15.0));
    paint_icon(ui.painter(), icon, VectorIcon::Search, TEXT_MUTED);

    let clear_w = if query.is_empty() { 8.0 } else { 28.0 };
    let field = Rect::from_min_max(
        rect.min + vec2(32.0, 0.0),
        rect.max - vec2(clear_w, 0.0),
    );
    // A child ui, so the field's own width never shifts the rest of the toolbar.
    ui.new_child(egui::UiBuilder::new().max_rect(field)).add_sized(
        field.size(),
        egui::TextEdit::singleline(query)
            .id(id)
            .frame(false)
            .margin(Margin::ZERO)
            .vertical_align(egui::Align::Center)
            .hint_text(RichText::new("Search clips, tags or notes").color(TEXT_MUTED)),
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
}

/// Folder, space used and (when a cap is set) how full it is. Opens storage management.
fn storage_meter(
    ui: &mut Ui,
    folder: &str,
    used_bytes: u64,
    capped_bytes: u64,
    protected_bytes: u64,
    cap_gb: Option<u32>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(196.0, 34.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Manage storage"));
    let lit = resp.hovered() || resp.has_focus();
    ui.painter().rect(
        rect,
        6.0,
        if lit { BG_HOVER } else { BG_CONTROL },
        Stroke::new(1.0_f32, if resp.has_focus() { ACCENT_AMBER } else { BORDER_SUBTLE }),
        StrokeKind::Inside,
    );
    let inner = rect.shrink2(vec2(10.0, 0.0));
    let text_y = if cap_gb.is_some() { rect.top() + 13.0 } else { rect.center().y };

    let icon = Rect::from_center_size(egui::pos2(inner.left() + 7.0, text_y), vec2(14.0, 14.0));
    paint_icon(ui.painter(), icon, VectorIcon::Folder, TEXT_SECONDARY);
    let used = fit_text(ui, &format_bytes(used_bytes), mono(11.0), TEXT_PRIMARY, 80.0);
    let used_x = inner.right() - used.size().x;
    let label = fit_text(ui, folder, mono(11.0), TEXT_SECONDARY, used_x - inner.left() - 28.0);
    paint_text_left(ui, label, inner.left() + 20.0, text_y);
    paint_text_left(ui, used, used_x, text_y);

    let mut stuck = false;
    if let Some(cap) = cap_gb {
        let cap_bytes = u64::from(cap.max(1)) * 1024 * 1024 * 1024;
        stuck = protected_bytes > cap_bytes;
        let frac = (capped_bytes as f64 / cap_bytes as f64).clamp(0.0, 1.0) as f32;
        let track = Rect::from_min_size(
            egui::pos2(inner.left(), rect.bottom() - 9.0),
            vec2(inner.width(), 3.0),
        );
        ui.painter().rect_filled(track, 1.5, BG_CANVAS);
        if capped_bytes > 0 {
            let fill = Rect::from_min_size(track.min, vec2((track.width() * frac).max(3.0), 3.0));
            let color = if stuck { STATUS_DANGER } else { ACCENT_AMBER };
            ui.painter().rect_filled(fill, 1.5, color);
        }
    }
    let tip = match cap_gb {
        Some(_) if stuck => "Favorites are over the storage limit. Manage storage".to_owned(),
        Some(cap) => format!("{} of {cap} GB used. Manage storage", format_bytes(capped_bytes)),
        None => "Manage storage".to_owned(),
    };
    resp.on_hover_text(tip)
}

/// Everything in the toolbar but the search box.
const TOOLBAR_REST_W: f32 = 840.0;

pub const DRIVE_FILTER_MENU: &str = "drive_filter_menu";

/// Only an icon, because a small window has no room for a third wide drop-down.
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
    let on = *picked != DriveFilter::All;
    let button = icon_button(ui, VectorIcon::HardDrive, CONTROL_H, on, tip);
    let menu = egui::Id::new(DRIVE_FILTER_MENU);
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(menu));
    }
    popup_below_widget(ui, menu, &button, PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_width(160.0);
        for (option, text) in options {
            if ui.selectable_label(*picked == option, text).clicked() {
                *picked = option;
            }
        }
    });
}

fn show_filter_controls(
    ui: &mut Ui,
    clips: &[ClipMetadata],
    filter: &mut LibraryFilterState,
    combo_w: f32,
    drive_connected: bool,
) {
    let kinds = [
        (ClipTypeFilter::All, "All"),
        (ClipTypeFilter::Clips, "Clips"),
        (ClipTypeFilter::Sessions, "Sessions"),
    ];
    if let Some(kind) = segmented(ui, &kinds, Some(filter.clip_type)) {
        filter.clip_type = kind;
    }
    ui.add_space(4.0);

    let games: BTreeSet<&str> = clips.iter().map(|c| c.game.as_str()).collect();
    let current = filter.selected_game.as_deref().unwrap_or("All Games").to_owned();
    combo("game_filter_combo", combo_w, &current).show_ui(ui, |ui| {
        if ui
            .selectable_label(filter.selected_game.is_none(), "All Games")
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
        .selected_collection
        .as_deref()
        .unwrap_or("All Collections")
        .to_owned();
    combo("collection_filter_combo", combo_w, &current).show_ui(ui, |ui| {
        let picked = &mut filter.selected_collection;
        if ui.selectable_label(picked.is_none(), "All Collections").clicked() {
            *picked = None;
        }
        let names = collections(clips);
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

    let (icon, tip) = if filter.favorites_only {
        (VectorIcon::StarFilled, "Show all clips")
    } else {
        (VectorIcon::Star, "Show only favorites")
    };
    if icon_button(ui, icon, CONTROL_H, filter.favorites_only, tip).clicked() {
        filter.favorites_only = !filter.favorites_only;
    }
    if drive_connected {
        drive_filter(ui, &mut filter.drive);
    }
}

#[allow(clippy::too_many_arguments)]
fn show_view_and_storage(
    ui: &mut Ui,
    filter: &mut LibraryFilterState,
    clips_dir_label: &str,
    used_bytes: u64,
    capped_bytes: u64,
    protected_bytes: u64,
    cap_gb: Option<u32>,
) -> LibraryAction {
    let mut action = LibraryAction::None;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let meter = storage_meter(
            ui,
            clips_dir_label,
            used_bytes,
            capped_bytes,
            protected_bytes,
            cap_gb,
        );
        if meter.clicked() {
            action = LibraryAction::OpenStorageModal;
        }
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        if icon_button(ui, VectorIcon::List, CONTROL_H, !filter.grid_mode, "List view").clicked() {
            filter.grid_mode = false;
        }
        if icon_button(ui, VectorIcon::Grid, CONTROL_H, filter.grid_mode, "Grid view").clicked() {
            filter.grid_mode = true;
        }
    });
    action
}

#[allow(clippy::too_many_arguments)]
pub fn show_library_toolbar(
    ui: &mut Ui,
    clips: &[ClipMetadata],
    filter: &mut LibraryFilterState,
    clips_dir_label: &str,
    used_bytes: u64,
    capped_bytes: u64,
    protected_bytes: u64,
    cap_gb: Option<u32>,
    drive_connected: bool,
) -> LibraryAction {
    let mut action = LibraryAction::None;
    if !drive_connected {
        filter.drive = DriveFilter::All;
    }
    // The Google Drive filter takes 38 points, most of them from the two drop-downs.
    let (rest_w, combo_w) =
        if drive_connected { (TOOLBAR_REST_W + 10.0, 136.0) } else { (TOOLBAR_REST_W, 150.0) };

    let avail_w = ui.available_width();
    if avail_w >= rest_w + 140.0 {
        ui.horizontal(|ui| {
            ui.set_height(34.0);
            // The rest of the toolbar has a fixed width, so a small window takes it from the search.
            let search_w = (avail_w - rest_w).clamp(140.0, 240.0);
            search_box(ui, &mut filter.search_query, search_w);
            ui.add_space(4.0);
            show_filter_controls(ui, clips, filter, combo_w, drive_connected);
            action = show_view_and_storage(
                ui,
                filter,
                clips_dir_label,
                used_bytes,
                capped_bytes,
                protected_bytes,
                cap_gb,
            );
        });
    } else {
        // Split into two clean rows on narrow windows so no controls clip off-screen.
        ui.horizontal(|ui| {
            ui.set_height(34.0);
            let search_w = (avail_w - 284.0).clamp(140.0, 360.0);
            search_box(ui, &mut filter.search_query, search_w);
            action = show_view_and_storage(
                ui,
                filter,
                clips_dir_label,
                used_bytes,
                capped_bytes,
                protected_bytes,
                cap_gb,
            );
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            let reserved = if drive_connected { 316.0 } else { 278.0 };
            let narrow_combo_w = ((avail_w - reserved) * 0.5).clamp(110.0, combo_w);
            show_filter_controls(ui, clips, filter, narrow_combo_w, drive_connected);
        });
    }

    action
}

const CARD_GAP: f32 = 16.0;
const CARD_MIN_W: f32 = 340.0;
const CARD_FOOTER_H: f32 = 56.0;
const LIST_ROW_H: f32 = 60.0;
const MENU_W: f32 = 190.0;

/// Text on a dark plate over a thumbnail, anchored by its left or right edge.
fn thumb_badge(ui: &Ui, text: &str, font: FontId, color: Color32, border: Color32, anchor: Pos2, right: bool) {
    let g = fit_text(ui, text, font, color, 120.0);
    let size = vec2(g.size().x + 14.0, 20.0);
    let min = if right { anchor - vec2(size.x, size.y) } else { anchor };
    let rect = Rect::from_min_size(min, size);
    ui.painter().rect(
        rect,
        4.0,
        Color32::from_rgba_unmultiplied(0x0E, 0x0F, 0x12, 225),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    paint_text_left(ui, g, rect.left() + 7.0, rect.center().y);
}

const DRIVE_BADGE_H: f32 = 20.0;

/// How a clip stands with Google Drive, with its middle left (or right) at `anchor`. On a
/// thumbnail it needs a `plate`.
fn drive_badge(ui: &Ui, badge: DriveBadge, card: &egui::Response, anchor: Pos2, right: bool, plate: bool) {
    let (icon, color, tip) = match badge {
        DriveBadge::Waiting => (VectorIcon::Clock, TEXT_SECONDARY, "Waiting to upload to Google Drive"),
        DriveBadge::Uploading { .. } => (VectorIcon::Upload, ACCENT_AMBER, "Uploading to Google Drive"),
        DriveBadge::Done => (VectorIcon::HardDrive, TEXT_SECONDARY, "On Google Drive"),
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
        let fill = Color32::from_rgba_unmultiplied(0x0E, 0x0F, 0x12, 225);
        let border = Stroke::new(1.0_f32, BORDER_ACTIVE);
        ui.painter().rect(rect, 4.0, fill, border, StrokeKind::Inside);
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

fn card_border(resp: &egui::Response, selected: bool) -> Stroke {
    if selected || resp.has_focus() {
        Stroke::new(1.5_f32, ACCENT_AMBER)
    } else if resp.hovered() {
        Stroke::new(1.0_f32, TEXT_MUTED)
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    }
}

fn paint_thumbnail(
    ui: &Ui,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
    clip: &ClipMetadata,
    rect: Rect,
    radius: CornerRadius,
) {
    let tex = clip
        .thumbnail_path
        .as_ref()
        .and_then(|p| get_or_load_thumbnail(ui.ctx(), thumbs, p));
    if let Some(tex) = tex {
        paint_image_cover(ui, tex, rect, radius);
    } else {
        ui.painter().rect_filled(rect, radius, BG_CONTROL);
        let side = (rect.height() * 0.35).min(32.0);
        let icon = Rect::from_center_size(rect.center(), vec2(side, side));
        paint_icon(ui.painter(), icon, VectorIcon::Filmstrip, TEXT_MUTED);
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
            let fill = Color32::from_rgba_unmultiplied(0x0E, 0x0F, 0x12, 225);
            ui.painter().circle_filled(center, 13.0, fill);
        }
        let color = match (clip.favorite, lit) {
            (true, _) => ACCENT_AMBER,
            (false, true) => TEXT_PRIMARY,
            (false, false) => TEXT_SECONDARY,
        };
        paint_icon(ui.painter(), rect.shrink(6.0), icon, color);
        if resp.has_focus() {
            ui.painter().circle_stroke(center, 13.0, Stroke::new(1.0_f32, ACCENT_AMBER));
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
        ui.painter().rect_filled(rect, 6.0, BG_HOVER);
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
            (VectorIcon::Plus, "Add to collection", LibraryAction::AddToCollection),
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

/// The whole card as a button. Known by its clip rather than its place, so an open menu stays with
/// the clip it was opened on when a new one arrives.
fn card_response(ui: &mut Ui, clip: &ClipMetadata, size: egui::Vec2) -> (Rect, egui::Response) {
    let (_, rect) = ui.allocate_space(size);
    let resp = ui.interact(rect, egui::Id::new(("clip_card", &clip.file_path)), Sense::click());
    resp.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, true, format!("Open {} clip", clip.game))
    });
    (rect, resp)
}

fn clicked_action(
    clip: &ClipMetadata,
    card: &egui::Response,
    star: bool,
    filter: &mut LibraryFilterState,
    drive: Option<&DriveLink>,
) -> LibraryAction {
    let mut picked = LibraryAction::None;
    card.context_menu(|ui| picked = clip_menu(ui, clip, drive.map(|d| &d.cloud)));
    filter.menu_open |= card.context_menu_opened();
    if !matches!(picked, LibraryAction::None) || filter.closing_menu {
        picked
    } else if star {
        LibraryAction::ToggleFavorite(clip.id.clone())
    } else if card.clicked() {
        LibraryAction::OpenClip(clip.id.clone())
    } else {
        LibraryAction::None
    }
}

/// ` • #tag • #tag`, to go after other details. Empty without tags.
fn tags_text(clip: &ClipMetadata) -> String {
    clip.tags.iter().map(|t| format!(" • #{t}")).collect()
}

fn clip_card(
    ui: &mut Ui,
    clip: &ClipMetadata,
    width: f32,
    filter: &mut LibraryFilterState,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
    drive: Option<&DriveLink>,
) -> LibraryAction {
    let thumb_h = (width * 9.0 / 16.0).round();
    let (rect, resp) = card_response(ui, clip, vec2(width, thumb_h + CARD_FOOTER_H));
    let selected = filter.selected_clip_id.as_ref() == Some(&clip.id);
    let fill = if resp.hovered() { BG_CONTROL } else { BG_SURFACE };
    ui.painter().rect_filled(rect, 8.0, fill);

    let thumb = Rect::from_min_size(rect.min, vec2(width, thumb_h));
    let top = CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
    paint_thumbnail(ui, thumbs, clip, thumb, top);

    let (label, color, border) = match FsLibraryStore::kind_of(clip) {
        ClipKind::Export => ("EXPORT", TEXT_SECONDARY, BORDER_ACTIVE),
        ClipKind::Session => ("SESSION", ACCENT_AMBER, ACCENT_AMBER),
        ClipKind::Clip => ("CLIP", TEXT_PRIMARY, BORDER_ACTIVE),
    };
    thumb_badge(ui, label, semibold(10.5), color, border, thumb.min + vec2(10.0, 10.0), false);
    let duration = format_duration(clip.duration_secs);
    let corner = thumb.max - vec2(10.0, 10.0);
    thumb_badge(ui, &duration, mono(11.0), TEXT_PRIMARY, BORDER_ACTIVE, corner, true);
    if let Some(badge) = drive.and_then(|d| d.badge(clip)) {
        drive_badge(ui, badge, &resp, thumb.left_bottom() + vec2(10.0, -20.0), false, true);
    }

    let text_w = width - 24.0;
    // The file name says nothing the rest of the card doesn't, so only the user's titles show.
    let (heading, game) = if FsLibraryStore::is_auto_title(&clip.title) {
        (&clip.game, String::new())
    } else {
        (&clip.title, format!("{} • ", clip.game))
    };
    let title = fit_text(ui, heading, semibold(13.5), TEXT_PRIMARY, text_w);
    paint_text_left(ui, title, rect.left() + 12.0, thumb.bottom() + 19.0);
    let meta = format!(
        "{game}{} • {}{}",
        format_bytes(clip.size_bytes),
        format_when(clip.created_at, chrono::Local::now()),
        tags_text(clip)
    );
    let meta = fit_text(ui, &meta, mono(11.0), TEXT_SECONDARY, text_w);
    paint_text_left(ui, meta, rect.left() + 12.0, thumb.bottom() + 39.0);

    ui.painter()
        .rect_stroke(rect, 8.0, card_border(&resp, selected), StrokeKind::Inside);
    let star = thumb.right_top() + vec2(-22.0, 22.0);
    let star = favorite_star(ui, clip, &resp, star, true);
    clicked_action(clip, &resp, star, filter, drive)
}

fn clip_row(
    ui: &mut Ui,
    clip: &ClipMetadata,
    filter: &mut LibraryFilterState,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
    drive: Option<&DriveLink>,
) -> LibraryAction {
    let (rect, resp) = card_response(ui, clip, vec2(ui.available_width(), LIST_ROW_H));
    let selected = filter.selected_clip_id.as_ref() == Some(&clip.id);
    let fill = if resp.hovered() { BG_CONTROL } else { BG_SURFACE };
    ui.painter().rect_filled(rect, 6.0, fill);

    let thumb = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(78.0, 44.0));
    paint_thumbnail(ui, thumbs, clip, thumb, CornerRadius::same(4));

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
    let when_w = if rect.width() < 720.0 { 116.0 } else { 150.0 };
    for (text, col_w, color) in [
        (format_duration(clip.duration_secs), 64.0, TEXT_PRIMARY),
        (format_bytes(clip.size_bytes), 90.0, TEXT_SECONDARY),
        (format_when(clip.created_at, chrono::Local::now()), when_w, TEXT_SECONDARY),
    ] {
        let g = fit_text(ui, &text, mono(11.5), color, col_w);
        let left = x - g.size().x;
        paint_text_left(ui, g, left, y);
        x -= col_w;
    }

    let left = thumb.right() + 14.0;
    let text_w = (x - left - 12.0).max(40.0);
    let game = fit_text(ui, &clip.game, semibold(13.5), TEXT_PRIMARY, text_w);
    paint_text_left(ui, game, left, y - 9.0);
    let kind = match FsLibraryStore::kind_of(clip) {
        ClipKind::Export => "Export",
        ClipKind::Session => "Session",
        ClipKind::Clip => "Clip",
    };
    let title = fit_text(
        ui,
        &format!("{kind} • {}{}", clip.title, tags_text(clip)),
        FontId::proportional(12.0),
        TEXT_SECONDARY,
        text_w,
    );
    paint_text_left(ui, title, left, y + 10.0);

    ui.painter()
        .rect_stroke(rect, 6.0, card_border(&resp, selected), StrokeKind::Inside);
    clicked_action(clip, &resp, star, filter, drive)
}

fn show_no_matches(ui: &mut Ui, filter: &mut LibraryFilterState) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).max(24.0));
        ui.label(RichText::new("No clips match").font(semibold(18.0)).color(TEXT_PRIMARY));
        ui.label(
            RichText::new("Try a different search or filter.").color(TEXT_SECONDARY),
        );
        ui.add_space(8.0);
        if secondary_button(ui, "Clear Filters").clicked() {
            filter.search_query.clear();
            filter.clip_type = ClipTypeFilter::All;
            filter.selected_game = None;
            filter.selected_collection = None;
            filter.favorites_only = false;
            filter.drive = DriveFilter::All;
        }
    });
}

pub fn show_library_grid(
    ui: &mut Ui,
    clips: &[&ClipMetadata],
    filter: &mut LibraryFilterState,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
    drive: Option<&DriveLink>,
) -> LibraryAction {
    if clips.is_empty() {
        show_no_matches(ui, filter);
        return LibraryAction::None;
    }

    let avail_w = ui.available_width();
    let (cols, row_h, gap) = if filter.grid_mode {
        let cols = (((avail_w + CARD_GAP) / (CARD_MIN_W + CARD_GAP)).floor() as usize).max(1);
        let card_w = grid_card_width(avail_w, cols);
        (cols, (card_w * 9.0 / 16.0).round() + CARD_FOOTER_H, CARD_GAP)
    } else {
        (1, LIST_ROW_H, 6.0)
    };

    let menu_was_open = std::mem::take(&mut filter.menu_open);
    let (pressed, held) = ui.input(|i| {
        let p = &i.pointer;
        (p.primary_pressed(), p.primary_down() || p.primary_released())
    });
    filter.closing_menu = if pressed { menu_was_open } else { filter.closing_menu && held };

    let mut action = LibraryAction::None;
    ui.spacing_mut().item_spacing.y = gap;
    // Only rows on screen are laid out, so thumbnails load as they scroll into view.
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, row_h, clips.len().div_ceil(cols), |ui, rows| {
            ui.spacing_mut().item_spacing = vec2(CARD_GAP, gap);
            for row in rows {
                let start = row * cols;
                let end = (start + cols).min(clips.len());
                ui.horizontal(|ui| {
                    for clip in &clips[start..end] {
                        let picked = if filter.grid_mode {
                            clip_card(ui, clip, grid_card_width(avail_w, cols), filter, thumbs, drive)
                        } else {
                            clip_row(ui, clip, filter, thumbs, drive)
                        };
                        if !matches!(picked, LibraryAction::None) {
                            action = picked;
                        }
                    }
                });
            }
        });

    if let LibraryAction::OpenClip(id) | LibraryAction::Trim(id) | LibraryAction::Share(id) = &action {
        filter.selected_clip_id = Some(id.clone());
    }
    action
}

fn grid_card_width(avail_w: f32, cols: usize) -> f32 {
    ((avail_w - (cols as f32 - 1.0) * CARD_GAP) / cols as f32)
        .floor()
        .max(120.0)
}
