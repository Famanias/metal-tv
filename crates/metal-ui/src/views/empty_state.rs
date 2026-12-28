use crate::theme::{poster, ACCENT_AMBER, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::titlebar::TITLEBAR_H;
use crate::widgets::{fit_text, paint_text_left};
use egui::emath::TSTransform;
use egui::text::{LayoutJob, TextFormat};
use egui::{pos2, vec2, FontId, Rect, Sense, Shape, Ui, WidgetInfo, WidgetType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyStateAction {
    None,
    PickSource,
    Import,
}

/// Larger letters than this would make the font's texture take tens of megabytes, so on a large
/// screen they're enlarged instead.
const LARGEST_PIXELS: f32 = 300.0;

/// Three lines that fill the window. Only the hotkey is amber: it's what to remember.
fn statement(ui: &Ui, area: Rect, clip_hotkey: &str) {
    let key = clip_hotkey.trim().to_uppercase();
    let second = if key.is_empty() { ["PRESS ", "YOUR KEY"] } else { ["PRESS ", key.as_str()] };
    let lines = [vec![("PLAY.", false)], vec![(second[0], false), (second[1], true), (".", false)], vec![("KEEP IT.", false)]];
    let size = (LARGEST_PIXELS / ui.ctx().pixels_per_point()).round();
    let galleys = lines.map(|line| {
        let mut job = LayoutJob::default();
        for (text, amber) in line {
            let color = if amber { ACCENT_AMBER } else { TEXT_PRIMARY };
            job.append(text, 0.0, TextFormat::simple(poster(text, size), color));
        }
        ui.painter().layout_job(job)
    });
    let widest = galleys.iter().map(|g| g.size().x).fold(1.0, f32::max);
    // A line is a capital (0.86) and the gap below it.
    const LINE: f32 = 0.98;
    let scale = (area.width() / (widest / size)).min(area.height() / (2.0 * LINE + 0.86)) / size;
    for (i, galley) in galleys.into_iter().enumerate() {
        let baseline = galley.rows[0].glyphs.first().map_or(size, |g| g.pos.y);
        let y = area.top() + (0.86 + i as f32 * LINE) * size * scale;
        let mut text = Shape::galley(pos2(0.0, -baseline), galley, TEXT_PRIMARY);
        text.transform(TSTransform::new(vec2(area.left(), y), scale));
        ui.painter().add(text);
    }
}

fn text_button(ui: &mut Ui, right: f32, y: f32, text: &str, tip: &str) -> (f32, bool) {
    let g = fit_text(ui, text, FontId::proportional(14.0), TEXT_SECONDARY, 400.0);
    let rect = Rect::from_min_max(pos2(right - g.size().x, y - 14.0), pos2(right, y + 14.0));
    let resp = ui.interact(rect.expand2(vec2(6.0, 0.0)), ui.id().with(text), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, text));
    let color = if resp.hovered() || resp.has_focus() { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let g = fit_text(ui, text, FontId::proportional(14.0), color, 400.0);
    paint_text_left(ui, g, rect.left(), y);
    crate::widgets::paint_focus(ui, &resp, resp.rect);
    (rect.left(), resp.on_hover_text(tip).clicked())
}

/// The first screen, before there are any clips. The recorder's status goes above the two buttons,
/// into the place this returns: its right end and its middle.
pub fn show_empty_state(ui: &mut Ui, clip_hotkey: &str) -> (EmptyStateAction, egui::Pos2) {
    let area = ui.max_rect();
    let narrow = area.width() < 1000.0;
    let margin = if narrow { 20.0 } else { 40.0 };
    let mut letters = area.shrink(margin).with_min_y(area.top() + TITLEBAR_H + margin * 0.8);
    // The short last line leaves room for the small text, but not in every shape of window.
    if area.width() < area.height() * 1.62 {
        letters.max.y -= 72.0;
    }
    statement(ui, letters, clip_hotkey);

    let mut action = EmptyStateAction::None;
    let (right, y) = (area.right() - margin, area.bottom() - margin - 4.0);
    let tip = "Copies videos into your library. You can also drag them into this window.";
    let (left, open) = text_button(ui, right, y, "Import videos you already have", tip);
    if open {
        action = EmptyStateAction::Import;
    }
    if text_button(ui, left - 28.0, y, "Choose what to record", "Opens the settings").1 {
        action = EmptyStateAction::PickSource;
    }
    (action, pos2(right, y - 38.0))
}
