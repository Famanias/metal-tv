//! The settings page for automatic clips: what goes for every game, then each game with the
//! multi-kills it has words for.

use crate::game_art::GameArt;
use crate::icons::{paint_icon, VectorIcon};
use crate::theme::{
    semibold, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, BORDER_SUBTLE, STATUS_DANGER, STATUS_LIVE,
    TEXT_FAINT, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::library::search_field;
use crate::views::settings::card;
use crate::widgets::{
    fit_text, form_row, hint, paint_focus, paint_image_contain, paint_image_cover, paint_text_left, poster_label,
    slider, status_pill, toggle, toggle_row, CONTROL_H,
};
use egui::{pos2, vec2, Align, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use metal_core::config::AppConfig;
use metal_core::highlights::{AutoClipConfig, Game, GamePicks, Moment};
use metal_core::models::{CaptureState, CaptureStatus};

/// What's open on the page. None of it is saved.
#[derive(Debug, Clone)]
pub struct AutoClipsPage {
    pub open: Vec<Game>,
    pub search: String,
}

impl Default for AutoClipsPage {
    fn default() -> Self {
        Self { open: vec![Game::Valorant], search: String::new() }
    }
}

const PICTURE: egui::Vec2 = vec2(48.0, 64.0);
/// Where a game's name starts: after the arrow and the picture.
const NAME_X: f32 = 92.0;
const TICK_W: f32 = 150.0;

pub fn show_auto_clips(
    ui: &mut Ui,
    config: &mut AppConfig,
    page: &mut AutoClipsPage,
    art: &mut GameArt,
    status: &CaptureStatus,
    daemon_online: bool,
) {
    let replay_secs = config.buffer_seconds;
    let auto = &mut config.auto_clip;
    card(ui, "", |ui| {
        toggle_row(ui, "Save My Best Kills by Themselves", &mut auto.enabled);
        hint(
            ui,
            "Kills close together become one clip, named after the biggest one. During a full recording they're \
             only marked.",
        );
        let (color, text) = watching(auto, status, daemon_online);
        form_row(ui, "Status", |ui| status_pill(ui, color, &text, ui.available_width(), false));
        if let Some(error) = status.auto_clip_error.as_ref().filter(|_| daemon_online && auto.enabled) {
            ui.label(RichText::new(error).size(12.0).color(STATUS_DANGER));
        }
        dim_unless(ui, auto.enabled);
        form_row(ui, "Before the First Kill", |ui| {
            slider(ui, &mut auto.before_secs, 3..=60, 200.0);
            ui.label(format!("{} s", auto.before_secs));
        });
        form_row(ui, "After the Last Kill", |ui| {
            slider(ui, &mut auto.after_secs, 2..=30, 200.0);
            ui.label(format!("{} s", auto.after_secs));
        });
        if auto.before_secs + auto.after_secs + 20 > replay_secs {
            hint(
                ui,
                "Your replay is short for this, so long fights may be cut. A longer Replay Length helps.",
            );
        }
    });
    ui.add_space(34.0);

    let (_, top) = ui.allocate_space(vec2(ui.available_width(), CONTROL_H));
    let mut title = ui.new_child(egui::UiBuilder::new().max_rect(top).layout(Layout::left_to_right(Align::Center)));
    poster_label(&mut title, "GAMES", 24.0);
    let search = top.with_min_x(top.right() - 260.0_f32.min(top.width() - 100.0));
    let mut field = ui.new_child(egui::UiBuilder::new().max_rect(search));
    search_field(&mut field, "game_search", "Search games", &mut page.search, search.width());
    ui.add_space(10.0);

    let wanted = page.search.trim().to_lowercase();
    let shown: Vec<Game> = Game::ALL.into_iter().filter(|g| g.name().to_lowercase().contains(&wanted)).collect();
    for game in &shown {
        ui.push_id(game.name(), |ui| show_game(ui, *game, auto.games.of_mut(*game), &mut page.open, art));
    }
    if shown.is_empty() {
        line(ui);
        ui.add_space(14.0);
        ui.label(RichText::new("No supported game has that name.").color(TEXT_SECONDARY));
    }
}

/// What the recorder does about kills right now.
pub fn watching(auto: &AutoClipConfig, status: &CaptureStatus, daemon_online: bool) -> (Color32, String) {
    if !auto.enabled {
        return (TEXT_MUTED, "Off".into());
    }
    if !daemon_online {
        return (TEXT_MUTED, "Recorder is offline".into());
    }
    let capturing = matches!(status.state, CaptureState::Buffering | CaptureState::Recording);
    let label = status.active_source_label.as_ref().filter(|_| capturing).map(|l| l.to_lowercase());
    let game = label.and_then(|l| Game::ALL.into_iter().find(|g| l.contains(&g.name().to_lowercase())));
    match game {
        Some(game) if auto.watches(game) => (STATUS_LIVE, format!("Watching {}", game.name())),
        Some(game) => (ACCENT_AMBER, format!("{} is open, but turned off below", game.name())),
        None => (ACCENT_AMBER, "Waiting for a game from the list below".into()),
    }
}

fn dim_unless(ui: &mut Ui, on: bool) {
    if !on {
        ui.multiply_opacity(0.45);
    }
}

fn line(ui: &mut Ui) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(line, 0.0, BORDER_SUBTLE);
}

fn show_game(ui: &mut Ui, game: Game, picks: &mut GamePicks, open: &mut Vec<Game>, art: &mut GameArt) {
    line(ui);
    let is_open = open.contains(&game);
    let (_, row) = ui.allocate_space(vec2(ui.available_width(), PICTURE.y + 16.0));
    let head = row.with_max_x(row.right() - 54.0);
    let resp = ui.interact(head, ui.id().with("head"), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, is_open, game.name())
    });
    if resp.clicked() {
        match is_open {
            true => open.retain(|g| *g != game),
            false => open.push(game),
        }
    }
    if resp.hovered() {
        ui.painter().rect_filled(head, 4.0, BG_SURFACE);
    }
    paint_focus(ui, &resp, head);
    let arrow = Rect::from_center_size(pos2(head.left() + 8.0, head.center().y), vec2(14.0, 14.0));
    let icon = if is_open { VectorIcon::ChevronDown } else { VectorIcon::ChevronRight };
    paint_icon(ui.painter(), arrow, icon, TEXT_SECONDARY);

    let place = Rect::from_min_size(pos2(head.left() + 30.0, head.center().y - PICTURE.y * 0.5), PICTURE);
    let mut faded = ui.new_child(egui::UiBuilder::new().max_rect(place));
    if !picks.on {
        faded.multiply_opacity(0.55);
    }
    paint_picture(&faded, game, place, art);

    let room = head.right() - head.left() - NAME_X - 8.0;
    let name = fit_text(ui, game.name(), semibold(15.0), TEXT_PRIMARY, room);
    paint_text_left(ui, name, head.left() + NAME_X, head.center().y - 11.0);
    let about = fit_text(ui, &summary(game, picks), FontId::proportional(12.5), TEXT_SECONDARY, room);
    paint_text_left(ui, about, head.left() + NAME_X, head.center().y + 11.0);

    let switch = Rect::from_center_size(pos2(row.right() - 19.0, row.center().y), vec2(38.0, 22.0));
    toggle(&mut ui.new_child(egui::UiBuilder::new().max_rect(switch)), &mut picks.on, game.name());

    if !is_open {
        return;
    }
    egui::Frame::new().inner_margin(egui::Margin { left: NAME_X as i8, right: 54, top: 0, bottom: 16 }).show(ui, |ui| {
        if !picks.on {
            ui.multiply_opacity(0.55);
        }
        show_ticks(ui, game, picks);
        ui.add_space(6.0);
        hint(ui, note(game));
    });
}

fn paint_picture(ui: &Ui, game: Game, rect: Rect, art: &mut GameArt) {
    let radius = CornerRadius::same(4);
    match art.get(ui.ctx(), game) {
        Some(picture) if picture.is_cover => paint_image_cover(ui, &picture.texture, rect, radius),
        Some(picture) => {
            ui.painter().rect_filled(rect, radius, BG_SURFACE);
            paint_image_contain(ui, &picture.texture, rect.shrink(4.0), radius);
        }
        // The game isn't on this PC, or not from where its pictures are known.
        None => {
            ui.painter().rect_filled(rect, radius, BG_CONTROL);
            let initials: String = game.name().split([' ', '-']).filter_map(|word| word.chars().next()).collect();
            let text = fit_text(ui, &initials, semibold(15.0), TEXT_MUTED, rect.width());
            ui.painter().galley(rect.center() - text.size() * 0.5, text, TEXT_MUTED);
        }
    }
}

/// A box to tick for each moment that this game has a word for.
fn show_ticks(ui: &mut Ui, game: Game, picks: &mut GamePicks) {
    let columns = ((ui.available_width() / TICK_W) as usize).max(1);
    let width = ui.available_width() / columns as f32;
    let kills = (1..=game.most_kills()).map(Moment::Kill);
    let moments: Vec<Moment> = kills.chain(game.steals().iter().copied().map(Moment::Steal)).collect();
    ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
    for row in moments.chunks(columns) {
        ui.horizontal(|ui| {
            for moment in row {
                let name = match moment {
                    Moment::Kill(n) if game == Game::Rivals && *n == game.most_kills() => "Unstoppable (7+)".into(),
                    _ => moment.label(game),
                };
                match moment {
                    Moment::Kill(n) => tick(ui, &mut picks.kills, *n, &name, width),
                    Moment::Steal(what) => tick(ui, &mut picks.steals, *what, &name, width),
                }
            }
        });
    }
}

fn tick<T: Copy + Ord>(ui: &mut Ui, picked: &mut Vec<T>, this: T, name: &str, width: f32) {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
    if resp.clicked() {
        match picked.contains(&this) {
            true => picked.retain(|other| *other != this),
            false => {
                picked.push(this);
                picked.sort(); // As in the saved settings, or it would count as a change.
            }
        }
    }
    let on = picked.contains(&this);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, name));
    let square = Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(18.0, 18.0));
    let (fill, edge) = match on {
        true => (ACCENT_AMBER, ACCENT_AMBER),
        false if resp.hovered() => (BG_CONTROL, TEXT_SECONDARY),
        false => (BG_CONTROL, TEXT_FAINT),
    };
    ui.painter().rect(square, 4.0, fill, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
    if on {
        paint_icon(ui.painter(), square.shrink(3.0), VectorIcon::Check, BG_CANVAS);
    }
    let color = if on || resp.hovered() { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let text = fit_text(ui, name, FontId::proportional(14.0), color, width - 36.0);
    paint_text_left(ui, text, rect.left() + 29.0, rect.center().y);
    paint_focus(ui, &resp, rect);
}

/// Which moments of a game are saved, in a few words.
pub fn summary(game: Game, picks: &GamePicks) -> String {
    if !picks.on {
        return "Off".into();
    }
    let word = |n: &u32| Moment::Kill(*n).label(game);
    let kills: Vec<u32> = (1..=game.most_kills()).filter(|n| picks.kills.contains(n)).collect();
    let mut parts: Vec<String> = match kills.as_slice() {
        [1, ..] if kills.len() as u32 == game.most_kills() => vec![format!("Every {}", word(&1))],
        [first, _, ..] if kills.len() as u32 == game.most_kills() - first + 1 => vec![format!("{} and up", word(first))],
        some => some.iter().map(word).collect(),
    };
    let steals: Vec<_> = game.steals().iter().filter(|s| picks.steals.contains(s)).collect();
    if !steals.is_empty() && steals.len() == game.steals().len() {
        parts.push(if parts.is_empty() { "Steals" } else { "steals" }.into());
    } else {
        parts.extend(steals.into_iter().map(|s| Moment::Steal(*s).label(game)));
    }
    if parts.is_empty() {
        return "Nothing ticked, so nothing is saved".into();
    }
    parts.join(", ")
}

fn note(game: Game) -> &'static str {
    match game {
        Game::Valorant => {
            "Metal TV looks for your kills in the recorded picture, so don't cover the kill list with an overlay."
        }
        Game::Rivals => {
            "Metal TV looks for your KOs in the recorded picture, so don't cover the KO banner with an overlay."
        }
        Game::League => "Works without any setup.",
        Game::Cs2 => {
            "Restart the game once after turning this on. Metal TV adds a small file to its settings folder, so it \
             reports your kills to this PC. Turning it off removes the file."
        }
        Game::Dota2 => {
            "Add -gamestateintegration to its launch options in Steam, then restart the game once. Metal TV adds a \
             small file to its settings folder, so it reports your kills to this PC. Turning it off removes the file."
        }
    }
}
