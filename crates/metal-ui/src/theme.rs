use egui::{
    epaint::Shadow, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, Style,
    TextStyle, Visuals,
};
use std::sync::Arc;

pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0A, 0x0A, 0x0B);
/// Dialogs, menus and the strips along the bottom: whatever lies on top of a screen.
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x17, 0x18, 0x1A);
pub const BG_CONTROL: Color32 = Color32::from_rgb(0x20, 0x21, 0x24);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x20, 0x21, 0x25);
pub const BORDER_ACTIVE: Color32 = Color32::from_rgb(0x3E, 0x40, 0x46);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF2);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x9A, 0x9D, 0xA3);
/// Still above 4.5:1 on every background but `BG_CONTROL`.
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x84, 0x87, 0x8D);
/// Quieter text over a picture, where the greys would disappear.
pub const TEXT_ON_PICTURE: Color32 = Color32::from_rgb(0xD2, 0xD4, 0xD6);
/// Section names that aren't open. Only for very large text: 3.5:1.
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x66, 0x69, 0x6F);
/// Only for the main action, what's selected or playing, and favorites.
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
pub const ACCENT_AMBER_HOVER: Color32 = Color32::from_rgb(0xFB, 0xBF, 0x24);
pub const BG_HOVER: Color32 = Color32::from_rgb(0x2A, 0x2B, 0x2F);
pub const STATUS_LIVE: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const STATUS_DANGER: Color32 = Color32::from_rgb(0xF0, 0x52, 0x52);

const POSTER: &str = "poster";
const SEMIBOLD: &str = "semibold";

/// Inter SemiBold. egui's `.strong()` only changes colour, so headings need a real weight.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Anton, for titles in capitals. It only has Latin letters, and a word half in another font looks
/// broken, so a title in any other script is all Inter.
pub fn poster(text: &str, size: f32) -> FontId {
    let latin = |c: char| matches!(c, '\0'..='\u{24F}' | '\u{1E00}'..='\u{1EFF}');
    if text.chars().any(|c| c.is_alphabetic() && !latin(c)) {
        semibold((size * 0.84).round())
    } else {
        FontId::new(size, FontFamily::Name(POSTER.into()))
    }
}

/// JetBrains Mono, for measurements: durations, sizes, paths and keys.
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

type ScriptFont = (&'static str, fn(char) -> bool);

/// Windows' own fonts for scripts that ours don't have, each with a letter only it is needed for.
/// They take 9 to 20 MB, so one is loaded only once a clip has such a title.
const SCRIPT_FONTS: [ScriptFont; 3] = [
    ("YuGothB.ttc", |c| matches!(c, '\u{3040}'..='\u{30FF}')),
    ("malgunbd.ttf", |c| matches!(c, '\u{AC00}'..='\u{D7AF}')),
    ("msyhbd.ttc", |c| matches!(c, '\u{4E00}'..='\u{9FFF}')),
];

/// Loads the fonts needed to show `texts`, if they aren't there yet.
pub fn load_script_fonts<'a>(ctx: &egui::Context, texts: impl Iterator<Item = &'a str>) {
    let mut needed = [false; SCRIPT_FONTS.len()];
    for c in texts.flat_map(str::chars).filter(|c| *c >= '\u{3040}') {
        if let Some(i) = SCRIPT_FONTS.iter().position(|(_, has)| has(c)) {
            needed[i] = true;
        }
    }
    // The Japanese font has the Chinese characters that Japanese titles use.
    needed[2] &= !needed[0];
    let id = egui::Id::new("script_fonts");
    let loaded: [bool; SCRIPT_FONTS.len()] = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    if needed.iter().zip(loaded).any(|(needed, loaded)| *needed && !loaded) {
        ctx.data_mut(|d| d.insert_temp(id, needed));
        install_fonts(ctx, needed);
    }
}

fn install_fonts(ctx: &egui::Context, scripts: [bool; SCRIPT_FONTS.len()]) {
    let mut fonts = FontDefinitions::default();
    for (name, bytes) in [
        ("Anton", &include_bytes!("../assets/fonts/Anton-Regular.ttf")[..]),
        ("Inter", &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..]),
        ("Inter-SemiBold", &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..]),
        ("JetBrainsMono", &include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")[..]),
    ] {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    // egui's bundled fonts stay behind ours as glyph fallbacks.
    let mut fallbacks = fonts.families[&FontFamily::Proportional].clone();
    let folder = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    for ((file, _), _) in SCRIPT_FONTS.iter().zip(scripts).filter(|(_, needed)| *needed) {
        if let Ok(bytes) = std::fs::read(format!(r"{folder}\Fonts\{file}")) {
            fonts.font_data.insert((*file).to_owned(), Arc::new(FontData::from_owned(bytes)));
            fallbacks.push((*file).to_owned());
        }
    }
    let with_first = |first: &str| {
        let mut list = vec![first.to_owned()];
        list.extend(fallbacks.iter().cloned());
        list
    };
    let (regular, bold) = (with_first("Inter"), with_first("Inter-SemiBold"));
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), bold.clone());
    let mut titles = bold;
    titles.insert(0, "Anton".to_owned());
    fonts.families.insert(FontFamily::Name(POSTER.into()), titles);
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "JetBrainsMono".to_owned());
    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &egui::Context) {
    // There's only this look, whatever Windows itself is set to.
    ctx.set_theme(egui::Theme::Dark);
    install_fonts(ctx, Default::default());
    let mut style: Style = (*ctx.style()).clone();
    let mut v = Visuals::dark();

    v.panel_fill = BG_CANVAS;
    v.window_fill = BG_SURFACE;
    v.faint_bg_color = BG_CANVAS;
    v.extreme_bg_color = BG_CONTROL;
    v.code_bg_color = BG_CONTROL;
    v.override_text_color = Some(TEXT_PRIMARY);
    v.window_stroke = Stroke::NONE;
    v.window_corner_radius = CornerRadius::same(4);
    v.menu_corner_radius = CornerRadius::same(4);
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;

    let w = &mut v.widgets;
    for (state, fill) in [
        (&mut w.noninteractive, BG_SURFACE),
        (&mut w.inactive, BG_CONTROL),
        (&mut w.hovered, BG_HOVER),
        (&mut w.active, BORDER_ACTIVE),
        (&mut w.open, BG_HOVER),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
        state.corner_radius = CornerRadius::same(4);
        state.expansion = 0.0;
    }
    // Buttons and drop-downs are plain text until the pointer is on them.
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_ACTIVE);
    w.active.bg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    v.selection.bg_fill = BORDER_ACTIVE;
    v.selection.stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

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

    ctx.set_style_of(egui::Theme::Dark, style);
}

pub fn format_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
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

/// The stretch a replay keeps: `last minute`, `last 2 minutes`, `last 3 min 30 s`.
pub fn format_buffer_length(secs: u32) -> String {
    match secs {
        60 => "last minute".into(),
        s if s >= 60 && s % 60 == 0 => format!("last {} minutes", s / 60),
        s if s > 60 => format!("last {} min {} s", s / 60, s % 60),
        s => format!("last {s} seconds"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_in_one_font() {
        let anton = FontFamily::Name(POSTER.into());
        for title in ["Überraschung #1", "Đêm cuối cùng", "Ace 🔥 1v4!"] {
            assert_eq!(poster(title, 20.0).family, anton, "{title}");
        }
        for title in ["Северный город", "Ace 東京"] {
            assert_ne!(poster(title, 20.0).family, anton, "{title}");
        }
    }
}
