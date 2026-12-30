//! Marked moments on the timeline, in the list and in full screen.

use egui::{Event, FullOutput, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, Shape};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, SessionEvent};
use metal_core::moments::MomentKind;
use metal_core::traits::LibraryStore;
use metal_ui::app::MetalApp;
use metal_ui::theme::apply_theme;
use metal_ui::views::details::ClipEdit;
use metal_ui::views::viewer::ViewerState;
use std::sync::atomic::Ordering;
use tempfile::{tempdir, TempDir};

const MATCH_SECS: f64 = 2400.0;

struct Rig {
    app: MetalApp,
    ctx: egui::Context,
    dir: TempDir,
    time: f64,
}

fn event(secs: f64, kind: &str, label: &str) -> SessionEvent {
    let source = if kind == "bookmark" { "hotkey" } else { "valorant" };
    SessionEvent { at_ms: (secs * 1000.0) as u64, kind: kind.into(), source: source.into(), label: label.into() }
}

impl Rig {
    /// A whole match with these moments, which isn't a real video.
    fn new(events: Vec<SessionEvent>) -> Self {
        let dir = tempdir().unwrap();
        let file_path = dir.path().join("match.mp4");
        std::fs::write(&file_path, b"not a video").unwrap();
        let clip = ClipMetadata {
            id: "match".into(),
            title: "match".into(),
            game: "VALORANT".into(),
            duration_secs: MATCH_SECS,
            width: 1920,
            height: 1080,
            fps: 60,
            file_path,
            is_full_recording: true,
            events,
            ..ClipMetadata::default()
        };
        FsLibraryStore::new(dir.path().into()).save_sidecar(&clip).unwrap();
        let mut rig = Self { app: Self::start(&dir), ctx: egui::Context::default(), dir, time: 0.0 };
        apply_theme(&rig.ctx);
        rig.open();
        rig
    }

    fn start(dir: &TempDir) -> MetalApp {
        let app = MetalApp::new(Some(dir.path().into()));
        app.mixer.quiet.store(true, Ordering::Relaxed);
        app
    }

    fn open(&mut self) {
        self.app.open_clip_viewer("match");
        self.vs().playing = false;
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// As after quitting: only what's on disk is left.
    fn restart(&mut self) {
        self.app = Self::start(&self.dir);
        self.ctx = egui::Context::default();
        apply_theme(&self.ctx);
        self.open();
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.time += 0.1;
        let modifiers = events.iter().find_map(|e| match e {
            Event::Key { modifiers, .. } | Event::MouseWheel { modifiers, .. } => Some(*modifiers),
            _ => None,
        });
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0))),
            time: Some(self.time),
            modifiers: modifiers.unwrap_or_default(),
            events,
            ..Default::default()
        };
        self.ctx.run(input, |c| self.app.render_ui(c))
    }

    fn vs(&mut self) -> &mut ViewerState {
        self.app.viewer.as_mut().unwrap()
    }

    fn press(&mut self, key: Key) {
        let modifiers = Modifiers::NONE;
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
    }

    fn click(&mut self, at: Pos2, button: PointerButton) {
        let modifiers = Modifiers::NONE;
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![Event::PointerButton { pos: at, button, pressed: true, modifiers }]);
        self.frame(vec![Event::PointerButton { pos: at, button, pressed: false, modifiers }]);
        self.frame(vec![]);
    }

    /// Every text on screen, and its middle.
    fn texts(&mut self) -> Vec<(String, Pos2)> {
        fn add(shape: &Shape, found: &mut Vec<(String, Pos2)>) {
            match shape {
                Shape::Text(t) => {
                    found.push((t.galley.text().to_owned(), t.visual_bounding_rect().center()));
                }
                Shape::Vec(all) => all.iter().for_each(|s| add(s, found)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        self.frame(vec![]).shapes.iter().for_each(|s| add(&s.shape, &mut found));
        found
    }

    fn place_of(&mut self, text: &str) -> Pos2 {
        let texts = self.texts();
        let found = texts.iter().find(|(t, _)| t == text);
        found.unwrap_or_else(|| panic!("no {text:?} in {texts:?}")).1
    }

    /// The badge with `text` on it, which is left of the column.
    fn badge(&mut self, text: &str) -> Pos2 {
        let texts = self.texts();
        let found = texts.iter().find(|(t, at)| t == text && at.x < 950.0 && at.y > 500.0);
        found.unwrap_or_else(|| panic!("no badge {text:?} in {texts:?}")).1
    }

    fn click_text(&mut self, text: &str) {
        let at = self.place_of(text);
        self.click(at, PointerButton::Primary);
    }

    fn saved(&self) -> Vec<SessionEvent> {
        FsLibraryStore::saved_details(&self.dir.path().join("match.mp4")).unwrap().events
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
        self.press(Key::Enter);
    }
}

#[test]
fn an_added_bookmark_is_still_there_after_a_restart() {
    let mut rig = Rig::new(vec![event(60.0, "kill", "Kill")]);
    rig.vs().playhead_secs = 53.0;
    rig.click_text("Add bookmark");
    let saved = rig.saved();
    assert_eq!(saved.iter().map(|e| (e.at_ms, e.kind.as_str())).collect::<Vec<_>>(), [(53_000, "bookmark"), (60_000, "kill")]);
    assert_eq!((saved[0].source.as_str(), saved[0].label.as_str()), ("app", ""));

    // Once is enough.
    rig.press(Key::B);
    assert_eq!(rig.saved().len(), 2);
    rig.vs().playhead_secs = 90.0;
    rig.press(Key::B);
    assert_eq!(rig.saved().len(), 3);

    rig.restart();
    rig.place_of("0:53   Bookmark");
    rig.place_of("1:30   Bookmark");

    // Named, renamed to nothing, and deleted, with a right-click in the list.
    let row = rig.place_of("0:53   Bookmark");
    rig.click(row, PointerButton::Secondary);
    rig.click_text("Rename");
    rig.type_text("Nice wall");
    assert_eq!(rig.saved()[0].label, "Nice wall");
    rig.restart();
    let row = rig.place_of("0:53   Nice wall");
    rig.click(row, PointerButton::Secondary);
    rig.click_text("Delete");
    assert_eq!(rig.saved().iter().map(|e| e.at_ms).collect::<Vec<_>>(), [60_000, 90_000]);
    rig.restart();
    assert!(!rig.texts().iter().any(|(t, _)| t.contains("Nice wall")));
}

#[test]
fn one_click_on_the_timeline_jumps_and_a_right_click_makes_a_clip() {
    let mut rig = Rig::new(vec![event(600.4, "kill", "Triple Kill"), event(1500.0, "kill", "Double Kill")]);
    let three = rig.badge("3K");
    rig.frame(vec![Event::PointerMoved(three)]);
    let label = rig.texts();
    assert!(label.iter().any(|(t, at)| t == "10:00" && at.y < three.y), "the time is above it: {label:?}");
    rig.click(three, PointerButton::Primary);
    assert!((rig.vs().playhead_secs - 600.4).abs() < 0.001, "exactly there, not where the mouse is");
    assert_eq!(rig.vs().range(), (0.0, MATCH_SECS), "a click only jumps");

    let two = rig.badge("2K");
    rig.click(two, PointerButton::Secondary);
    assert!(!rig.texts().iter().any(|(t, _)| t == "Rename" || t == "Delete"), "a kill can't be changed");
    rig.click_text("Make a clip around this");
    assert_eq!(rig.vs().range(), (1480.0, 1510.0));

    // The list calls them what the game does, and jumps too.
    rig.click_text("10:00   Triple Kill");
    assert!((rig.vs().playhead_secs - 600.4).abs() < 0.001);
}

#[test]
fn moments_that_overlap_are_one_badge_until_zoomed_in() {
    let mut rig = Rig::new(vec![
        event(1200.0, "kill", "Kill"),
        event(1206.0, "kill", "Double Kill"),
        event(1212.0, "kill", "Triple Kill"),
    ]);
    let group = rig.badge("3");
    assert!(!rig.texts().iter().any(|(t, at)| t == "3K" && at.x < 950.0));
    // A click lists them.
    rig.click(group, PointerButton::Primary);
    rig.click_text("20:06   2K");
    assert_eq!(rig.vs().playhead_secs, 1206.0);

    let zoom = |delta: f32| Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: egui::vec2(0.0, delta),
        modifiers: Modifiers::COMMAND,
    };
    for _ in 0..30 {
        if rig.vs().editor.view.is_none_or(|(_, secs)| secs > 200.0) {
            rig.frame(vec![Event::PointerMoved(group), zoom(30.0)]);
        }
    }
    let (start, secs) = rig.vs().editor.view.expect("zoomed in");
    assert!(secs <= 200.0 && start < 1200.0 && start + secs > 1212.0, "around the mouse: {start} {secs}");
    let (two, three) = (rig.badge("2K"), rig.badge("3K"));
    assert!(three.x - two.x >= 20.0);
    rig.click(three, PointerButton::Primary);
    assert_eq!(rig.vs().playhead_secs, 1212.0);

    // The trim's ends are out of view, so nothing near the edges can grab them.
    assert_eq!(rig.vs().range(), (0.0, MATCH_SECS));
    let (left, y) = (rig.vs().editor.view.unwrap().0, three.y);
    let mut drag = |x: f32, pressed: Option<bool>| {
        let pos = Pos2::new(x, y + 12.0);
        let modifiers = Modifiers::NONE;
        rig.frame(vec![match pressed {
            Some(pressed) => Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers },
            None => Event::PointerMoved(pos),
        }]);
    };
    drag(80.0, None);
    drag(80.0, Some(true));
    drag(200.0, None);
    drag(300.0, None);
    drag(300.0, Some(false));
    assert_eq!(rig.vs().range(), (0.0, MATCH_SECS));
    assert!(rig.vs().playhead_secs > left, "it moved the playhead instead");
}

#[test]
fn the_filter_picks_the_kinds_shown() {
    let mut rig = Rig::new(vec![
        event(300.0, "bookmark", ""),
        event(900.0, "kill", "Double Kill"),
        event(1500.0, "kill", "Ace"),
    ]);
    rig.click_text("All moments");
    rig.click_text("Bookmarks  (1)");
    rig.click_text("2K  (1)");
    assert_eq!(rig.vs().moments.hidden, [MomentKind::Bookmark, MomentKind::Multi(2)]);
    rig.place_of("1 of 3 kinds");
    let texts = rig.texts();
    assert!(texts.iter().any(|(t, _)| t == "25:00   Ace"));
    assert!(!texts.iter().any(|(t, _)| t == "15:00   Double Kill" || t == "5:00   Bookmark"));

    // A new bookmark is never hidden.
    rig.press(Key::Escape);
    rig.vs().playhead_secs = 60.0;
    rig.ctx.memory_mut(|m| m.close_popup());
    rig.press(Key::B);
    rig.place_of("1:00   Bookmark");
    assert_eq!(rig.saved().len(), 4, "hiding deletes nothing");
}

#[test]
fn full_screen_has_the_same_badges() {
    let mut rig = Rig::new(vec![event(600.0, "kill", "Triple Kill"), event(1800.0, "bookmark", "")]);
    rig.press(Key::F);
    rig.frame(vec![Event::PointerMoved(Pos2::new(640.0, 300.0))]);
    rig.frame(vec![]);
    rig.frame(vec![]);
    let texts = rig.texts();
    let three = texts.iter().find(|(t, _)| t == "3K").expect("on the seek bar").1;
    rig.click(three, PointerButton::Primary);
    assert_eq!(rig.vs().playhead_secs, 600.0);
    // An open menu keeps the controls on screen.
    rig.click(three, PointerButton::Secondary);
    for _ in 0..40 {
        rig.frame(vec![]);
    }
    rig.click_text("Make a clip around this");
    assert_eq!(rig.vs().range(), (580.0, 610.0));
}

#[test]
fn a_split_clip_marks_the_right_moment() {
    let mut rig = Rig::new(vec![event(1000.0, "kill", "Kill")]);
    let clip = rig.app.clips[0].clone();
    rig.vs().start_editing(&clip);
    rig.vs().playhead_secs = 400.0;
    rig.vs().split(&clip);
    rig.vs().editor.selected = 0;
    rig.vs().delete_selected();
    // What's left starts at 400 seconds.
    rig.vs().playhead_secs = 100.0;
    rig.frame(vec![]);
    rig.press(Key::B);
    assert_eq!(rig.saved().iter().map(|e| e.at_ms).collect::<Vec<_>>(), [500_000, 1_000_000]);
    rig.place_of("1:40   Bookmark");
}

#[test]
fn a_change_is_saved_to_what_the_file_says_now() {
    let mut rig = Rig::new(vec![]);
    // The recorder or a sync wrote something in the meantime.
    let video = rig.dir.path().join("match.mp4");
    rig.app.store.update_clip(&video, |c| c.events.push(event(5.0, "kill", "Kill"))).unwrap();
    assert!(rig.app.edit_clip("match", ClipEdit::AddBookmark(9000)));
    assert_eq!(rig.saved().iter().map(|e| e.at_ms).collect::<Vec<_>>(), [5000, 9000]);
}
