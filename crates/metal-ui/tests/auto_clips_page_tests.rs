//! The settings page for automatic clips.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use metal_core::config::AppConfig;
use metal_core::highlights::{AutoClipConfig, Game, Steal};
use metal_core::models::{CaptureState, CaptureStatus};
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::ipc_client::BackgroundDaemonClient;
use metal_ui::qa_seed::show_qa_auto_clips;
use metal_ui::theme::apply_theme;
use metal_ui::views::auto_clips::{summary, watching};
use metal_ui::views::settings::SettingsSection;
use tempfile::{tempdir, TempDir};

struct Page {
    ctx: egui::Context,
    app: MetalApp,
    _dir: TempDir,
}

fn texts(shape: &egui::Shape, found: &mut Vec<(String, Pos2)>) {
    match shape {
        egui::Shape::Text(t) => found.push((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5)),
        egui::Shape::Vec(inner) => inner.iter().for_each(|s| texts(s, found)),
        _ => {}
    }
}

impl Page {
    fn open(prepare: impl FnOnce(&mut MetalApp)) -> Self {
        let dir = tempdir().unwrap();
        let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
        app.route = ActiveRoute::Settings;
        app.settings_ui.active_section = SettingsSection::AutoClips;
        prepare(&mut app);
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let mut page = Self { ctx, app, _dir: dir };
        for _ in 0..3 {
            page.frame(vec![]);
        }
        page
    }

    /// Every text of the page, and its middle.
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        // Tall enough for all games.
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 1500.0)));
        let app = &mut self.app;
        let out = self.ctx.run(RawInput { screen_rect, events, ..Default::default() }, |c| app.render_ui(c));
        let mut found = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut found));
        found
    }

    fn find(&mut self, text: &str) -> Option<Pos2> {
        self.frame(vec![]).into_iter().find(|(t, _)| t == text).map(|(_, at)| at)
    }

    fn click(&mut self, pos: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for event in [Event::PointerMoved(pos), button(true), button(false)] {
            self.frame(vec![event]);
        }
    }

    fn click_text(&mut self, text: &str) {
        let at = self.find(text).unwrap_or_else(|| panic!("{text} isn't on the page"));
        self.click(at);
    }

    /// Clicks the switch at the right end of a row.
    fn flip(&mut self, row: &str) {
        let at = self.find(row).unwrap_or_else(|| panic!("{row} isn't on the page"));
        self.click(Pos2::new(1222.0, at.y));
    }

    fn says(&mut self, text: &str) -> bool {
        self.frame(vec![]).iter().any(|(t, _)| t.contains(text))
    }
}

const SWITCH: &str = "Save My Best Kills by Themselves";

#[test]
fn each_game_is_picked_by_itself_and_saved() {
    let mut page = Page::open(|_| {});
    page.flip(SWITCH);
    assert!(page.app.config.auto_clip.enabled);
    // Valorant is open from the start.
    page.click_text("Kill");
    page.click_text("Double Kill");
    page.click_text("Triple Kill");
    assert!(page.says("Kill, 4 Kills, Ace"));
    page.click_text("Kill");
    page.click_text("Valorant");
    assert!(page.find("Ace").is_none());

    page.click_text("League of Legends");
    page.click_text("Dragon Steal");
    page.flip("Counter-Strike 2");
    let games = &page.app.config.auto_clip.games;
    assert_eq!(games.valorant.kills, [4, 5]);
    assert_eq!(games.league.steals, [Steal::Baron, Steal::Herald]);
    assert_eq!(games.league.kills, [2, 3, 4, 5]);
    assert!(!games.cs2.on && games.dota2.on);

    page.click_text("Save Settings");
    let saved = AppConfig::load_or_default(&page.app.config_path).unwrap();
    assert_eq!(saved.auto_clip, page.app.config.auto_clip);
    // Back to how it was is no change.
    page.click_text("Dragon Steal");
    assert!(page.app.has_unsaved_settings());
    page.click_text("Dragon Steal");
    assert!(!page.app.has_unsaved_settings());
}

#[test]
fn searching_leaves_only_the_games_with_that_name() {
    let mut page = Page::open(|app| app.settings_ui.auto_clips.search = " MARVEL".into());
    assert!(page.find("Marvel Rivals").is_some() && page.find("Valorant").is_none());
    page.click_text("Marvel Rivals");
    assert!(page.find("Unstoppable (7+)").is_some());
    page.app.settings_ui.auto_clips.search = "Tetris".into();
    assert!(page.find("Marvel Rivals").is_none() && page.says("No supported game has that name."));
}

#[test]
fn problems_are_said_only_while_it_is_on() {
    let error = "Counter-Strike 2 can't report kills.";
    let mut page = Page::open(|app| {
        app.config.buffer_seconds = 60;
        let status = CaptureStatus { auto_clip_error: Some(error.into()), ..Default::default() };
        app.ipc = BackgroundDaemonClient::pretending(status);
    });
    assert!(!page.says(error) && !page.says("Your replay is short"));
    page.app.config.auto_clip.enabled = true;
    assert!(page.says(error));
    page.app.config.buffer_seconds = 30;
    assert!(page.says("Your replay is short"));
}

#[test]
fn the_page_shows_which_game_is_watched() {
    let mut page = Page::open(show_qa_auto_clips);
    assert!(page.says("Watching Valorant"));

    let mut auto = AutoClipConfig { enabled: true, ..Default::default() };
    let mut status = CaptureStatus {
        state: CaptureState::Recording,
        active_source_label: Some("Auto • Counter-Strike 2".into()),
        ..Default::default()
    };
    assert_eq!(watching(&auto, &status, true).1, "Watching Counter-Strike 2");
    auto.games.cs2.on = false;
    assert_eq!(watching(&auto, &status, true).1, "Counter-Strike 2 is open, but turned off below");
    status.state = CaptureState::Idle;
    assert!(watching(&auto, &status, true).1.starts_with("Waiting for a game"));
    assert_eq!(watching(&auto, &status, false).1, "Recorder is offline");
    auto.enabled = false;
    assert_eq!(watching(&auto, &status, true).1, "Off");
}

#[test]
fn what_is_picked_is_summed_up_in_the_words_of_the_game() {
    let mut games = AutoClipConfig::default().games;
    assert_eq!(summary(Game::Valorant, &games.valorant), "Double Kill and up");
    assert_eq!(summary(Game::League, &games.league), "Double Kill and up, steals");
    games.rivals.kills = vec![1, 2, 3, 4, 5, 6, 7];
    assert_eq!(summary(Game::Rivals, &games.rivals), "Every KO");
    games.dota2.kills = vec![5, 3];
    assert_eq!(summary(Game::Dota2, &games.dota2), "Triple Kill, Rampage");
    games.league.kills.clear();
    assert_eq!(summary(Game::League, &games.league), "Steals");
    games.league.steals = vec![Steal::Baron];
    assert_eq!(summary(Game::League, &games.league), "Baron Steal");
    games.cs2.kills.clear();
    assert_eq!(summary(Game::Cs2, &games.cs2), "Nothing ticked, so nothing is saved");
    games.cs2.on = false;
    assert_eq!(summary(Game::Cs2, &games.cs2), "Off");
}
