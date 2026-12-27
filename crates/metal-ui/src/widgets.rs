//! Shared controls, so every screen uses the same shapes, sizes and states.

use crate::icons::{paint_icon, VectorIcon};
use crate::theme::{
    mono, semibold, ACCENT_AMBER, ACCENT_AMBER_HOVER, ACCENT_TINT, BG_CANVAS, BG_CONTROL, BG_HOVER,
    BG_SURFACE, BORDER_ACTIVE, BORDER_SUBTLE, STATUS_DANGER, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Galley, Layout, Margin, Pos2, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, WidgetInfo, WidgetType,
};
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

pub fn panel_frame() -> Frame {
    Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(16))
}

pub fn modal_frame() -> Frame {
    panel_frame()
        .stroke(Stroke::new(1.0_f32, BORDER_ACTIVE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(20))
}

/// Centred dialog over a dimmed window. Escape or a click outside asks to close it.
pub fn modal<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    // Modal frame adds 20px inner margin per side plus outer viewport breathing room.
    let max_w = (ctx.screen_rect().width() - 72.0).max(240.0);
    let width = width.min(max_w);
    let resp = egui::Modal::new(egui::Id::new(id))
        .backdrop_color(Color32::from_black_alpha(150))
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

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(TEXT_MUTED));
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
        self.width.unwrap_or_else(|| (self.content_width(ui) + 28.0).ceil())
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
        let (fill, border, fg) = match self.kind {
            ButtonKind::Primary if down => (ACCENT_AMBER, ACCENT_AMBER, BG_CANVAS),
            ButtonKind::Primary if hot => (ACCENT_AMBER_HOVER, ACCENT_AMBER_HOVER, BG_CANVAS),
            ButtonKind::Primary => (ACCENT_AMBER, ACCENT_AMBER, BG_CANVAS),
            ButtonKind::Secondary if down => (BG_CONTROL, BORDER_ACTIVE, TEXT_PRIMARY),
            ButtonKind::Secondary if hot => (BG_HOVER, BORDER_ACTIVE, TEXT_PRIMARY),
            ButtonKind::Secondary => (BG_CONTROL, BORDER_ACTIVE, TEXT_PRIMARY),
            // Dark text on the danger red keeps the label above 4.5:1.
            ButtonKind::Danger if hot && !down => {
                (Color32::from_rgb(0xF8, 0x71, 0x71), STATUS_DANGER, BG_CANVAS)
            }
            ButtonKind::Danger => (STATUS_DANGER, STATUS_DANGER, BG_CANVAS),
        };
        ui.painter().rect(
            rect,
            6.0,
            fill,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        if resp.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                8.0,
                Stroke::new(1.5_f32, TEXT_PRIMARY),
                StrokeKind::Inside,
            );
        }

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

/// Joined row of mutually exclusive options. Returns the option clicked this frame.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    options: &[(T, &str)],
    current: Option<T>,
) -> Option<T> {
    segmented_fit(ui, options, current, ui.available_width())
}

/// Like [`segmented`], compressing horizontal cell padding when constrained by `max_width`.
pub fn segmented_fit<T: Copy + PartialEq>(
    ui: &mut Ui,
    options: &[(T, &str)],
    current: Option<T>,
    max_width: f32,
) -> Option<T> {
    let text_widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| {
            let g = fit_text(ui, label, FontId::proportional(12.5), TEXT_PRIMARY, f32::INFINITY);
            g.size().x
        })
        .collect();
    let count = options.len().max(1) as f32;
    let total_text: f32 = text_widths.iter().sum();
    let pad = if max_width.is_finite() && total_text + 24.0 * count > max_width {
        ((max_width - total_text) / count).clamp(8.0, 24.0)
    } else {
        24.0
    };
    let widths: Vec<f32> = text_widths.into_iter().map(|w| (w + pad).ceil()).collect();
    let (rect, outer) =
        ui.allocate_exact_size(egui::vec2(widths.iter().sum(), CONTROL_H), Sense::hover());
    ui.painter().rect(
        rect,
        6.0,
        BG_CONTROL,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let mut clicked = None;
    let mut x = rect.left();
    let last = options.len().saturating_sub(1);
    let mut active_cell = None;
    for (i, ((value, label), w)) in options.iter().zip(widths).enumerate() {
        let cell = Rect::from_min_size(Pos2::new(x, rect.top()), egui::vec2(w, CONTROL_H));
        x += w;
        let active = current == Some(*value);
        let resp = ui.interact(cell, outer.id.with(i), Sense::click());
        resp.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, true, active, *label)
        });
        if resp.clicked() {
            clicked = Some(*value);
        }
        let radius = CornerRadius {
            nw: if i == 0 { 6 } else { 0 },
            sw: if i == 0 { 6 } else { 0 },
            ne: if i == last { 6 } else { 0 },
            se: if i == last { 6 } else { 0 },
        };
        if resp.hovered() && !active {
            ui.painter().rect_filled(cell.shrink(1.0), radius, BG_HOVER);
        }
        if i != last {
            ui.painter().vline(
                cell.right(),
                cell.shrink(1.0).y_range(),
                Stroke::new(1.0_f32, BORDER_SUBTLE),
            );
        }
        if active {
            active_cell = Some((cell, radius));
        }
        let color = if active {
            ACCENT_AMBER
        } else if resp.hovered() || resp.has_focus() {
            TEXT_PRIMARY
        } else {
            TEXT_SECONDARY
        };
        if active {
            ui.painter().rect_filled(cell, radius, ACCENT_TINT);
        }
        let g = fit_text(ui, label, FontId::proportional(12.5), color, f32::INFINITY);
        let left = cell.center().x - g.size().x * 0.5;
        paint_text_left(ui, g, left, cell.center().y);
        if resp.has_focus() {
            ui.painter().rect_stroke(
                cell.shrink(2.0),
                4.0,
                Stroke::new(1.0_f32, TEXT_PRIMARY),
                StrokeKind::Inside,
            );
        }
    }
    // Drawn last so the neighbours' dividers never cut into the outline.
    if let Some((cell, radius)) = active_cell {
        ui.painter().rect_stroke(
            cell,
            radius,
            Stroke::new(1.0_f32, ACCENT_AMBER),
            StrokeKind::Inside,
        );
    }
    clicked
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
        BORDER_ACTIVE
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

/// A line of copy ending in a raised key, on one recessed strip: `Save it anytime with [F8]`.
pub fn hotkey_strip(ui: &mut Ui, text: &str, key: &str) {
    let text = fit_text(ui, text, FontId::proportional(12.5), TEXT_SECONDARY, f32::INFINITY);
    let key = fit_text(ui, key, mono(12.0), ACCENT_AMBER, 120.0);
    let key_w = key.size().x + 16.0;
    let size = egui::vec2(14.0 + text.size().x + 10.0 + key_w + 8.0, 38.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let border = Stroke::new(1.0_f32, BORDER_SUBTLE);
    ui.painter()
        .rect(rect, 6.0, BG_CANVAS, border, StrokeKind::Inside);
    paint_text_left(ui, text, rect.left() + 14.0, rect.center().y);
    let cap = Rect::from_center_size(
        Pos2::new(rect.right() - 8.0 - key_w * 0.5, rect.center().y),
        egui::vec2(key_w, 22.0),
    );
    ui.painter().rect(
        cap,
        4.0,
        BG_CONTROL,
        Stroke::new(1.0_f32, BORDER_ACTIVE),
        StrokeKind::Inside,
    );
    paint_text_left(ui, key, cap.left() + 8.0, cap.center().y);
}

/// Capture status: coloured dot plus text, shortened to fit `max_width`. With `opens_menu` it's a
/// button with a chevron.
pub fn status_pill(
    ui: &mut Ui,
    color: Color32,
    text: &str,
    max_width: f32,
    opens_menu: bool,
) -> Response {
    let around = if opens_menu { 54.0 } else { 34.0 };
    let galley = fit_text(ui, text, mono(11.5), TEXT_SECONDARY, max_width - around);
    let size = egui::vec2(galley.size().x + around, 26.0);
    let sense = if opens_menu { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let lit = opens_menu && (resp.hovered() || resp.has_focus());
    ui.painter().rect(
        rect,
        6.0,
        if lit { BG_HOVER } else { BG_CONTROL },
        Stroke::new(1.0_f32, if resp.has_focus() { ACCENT_AMBER } else { BORDER_SUBTLE }),
        StrokeKind::Inside,
    );
    if opens_menu {
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, text));
        let at = Pos2::new(rect.right() - 16.0, rect.center().y);
        let chevron = Rect::from_center_size(at, egui::vec2(14.0, 14.0));
        paint_icon(ui.painter(), chevron, VectorIcon::ChevronDown, TEXT_SECONDARY);
    }
    ui.painter()
        .circle_filled(Pos2::new(rect.left() + 13.0, rect.center().y), 3.5, color);
    let elided = galley.elided;
    paint_text_left(ui, galley, rect.left() + 24.0, rect.center().y);
    if elided {
        resp.on_hover_text(text)
    } else {
        resp
    }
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

/// Label column plus controls, used by every settings row.
pub fn form_row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.set_min_height(CONTROL_H);
        row_label(ui, label);
        add(ui)
    })
    .inner
}

/// The label column of [`form_row`], for rows that are taller than a control.
pub fn row_label(ui: &mut Ui, label: &str) {
    let label_w = if ui.available_width() < 520.0 { 150.0 } else { 190.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(label_w, CONTROL_H), Sense::hover());
    let g = fit_text(ui, label, FontId::proportional(13.0), TEXT_PRIMARY, rect.width());
    paint_text_left(ui, g, rect.left(), rect.center().y);
}

/// A settings row whose only control is a right-aligned switch.
pub fn toggle_row(ui: &mut Ui, label: &str, on: &mut bool) {
    ui.horizontal(|ui| {
        ui.set_min_height(CONTROL_H);
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            toggle(ui, on, label);
        });
    });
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
