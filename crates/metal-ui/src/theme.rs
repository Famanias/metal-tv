use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, Style,
    TextStyle, Visuals,
};
use std::sync::Arc;

pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0E, 0x0F, 0x12);
pub const BG_TITLEBAR: Color32 = Color32::from_rgb(0x12, 0x14, 0x19);
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x16, 0x18, 0x1D);
pub const BG_CONTROL: Color32 = Color32::from_rgb(0x1E, 0x21, 0x28);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x26, 0x2A, 0x33);
pub const BORDER_ACTIVE: Color32 = Color32::from_rgb(0x34, 0x3A, 0x46);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF1, 0xF3, 0xF5);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x93, 0x9B, 0xA8);
/// Lifted from the original `#5E6673`, which was only ~3:1 against panels; this clears 4.5:1.
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x82, 0x8B, 0x99);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
pub const ACCENT_AMBER_HOVER: Color32 = Color32::from_rgb(0xFB, 0xBF, 0x24);
/// Fill behind selected controls (amber laid over `BG_CONTROL`).
pub const ACCENT_TINT: Color32 = Color32::from_rgb(0x36, 0x2B, 0x19);
pub const BG_HOVER: Color32 = Color32::from_rgb(0x25, 0x29, 0x32);
pub const STATUS_LIVE: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const STATUS_DANGER: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);

const SEMIBOLD: &str = "semibold";

/// Inter SemiBold. egui's `.strong()` only changes colour, so headings need a real weight.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// JetBrains Mono, for measurements: durations, sizes, paths and keys.
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (name, bytes) in [
        ("Inter", &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..]),
        ("Inter-SemiBold", &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..]),
        ("JetBrainsMono", &include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")[..]),
    ] {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    // egui's bundled fonts stay behind ours as glyph fallbacks.
    let fallbacks = fonts.families[&FontFamily::Proportional].clone();
    let with_first = |first: &str| {
        let mut list = vec![first.to_owned()];
        list.extend(fallbacks.iter().cloned());
        list
    };
    let (regular, bold) = (with_first("Inter"), with_first("Inter-SemiBold"));
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), bold);
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "JetBrainsMono".to_owned());
    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &egui::Context) {
    install_fonts(ctx);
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

    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_HOVER;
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
    // Shared control height, so labels centre against the control beside them.
    style.spacing.interact_size.y = 30.0;
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.0)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Heading, semibold(18.0)),
        (TextStyle::Monospace, mono(12.0)),
    ]
    .into();
    // Labels are chrome here, not selectable prose.
    style.interaction.selectable_labels = false;
    style.spacing.window_margin = Margin::same(16);

    ctx.set_style(style);
}

pub fn format_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m:02}:{s:02}")
}

/// Local, relative timestamp for clip metadata: `Today 21:14`, `Yesterday 19:02`, `Dec 19 08:30`.
pub fn format_when(at: chrono::DateTime<chrono::Utc>, now: chrono::DateTime<chrono::Local>) -> String {
    let local = at.with_timezone(&now.timezone());
    let days = (now.date_naive() - local.date_naive()).num_days();
    match days {
        0 => format!("Today {}", local.format("%H:%M")),
        1 => format!("Yesterday {}", local.format("%H:%M")),
        _ if chrono::Datelike::year(&local) == chrono::Datelike::year(&now) => {
            local.format("%b %d %H:%M").to_string()
        }
        _ => local.format("%b %d, %Y").to_string(),
    }
}

/// Buffer length as an adjective: `30-second`, `2-minute`.
pub fn format_buffer_length(secs: u32) -> String {
    if secs >= 60 && secs % 60 == 0 {
        format!("{}-minute", secs / 60)
    } else {
        format!("{secs}-second")
    }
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
