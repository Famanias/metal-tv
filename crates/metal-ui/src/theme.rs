use egui::{Color32, CornerRadius, Margin, Stroke, Style, Visuals};

pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0E, 0x0F, 0x12);
pub const BG_TITLEBAR: Color32 = Color32::from_rgb(0x12, 0x14, 0x19);
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x16, 0x18, 0x1D);
pub const BG_CONTROL: Color32 = Color32::from_rgb(0x1E, 0x21, 0x28);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x26, 0x2A, 0x33);
pub const BORDER_ACTIVE: Color32 = Color32::from_rgb(0x34, 0x3A, 0x46);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF1, 0xF3, 0xF5);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x93, 0x9B, 0xA8);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x5E, 0x66, 0x73);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
pub const ACCENT_AMBER_HOVER: Color32 = Color32::from_rgb(0xFB, 0xBF, 0x24);
pub const STATUS_LIVE: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const STATUS_DANGER: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);

pub fn apply_theme(ctx: &egui::Context) {
    let mut style: Style = (*ctx.style()).clone();
    let mut v = Visuals::dark();

    v.panel_fill = BG_CANVAS;
    v.window_fill = BG_SURFACE;
    v.faint_bg_color = BG_TITLEBAR;
    v.extreme_bg_color = BG_CANVAS;
    v.code_bg_color = BG_CONTROL;
    v.override_text_color = Some(TEXT_PRIMARY);
    v.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.window_corner_radius = CornerRadius::same(10);

    v.widgets.noninteractive.bg_fill = BG_SURFACE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    v.widgets.inactive.bg_fill = BG_CONTROL;
    v.widgets.inactive.weak_bg_fill = BG_CONTROL;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = CornerRadius::same(6);

    v.widgets.hovered.bg_fill = Color32::from_rgb(0x25, 0x29, 0x32);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x25, 0x29, 0x32);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_ACTIVE);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.hovered.corner_radius = CornerRadius::same(6);

    v.widgets.active.bg_fill = Color32::from_rgb(0x2A, 0x2F, 0x3A);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x2A, 0x2F, 0x3A);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_AMBER);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.active.corner_radius = CornerRadius::same(6);

    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0xF5, 0x9E, 0x0B, 55);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT_AMBER);

    style.visuals = v;
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    style.spacing.window_margin = Margin::same(16);

    ctx.set_style(style);
}

pub fn format_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m:02}:{s:02}")
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
