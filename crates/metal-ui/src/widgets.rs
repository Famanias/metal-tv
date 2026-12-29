//! Shared controls, so every screen uses the same shapes, sizes and states.

use crate::icons::{paint_icon, VectorIcon};
use crate::theme::{
    poster, semibold, ACCENT_AMBER, ACCENT_AMBER_HOVER, BG_CANVAS, BG_CONTROL, BG_HOVER, BG_SURFACE,
    BORDER_ACTIVE, BORDER_SUBTLE, STATUS_DANGER, TEXT_MUTED, TEXT_ON_PICTURE, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, FontId, Frame, Galley, Id, Layout, Margin, Mesh, Pos2, Rect,
    Response, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, WidgetInfo,
    WidgetType,
};
use std::ops::RangeInclusive;
use std::sync::Arc;

pub const CONTROL_H: f32 = 30.0;

/// Lays out one line of text, ending in `…` if it would be wider than `max_width`.
pub fn fit_text(ui: &Ui, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(max_width.max(0.0));
    ui.painter().layout_job(job)
}

/// Paints `galley` with its left edge at `x`, vertically centred on `y`.
pub fn paint_text_left(ui: &Ui, galley: Arc<Galley>, x: f32, y: f32) {
    let pos = Pos2::new(x, (y - galley.size().y * 0.5).round());
    ui.painter().galley(pos, galley, TEXT_PRIMARY);
}

/// Shortens a path from the middle, keeping the drive and the file name readable.
pub fn elide_middle(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars || max_chars < 5 {
        return text.to_owned();
    }
    let head = (max_chars - 1) / 3;
    let tail = max_chars - 1 - head;
    let start: String = chars[..head].iter().collect();
    let end: String = chars[chars.len() - tail..].iter().collect();
    format!("{start}…{end}")
}

/// A title in heavy capitals. Its lines are closer together than the font asks for, so it knows
/// where its letters really begin and end.
pub struct Poster {
    pub galley: Arc<Galley>,
    /// How far the first line's baseline is from the galley's top, and the last one's.
    first: f32,
    last: f32,
    capitals: f32,
}

impl Poster {
    /// From the top of the first line's capitals to the last baseline.
    pub fn height(&self) -> f32 {
        self.last - self.first + self.capitals
    }

    pub fn width(&self) -> f32 {
        self.galley.size().x
    }

    /// Paints it with the top left of its first capital at `at`.
    pub fn paint(self, painter: &egui::Painter, at: Pos2) {
        let y = (at.y + self.capitals - self.first).round();
        painter.galley(pos2(at.x, y), self.galley, TEXT_PRIMARY);
    }
}

pub const POSTER_LINE: f32 = 1.06;

/// How a title in capitals is laid out. Every letter keeps its place, which a field that's being
/// edited depends on: `ß` stays, because its capital is two letters.
pub fn poster_job(text: &str, size: f32, color: Color32, max_width: f32, max_rows: usize) -> LayoutJob {
    let capital = |c: char| {
        let mut upper = c.to_uppercase();
        if upper.len() == 1 { upper.next().unwrap_or(c) } else { c }
    };
    let format = TextFormat {
        line_height: Some((size * POSTER_LINE).round()),
        ..TextFormat::simple(poster(text, size), color)
    };
    let mut job = LayoutJob::single_section(text.chars().map(capital).collect(), format);
    job.wrap = TextWrapping { max_width, max_rows, ..Default::default() };
    job
}

/// The largest of `sizes` at which the title fits without breaking a word. At the last one it's
/// shortened instead.
pub fn poster_size(ui: &Ui, text: &str, sizes: &[f32], max_width: f32, max_rows: usize) -> f32 {
    let fits = |size: f32| {
        let lay = |text: &str, width| {
            ui.fonts(|f| f.layout_job(poster_job(text, size, TEXT_PRIMARY, width, max_rows)))
        };
        text.split_whitespace().all(|word| lay(word, f32::INFINITY).size().x <= max_width)
            && !lay(text, max_width).elided
    };
    let last = sizes.last().copied().unwrap_or(20.0);
    sizes.iter().copied().find(|size| fits(*size)).unwrap_or(last)
}

pub fn fit_poster(ui: &Ui, text: &str, sizes: &[f32], color: Color32, max_width: f32, max_rows: usize) -> Poster {
    let size = poster_size(ui, text, sizes, max_width, max_rows);
    let galley = ui.painter().layout_job(poster_job(text, size, color, max_width, max_rows));
    let baseline = |row: Option<&egui::epaint::text::Row>| {
        row.and_then(|r| r.glyphs.first()).map_or(size, |g| g.pos.y)
    };
    let (first, last) = (baseline(galley.rows.first()), baseline(galley.rows.last()));
    // Anton's capitals are 0.86 of its size. Inter's are lower, and its size is reduced as well.
    let anton = poster(text, size).size == size;
    Poster { first, last, capitals: size * if anton { 0.86 } else { 0.61 }, galley }
}

/// The title of a dialog, or of a group of settings.
pub fn poster_label(ui: &mut Ui, text: &str, size: f32) {
    let title = fit_poster(ui, text, &[size, size * 0.8], TEXT_PRIMARY, ui.available_width(), 2);
    let (rect, resp) = ui.allocate_exact_size(vec2(title.width(), title.height()), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
    title.paint(ui.painter(), rect.min);
}

pub fn dialog_title(ui: &mut Ui, text: &str) {
    poster_label(ui, text, 28.0);
    ui.add_space(8.0);
}

/// Fades from one colour to another, downwards or to the right.
pub fn paint_fade(painter: &egui::Painter, rect: Rect, from: Color32, to: Color32, sideways: bool) {
    let mut mesh = Mesh::default();
    let (right_top, left_bottom) = if sideways { (to, from) } else { (from, to) };
    mesh.colored_vertex(rect.left_top(), from);
    mesh.colored_vertex(rect.right_top(), right_top);
    mesh.colored_vertex(rect.right_bottom(), to);
    mesh.colored_vertex(rect.left_bottom(), left_bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// White around whatever has the keyboard.
pub fn paint_focus(ui: &Ui, resp: &Response, rect: Rect) {
    if resp.has_focus() {
        let stroke = Stroke::new(1.5_f32, TEXT_PRIMARY);
        ui.painter().rect_stroke(rect, 4.0, stroke, StrokeKind::Inside);
    }
}

/// Whether a key pressed now is a shortcut, and not meant for a text field, a button that has the
/// keyboard, a menu or a dialog.
pub fn keys_are_free(ctx: &egui::Context) -> bool {
    !ctx.is_context_menu_open()
        && ctx.memory(|m| m.focused().is_none() && !m.any_popup_open() && m.top_modal_layer().is_none())
}

pub fn modal_frame() -> Frame {
    Frame::new()
        .fill(BG_SURFACE)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(28))
}

/// Centred dialog over a dimmed window. Escape or a click outside asks to close it.
pub fn modal<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    // Modal frame adds 28px inner margin per side plus outer viewport breathing room.
    let max_w = (ctx.screen_rect().width() - 88.0).max(240.0);
    let width = width.min(max_w);
    let resp = egui::Modal::new(egui::Id::new(id))
        .backdrop_color(Color32::from_black_alpha(180))
        .frame(modal_frame())
        .show(ctx, |ui| {
            ui.set_width(width);
            add(ui)
        });
    let close = resp.should_close();
    (resp.inner, close)
}

pub fn section_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(semibold(11.0)).color(TEXT_MUTED));
}

const HINT_MAX_W: f32 = 520.0;

pub fn hint(ui: &mut Ui, text: &str) {
    // Longer lines are hard to read, and the space under a control stays empty.
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(HINT_MAX_W));
        ui.label(RichText::new(text).size(12.5).color(TEXT_MUTED));
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Danger,
}

pub struct Button<'a> {
    text: &'a str,
    kind: ButtonKind,
    icon: Option<VectorIcon>,
    width: Option<f32>,
    height: f32,
}

impl<'a> Button<'a> {
    pub fn new(kind: ButtonKind, text: &'a str) -> Self {
        Self {
            text,
            kind,
            icon: None,
            width: None,
            height: CONTROL_H,
        }
    }

    pub fn icon(mut self, icon: VectorIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    fn content_width(&self, ui: &Ui) -> f32 {
        let text = fit_text(ui, self.text, semibold(13.0), TEXT_PRIMARY, f32::INFINITY);
        text.size().x + if self.icon.is_some() { 24.0 } else { 0.0 }
    }

    /// Width the button takes when none is set. Used to centre rows of buttons.
    pub fn natural_width(&self, ui: &Ui) -> f32 {
        self.width.unwrap_or_else(|| (self.content_width(ui) + if self.kind == ButtonKind::Secondary { 24.0 } else { 32.0 }).ceil())
    }
}

impl egui::Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let size = egui::vec2(self.natural_width(ui), self.height);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let enabled = ui.is_enabled();
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, self.text));

        let hot = resp.hovered() && enabled;
        let down = resp.is_pointer_button_down_on() && enabled;
        let (fill, fg) = match self.kind {
            ButtonKind::Primary if hot && !down => (ACCENT_AMBER_HOVER, BG_CANVAS),
            ButtonKind::Primary => (ACCENT_AMBER, BG_CANVAS),
            ButtonKind::Secondary if down => (BORDER_ACTIVE, TEXT_PRIMARY),
            ButtonKind::Secondary if hot => (BG_HOVER, TEXT_PRIMARY),
            ButtonKind::Secondary => (Color32::TRANSPARENT, TEXT_PRIMARY),
            // Dark text on the danger red keeps the label above 4.5:1.
            ButtonKind::Danger if hot && !down => (Color32::from_rgb(0xF8, 0x71, 0x71), BG_CANVAS),
            ButtonKind::Danger => (STATUS_DANGER, BG_CANVAS),
        };
        ui.painter().rect_filled(rect, 4.0, fill);
        // Outside the fill of a coloured button, where white can be seen.
        paint_focus(ui, &resp, if self.kind == ButtonKind::Secondary { rect } else { rect.expand(3.0) });

        let mut x = rect.center().x - self.content_width(ui).min(rect.width() - 16.0) * 0.5;
        if let Some(icon) = self.icon {
            let icon_rect =
                Rect::from_center_size(Pos2::new(x + 8.0, rect.center().y), egui::vec2(16.0, 16.0));
            paint_icon(ui.painter(), icon_rect, icon, fg);
            x += 24.0;
        }
        let galley = fit_text(ui, self.text, semibold(13.0), fg, rect.right() - 8.0 - x);
        paint_text_left(ui, galley, x, rect.center().y);
        resp
    }
}

pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(ButtonKind::Primary, text))
}

pub fn secondary_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(ButtonKind::Secondary, text))
}

/// Row of mutually exclusive options. Returns the option clicked this frame.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    options: &[(T, &str)],
    current: Option<T>,
) -> Option<T> {
    segmented_fit(ui, options, current, ui.available_width())
}

/// Like [`segmented`], with the options closer together if `max_width` asks for it.
pub fn segmented_fit<T: Copy + PartialEq>(
    ui: &mut Ui,
    options: &[(T, &str)],
    current: Option<T>,
    max_width: f32,
) -> Option<T> {
    let font = FontId::proportional(13.0);
    let texts: Vec<f32> = options
        .iter()
        .map(|(_, label)| fit_text(ui, label, font.clone(), TEXT_PRIMARY, f32::INFINITY).size().x)
        .collect();
    let gaps = options.len().max(2) as f32 - 1.0;
    let pad = ((max_width - texts.iter().sum::<f32>()) / gaps).floor().clamp(8.0, 24.0);
    let widths: Vec<f32> = texts.into_iter().map(|w| w.ceil() + pad).collect();
    let size = vec2(widths.iter().sum::<f32>() - pad, CONTROL_H);
    let (rect, outer) = ui.allocate_exact_size(size, Sense::hover());

    let mut clicked = None;
    // The outer words end where the row does. Only what can be clicked is wider.
    let mut x = rect.left() - pad * 0.5;
    for (i, ((value, label), w)) in options.iter().zip(widths).enumerate() {
        let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(w, CONTROL_H));
        x += w;
        let active = current == Some(*value);
        let resp = ui.interact(cell, outer.id.with(i), Sense::click());
        let enabled = ui.is_enabled();
        resp.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, enabled, active, *label));
        if resp.clicked() {
            clicked = Some(*value);
        }
        paint_choice(ui, &resp, cell, label, font.clone(), active);
    }
    clicked
}

/// A word that can be picked, underlined once it is.
pub fn paint_choice(ui: &Ui, resp: &Response, cell: Rect, label: &str, font: FontId, active: bool) {
    let lit = active || resp.hovered() || resp.has_focus();
    let color = if lit { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let g = fit_text(ui, label, font, color, cell.width());
    let text = Rect::from_center_size(cell.center(), g.size());
    paint_text_left(ui, g, text.left(), text.center().y);
    if active {
        let line = Rect::from_x_y_ranges(text.x_range(), text.bottom() + 3.0..=text.bottom() + 5.0);
        ui.painter().rect_filled(line, 0.0, TEXT_PRIMARY);
    }
    paint_focus(ui, resp, cell);
}

/// On/off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(38.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, value, label));
    let t = ui.ctx().animate_bool_responsive(resp.id, value);
    let border = if resp.has_focus() {
        TEXT_PRIMARY
    } else if value {
        ACCENT_AMBER
    } else {
        TEXT_MUTED
    };
    ui.painter().rect(
        rect,
        11.0,
        if value { ACCENT_AMBER } else { BG_CONTROL },
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
    ui.painter().circle_filled(
        Pos2::new(x, rect.center().y),
        7.0,
        if value { BG_CANVAS } else { TEXT_SECONDARY },
    );
    resp
}

/// Capture status: coloured dot plus text, shortened to fit `max_width`. With `opens_menu` it's a
/// button that can lie over a picture, and only its first part is white.
pub fn status_pill(
    ui: &mut Ui,
    color: Color32,
    text: &str,
    max_width: f32,
    opens_menu: bool,
) -> Response {
    let font = FontId::proportional(13.0);
    let (left, right) = if opens_menu { (30.0, 34.0) } else { (18.0, 0.0) };
    let room = (max_width - left - right).max(0.0);
    let parts: Vec<&str> = if opens_menu { text.split(" • ").collect() } else { vec![text] };
    let lay = |parts: &[&str]| {
        let mut job = LayoutJob::default();
        for (i, part) in parts.iter().enumerate() {
            let (space, color) = if i == 0 { (0.0, TEXT_PRIMARY) } else { (14.0, TEXT_ON_PICTURE) };
            job.append(part, space, TextFormat::simple(font.clone(), color));
        }
        job.wrap = TextWrapping::truncate_at_width(room);
        ui.painter().layout_job(job)
    };
    // The last parts matter least, so without room for all of them those go first.
    let shown = (1..=parts.len()).rev().find(|n| !lay(&parts[..*n]).elided).unwrap_or(1);
    let galley = lay(&parts[..shown]);
    let height = if opens_menu { ui.available_height().min(34.0) } else { CONTROL_H };
    let size = vec2(galley.size().x + left + right, height);
    let sense = if opens_menu { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if opens_menu {
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(rect, 8.0, BG_HOVER);
        }
        paint_focus(ui, &resp, rect);
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, text));
        let chevron = Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(14.0, 14.0));
        paint_icon(ui.painter(), chevron, VectorIcon::ChevronDown, TEXT_SECONDARY);
    }
    let dot = pos2(rect.left() + if opens_menu { 16.0 } else { 5.0 }, rect.center().y);
    ui.painter().circle_filled(dot, 4.0, color);
    let elided = galley.elided || shown < parts.len();
    paint_text_left(ui, galley, rect.left() + left, rect.center().y);
    if elided {
        resp.on_hover_text(text)
    } else {
        resp
    }
}

/// How wide a combo box has to be for what's picked in it, up to `max_width`.
pub fn combo_width(ui: &Ui, selected: &str, max_width: f32) -> f32 {
    let text = fit_text(ui, selected, FontId::proportional(13.0), TEXT_PRIMARY, f32::INFINITY);
    (text.size().x + 46.0).ceil().min(max_width)
}

/// Combo box with the app's chevron instead of egui's filled triangle.
pub fn combo(id: &str, width: f32, selected: &str) -> egui::ComboBox {
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .truncate()
        .selected_text(selected)
        .icon(|ui, rect, _visuals, _open, _dir| {
            let r = Rect::from_center_size(rect.center(), egui::vec2(14.0, 14.0));
            paint_icon(ui.painter(), r, VectorIcon::ChevronDown, TEXT_SECONDARY);
        })
}

/// Whether the next settings row gets a line above it: only inside a [`rows`] group, and not its first.
#[derive(Clone, Copy, Default, PartialEq)]
enum RowLine {
    #[default]
    Never,
    NotYet,
    Always,
}

/// Puts a thin line between the settings rows made by `add`.
pub fn rows(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let id = Id::new("row_line");
    ui.data_mut(|d| d.insert_temp(id, RowLine::NotYet));
    add(ui);
    ui.data_mut(|d| d.insert_temp(id, RowLine::Never));
}

/// A row of plain text or icon buttons whose first one lines up with the text above it, not the
/// space of `by` points around that button.
pub fn flush_left<R>(ui: &mut Ui, by: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (_, row) = ui.allocate_space(vec2(ui.available_width(), CONTROL_H));
    let row = row.with_min_x(row.left() - by);
    let layout = Layout::left_to_right(Align::Center);
    add(&mut ui.new_child(UiBuilder::new().max_rect(row).layout(layout)))
}

fn row_line(ui: &mut Ui) {
    let id = Id::new("row_line");
    match ui.data(|d| d.get_temp::<RowLine>(id)).unwrap_or_default() {
        RowLine::Never => {}
        RowLine::NotYet => ui.data_mut(|d| d.insert_temp(id, RowLine::Always)),
        RowLine::Always => {
            ui.add_space(6.0);
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(line, 0.0, BORDER_SUBTLE);
            ui.add_space(6.0);
        }
    }
}

/// A settings row: its name at the left, its controls at the right.
pub fn form_row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    row_line(ui);
    let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), CONTROL_H));
    let label_w = if row.width() < 520.0 { 130.0 } else { 190.0 };
    // Right-aligned by how wide the controls were in the last frame. They always get the same
    // room, because some of them take whatever there is.
    let id = ui.next_auto_id().with("controls");
    let known = ui.data(|d| d.get_temp::<f32>(id));
    let room = (row.width() - label_w - 16.0).max(80.0);
    let left = row.right() - known.unwrap_or(room);
    let controls = Rect::from_min_size(pos2(left, row.top()), vec2(room, CONTROL_H));
    let layout = Layout::left_to_right(Align::Center);
    let mut controls_ui = ui.new_child(UiBuilder::new().id_salt(id).max_rect(controls).layout(layout));
    let result = add(&mut controls_ui);
    let used = controls_ui.min_rect();
    if known.is_none_or(|w| (w - used.width()).abs() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id, used.width()));
        ui.ctx().request_discard("the controls of a row changed their width");
    }

    let name = fit_text(ui, label, FontId::proportional(14.0), TEXT_PRIMARY, left - row.left() - 12.0);
    paint_text_left(ui, name, row.left(), row.center().y);
    ui.allocate_rect(row.with_max_y(used.bottom().max(row.bottom())), Sense::hover());
    result
}

/// A white slider for a settings row.
pub fn slider<T: egui::emath::Numeric>(ui: &mut Ui, value: &mut T, range: RangeInclusive<T>, width: f32) -> Response {
    ui.spacing_mut().slider_width = width;
    ui.visuals_mut().selection.bg_fill = TEXT_PRIMARY;
    let slider = ui.add(egui::Slider::new(value, range.clone()).show_value(false).trailing_fill(true));
    // egui fills the knob with the rail colour; cover it, as the viewer does.
    let rail = slider.rect.x_range().shrink(slider.rect.height() / 2.5);
    let (min, max) = (range.start().to_f64() as f32, range.end().to_f64() as f32);
    let x = egui::remap_clamp(value.to_f64() as f32, min..=max, rail);
    let r = if slider.has_focus() || slider.hovered() { 8.5 } else { 7.5 };
    ui.painter().circle_filled(pos2(x, slider.rect.center().y), r, TEXT_PRIMARY);
    slider
}

/// A settings row whose only control is a switch.
pub fn toggle_row(ui: &mut Ui, label: &str, on: &mut bool) {
    form_row(ui, label, |ui| toggle(ui, on, label));
}

fn paint_texture(ui: &Ui, tex: &TextureHandle, rect: Rect, uv: Rect, radius: CornerRadius) {
    ui.painter().add(
        egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex.id(), uv),
    );
}

/// Fills `rect` with the texture, cropping whatever doesn't fit its shape.
pub fn paint_image_cover(ui: &Ui, tex: &TextureHandle, rect: Rect, radius: CornerRadius) {
    let size = tex.size_vec2();
    let (image, target) = (size.x / size.y.max(1.0), rect.width() / rect.height().max(1.0));
    let uv = if image > target {
        egui::vec2(target / image, 1.0)
    } else {
        egui::vec2(1.0, image / target)
    };
    let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), uv);
    paint_texture(ui, tex, rect, uv, radius);
}

/// Fits the whole texture inside `rect` without distorting it.
pub fn paint_image_contain(ui: &Ui, tex: &TextureHandle, rect: Rect, radius: CornerRadius) {
    let size = tex.size_vec2();
    let scale = (rect.width() / size.x.max(1.0)).min(rect.height() / size.y.max(1.0));
    let mut fitted = size * scale;
    // Captures are often a pixel or two off 16:9; don't show a hairline bar for that.
    if rect.width() - fitted.x < 4.0 && rect.height() - fitted.y < 4.0 {
        fitted = rect.size();
    }
    let target = Rect::from_center_size(rect.center(), fitted);
    let radius = if target == rect { radius } else { CornerRadius::ZERO };
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    paint_texture(ui, tex, target, uv, radius);
}
