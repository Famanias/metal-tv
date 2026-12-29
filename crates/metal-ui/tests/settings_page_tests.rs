//! What's changed in Settings is either saved or said not to be, and the menus stay on screen.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Theme};
use metal_core::config::AppConfig;
use metal_core::sounds::{Sound, SoundSettings, SoundStyle};
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::theme::{apply_theme, BG_CONTROL};
use metal_ui::views::library::SORT_MENU;
use metal_ui::views::settings::SettingsSection;
use std::sync::Mutex;
use tempfile::{tempdir, TempDir};

struct Page {
    ctx: egui::Context,
    app: MetalApp,
    _dir: TempDir,
}

fn screen() -> Rect {
    Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0))
}

fn texts(shape: &egui::Shape, clip: Rect, found: &mut Vec<(String, Pos2)>) {
    match shape {
        egui::Shape::Text(t) => {
            let center = t.pos + t.galley.size() * 0.5;
            if clip.contains(center) {
                found.push((t.galley.text().to_owned(), center));
            }
        }
        egui::Shape::Vec(inner) => inner.iter().for_each(|s| texts(s, clip, found)),
        _ => {}
    }
}

impl Page {
    fn open(section: SettingsSection) -> Self {
        let dir = tempdir().unwrap();
        let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
        app.route = ActiveRoute::Settings;
        app.settings_ui.active_section = section;
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let mut page = Self { ctx, app, _dir: dir };
        page.frame(vec![]);
        page
    }

    /// Every text on screen, and its middle.
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let input = RawInput { screen_rect: Some(screen()), events, ..Default::default() };
        let app = &mut self.app;
        let out = self.ctx.run(input, |c| app.render_ui(c));
        let mut found = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, &mut found));
        found
    }

    fn find(&mut self, text: &str) -> Option<Pos2> {
        self.frame(vec![]).into_iter().find(|(t, _)| t.contains(text)).map(|(_, at)| at)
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
        let at = self.find(text).unwrap_or_else(|| panic!("{text} isn't on screen"));
        self.click(at);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
    }

    fn saved(&self) -> AppConfig {
        AppConfig::load_or_default(&self.app.config_path).unwrap()
    }
}

const UNSAVED: &str = "You have unsaved changes";
const REMINDER: &str = "Your changes in Settings aren't saved yet";

#[test]
fn unsaved_changes_are_shown_and_can_be_discarded() {
    let mut page = Page::open(SettingsSection::CaptureVideo);
    assert!(page.find(UNSAVED).is_none() && page.find("Discard").is_none());
    page.click_text("30 fps");
    assert_eq!(page.app.config.fps, 30);
    assert!(page.find(UNSAVED).is_some());
    page.click_text("Discard");
    assert_eq!(page.app.config.fps, 60);
    assert!(page.find(UNSAVED).is_none() && page.find("Discard").is_none());
}

#[test]
fn saying_that_settings_are_saved_ends_with_the_next_change() {
    let mut page = Page::open(SettingsSection::CaptureVideo);
    page.click_text("30 fps");
    page.click_text("Save Settings");
    assert!(page.find("Settings saved").is_some() && page.find("Discard").is_none());
    assert_eq!(page.saved().fps, 30);
    page.click_text("60 fps");
    assert!(page.find("Settings saved").is_none() && page.find(UNSAVED).is_some());
}

#[test]
fn leaving_or_quitting_with_unsaved_settings_says_so() {
    let mut page = Page::open(SettingsSection::CaptureVideo);
    page.click_text("Clips");
    assert_eq!(page.app.route, ActiveRoute::Library);
    assert!(page.find(REMINDER).is_none(), "nothing was changed");

    page.app.route = ActiveRoute::Settings;
    page.click_text("30 fps");
    page.click_text("Clips");
    assert!(page.find(REMINDER).is_some());
    page.app.ask_quit = true;
    page.frame(vec![]); // A dialog is measured before it shows.
    assert!(page.find("aren't saved and will be lost").is_some());
    page.app.ask_quit = false;

    page.app.route = ActiveRoute::Settings;
    page.click_text("Save Settings");
    assert!(page.find(REMINDER).is_none());
    page.app.ask_quit = true;
    page.frame(vec![]); // A dialog is measured before it shows.
    assert!(page.find("aren't saved and will be lost").is_none());
}

#[test]
fn the_storage_dialog_and_the_folder_picker_save_only_their_own_setting() {
    let mut page = Page::open(SettingsSection::Storage);
    page.app.config.bookmark_hotkey = "F8".into(); // Clashes, so the page wouldn't save it.
    page.app.show_storage_modal = true;
    page.app.config.storage_cap_gb = Some(77);
    page.click_text("Done");
    assert!(!page.app.show_storage_modal);
    assert_eq!((page.saved().storage_cap_gb, page.saved().bookmark_hotkey.as_str()), (Some(77), "F10"));

    let folder = page.app.config.clips_dir.join("other");
    std::fs::create_dir_all(&folder).unwrap();
    let picked = folder.clone();
    page.app.folder_picker_hook = Some(Box::new(move |_| Ok(Some(picked.clone()))));
    page.click_text("Browse");
    assert_eq!((page.saved().clips_dir, page.saved().bookmark_hotkey), (folder, "F10".into()));
    assert!(page.app.has_unsaved_settings(), "the hotkey still waits");
}

#[test]
fn a_hotkey_is_set_by_pressing_it() {
    let mut page = Page::open(SettingsSection::Hotkeys);
    let row = page.find("Add Bookmark").unwrap();
    page.press(Key::F6, Modifiers::NONE);
    assert_eq!(page.app.config.bookmark_hotkey, "F10", "no field has the keyboard");

    page.click(Pos2::new(1200.0, row.y));
    page.press(Key::F6, Modifiers::NONE);
    assert_eq!(page.app.config.bookmark_hotkey, "F6");
    page.press(Key::F9, Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(page.app.config.bookmark_hotkey, "Ctrl+Shift+F9");
    page.press(Key::B, Modifiers::ALT);
    assert_eq!(page.app.config.bookmark_hotkey, "Alt+B");
    page.press(Key::Backspace, Modifiers::NONE);
    assert_eq!(page.app.config.bookmark_hotkey, "Alt+", "the cursor is at the end");
    page.press(Key::B, Modifiers::ALT);
    page.press(Key::A, Modifiers::CTRL);
    page.press(Key::F, Modifiers::NONE);
    page.press(Key::Tab, Modifiers::NONE);
    assert_eq!(page.app.config.bookmark_hotkey, "Alt+B", "these mean something else in a field");
    assert_eq!(page.app.config.clip_hotkey, "F8");
}

#[test]
fn the_app_stays_dark_when_windows_is_light() {
    let mut page = Page::open(SettingsSection::Hotkeys);
    let input = RawInput { screen_rect: Some(screen()), system_theme: Some(Theme::Light), ..Default::default() };
    let app = &mut page.app;
    let _ = page.ctx.run(input, |c| app.render_ui(c));
    let visuals = page.ctx.style().visuals.clone();
    assert!(visuals.dark_mode);
    assert_eq!(visuals.extreme_bg_color, BG_CONTROL);
}

#[test]
fn the_recorder_can_be_started_while_it_is_offline() {
    let mut page = Page::open(SettingsSection::CaptureVideo);
    page.app.route = ActiveRoute::Library;
    page.click_text("Recorder is offline");
    page.click_text("Start Recorder");
    assert!(!page.ctx.memory(|m| m.any_popup_open()));

    page.app.ipc = metal_ui::ipc_client::BackgroundDaemonClient::pretending(Default::default());
    page.app.clips = vec![Default::default()];
    page.ctx.memory_mut(|m| m.open_popup(egui::Id::new("capture_menu")));
    assert!(page.find("DISPLAYS").is_some());
    assert!(page.find("Start Recorder").is_none(), "it's running");
}

#[test]
fn the_sort_menu_of_a_single_clip_stays_in_the_window() {
    let mut page = Page::open(SettingsSection::CaptureVideo);
    page.app.route = ActiveRoute::Library;
    page.app.clips = vec![Default::default()];
    page.frame(vec![]);
    page.ctx.memory_mut(|m| m.open_popup(egui::Id::new(SORT_MENU)));
    page.frame(vec![]);
    let last = page.find("By game").expect("the last choice is cut off");
    assert!(last.y < 720.0, "{last:?}");
}

fn wheel(page: &mut Page, by: f32) {
    let (unit, modifiers) = (egui::MouseWheelUnit::Point, Modifiers::NONE);
    let delta = egui::vec2(0.0, by);
    page.frame(vec![Event::PointerMoved(screen().center()), Event::MouseWheel { unit, delta, modifiers }]);
}

/// Scrolls down until `text` is in the middle half of the window.
fn scroll_to(page: &mut Page, text: &str) -> Pos2 {
    for _ in 0..400 {
        let at = page.find(text);
        match at.filter(|at| (180.0..540.0).contains(&at.y)) {
            // Scrolling goes on for a few frames.
            Some(_) if page.find(text) == at => return at.unwrap(),
            Some(_) => {}
            None => wheel(page, -40.0),
        }
    }
    panic!("{text} isn't on the page");
}

#[test]
fn the_sounds_can_be_picked_turned_down_and_turned_off_one_by_one() {
    static PLAYED: Mutex<Vec<(SoundSettings, Sound)>> = Mutex::new(Vec::new());
    let mut page = Page::open(SettingsSection::AudioTracks);
    page.app.jobs.desktop.play = |settings, sound| PLAYED.lock().unwrap().push((settings.clone(), sound));
    let played = || std::mem::take(&mut *PLAYED.lock().unwrap());
    let with = |style, volume, off: &[Sound]| SoundSettings { style, volume, off: off.to_vec() };

    scroll_to(&mut page, "Arcade");
    for (name, style) in [("Arcade", SoundStyle::Arcade), ("Soft", SoundStyle::Soft)] {
        page.click_text(name);
        assert_eq!(page.app.config.sounds.style, style);
        assert_eq!(played(), [(with(style, 85, &[]), Sound::Saved)]);
    }

    // From the right: how loud, the full button, the slider, the mute button.
    let percent = page.find("85%").expect("no volume");
    let at = |left: f32| percent - egui::vec2(left, 0.0);
    page.click(at(48.0));
    assert_eq!((page.app.config.sounds.volume, played().len()), (100, 1));
    let button = |pos, pressed| {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        Event::PointerButton { pos, button, pressed, modifiers }
    };
    page.frame(vec![Event::PointerMoved(at(90.0))]);
    page.frame(vec![button(at(90.0), true)]);
    page.frame(vec![Event::PointerMoved(at(190.0))]);
    assert_eq!(played(), [], "not while it's dragged");
    page.frame(vec![button(at(190.0), false)]);
    let volume = page.app.config.sounds.volume;
    assert!((5..60).contains(&volume), "{volume}");
    assert_eq!(played(), [(with(SoundStyle::Soft, volume, &[]), Sound::Saved)]);
    // A click on the slider.
    page.click(at(110.0));
    assert!(page.app.config.sounds.volume > volume);
    assert_eq!(played().len(), 1);
    page.click(at(276.0));
    assert_eq!((page.app.config.sounds.volume, played().len()), (0, 0));
    page.click(at(48.0));
    played();

    // Only one of them on.
    page.click_text("Turn All Off");
    assert_eq!(page.app.config.sounds.off.len(), 20);
    let row = scroll_to(&mut page, "Bookmark Added");
    let right = page.find("Turn All Off").unwrap().x;
    let switch = egui::pos2(right + 20.0, row.y);
    page.click(switch);
    let off = page.app.config.sounds.off.clone();
    assert!(off.len() == 19 && !off.contains(&Sound::Bookmark), "{off:?}");
    let all = with(SoundStyle::Soft, 100, &[]);
    assert_eq!(played(), [(all.clone(), Sound::Bookmark)]);
    page.click(switch);
    assert_eq!((page.app.config.sounds.off.len(), played().len()), (20, 0));
    // One that's off can still be listened to here.
    page.click(switch - egui::vec2(42.0, 0.0));
    assert_eq!(played(), [(all, Sound::Bookmark)]);
    assert_eq!(page.app.config.sounds.off.len(), 20);
    page.click(switch);
    played();

    page.click_text("Save Settings");
    assert_eq!(page.saved().sounds, with(SoundStyle::Soft, 100, &off));
    assert_eq!(played(), [(with(SoundStyle::Soft, 100, &off), Sound::SettingsSaved)]);
    for _ in 0..200 {
        wheel(&mut page, 40.0);
    }
    scroll_to(&mut page, "Arcade");
    page.click_text("Off");
    assert!(page.find("Turn All Off").is_none() && page.find("85%").is_none());
}

#[test]
fn the_sharing_page_says_what_is_posted_to_discord() {
    use metal_core::models::{CaptureStatus, DriveActivity, PostStatus};
    use metal_core::share::ShareService;
    let mut page = Page::open(SettingsSection::Share);
    page.app.config.share.service = ShareService::Discord;
    assert!(!page.app.config.share.discord_new_clips, "off by default");
    scroll_to(&mut page, "Post New Clips by Themselves");
    assert!(page.find("The recorder isn't running").is_none(), "nothing to say while it's off");

    page.app.config.share.discord_new_clips = true;
    scroll_to(&mut page, "nothing is posted now");
    let discord = PostStatus {
        activity: DriveActivity::Waiting { why: "until VALORANT closes".into() },
        left: 2,
        problem: Some("Couldn't find discord.com.".into()),
    };
    let status = CaptureStatus { discord, ..CaptureStatus::default() };
    page.app.ipc = metal_ui::ipc_client::BackgroundDaemonClient::pretending(status);
    scroll_to(&mut page, "Waiting until VALORANT closes.");
    scroll_to(&mut page, "2 clips still to post.");
    scroll_to(&mut page, "Last problem: Couldn't find discord.com.");
    page.click_text("Save Settings");
    assert!(page.saved().share.posts_new_clips());
}
