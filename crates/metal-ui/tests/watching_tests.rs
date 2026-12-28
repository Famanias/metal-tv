//! The keys for watching a clip, full screen, going from clip to clip, and playing in the library.

use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportCommand, ViewportId};
use metal_core::edit::{BlurBox, BlurStyle, EditList, Segment};
use metal_core::library::{FsLibraryStore, SCREENSHOTS_DIR};
use metal_core::models::ClipMetadata;
use metal_core::traits::LibraryStore;
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::playback::{SilentLoop, Source, Timeline};
use metal_ui::qa_seed::seed_qa_clips;
use metal_ui::save_frame::save_frame;
use metal_ui::startup::MIN_SIZE;
use metal_ui::theme::apply_theme;
use metal_ui::views::details::ClipEdit;
use metal_ui::views::full_screen::{FIRST_CLIP, LAST_CLIP};
use metal_ui::views::shortcuts::SHORTCUTS;
use metal_ui::views::viewer::ViewerState;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};

struct Rig {
    app: MetalApp,
    ctx: egui::Context,
    dir: TempDir,
    time: f64,
    size: [f32; 2],
    focused: bool,
}

impl Rig {
    fn new(dir: TempDir) -> Self {
        let app = MetalApp::new(Some(dir.path().into()));
        app.mixer.quiet.store(true, Ordering::Relaxed);
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        Self { app, ctx, dir, time: 0.0, size: [1280.0, 760.0], focused: true }
    }

    /// The made-up clips, with the first one open and paused.
    fn watching() -> Self {
        let dir = tempdir().unwrap();
        seed_qa_clips(dir.path()).unwrap();
        let mut rig = Self::new(dir);
        rig.open(0);
        rig
    }

    fn open(&mut self, i: usize) {
        let id = self.app.clips[i].id.clone();
        self.app.open_clip_viewer(&id);
        self.vs().playing = false;
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn vs(&mut self) -> &mut ViewerState {
        self.app.viewer.as_mut().unwrap()
    }

    fn after(&mut self, secs: f64, events: Vec<Event>) -> FullOutput {
        self.time += secs;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size.into())),
            time: Some(self.time),
            focused: self.focused,
            events,
            ..Default::default()
        };
        self.ctx.run(input, |ctx| self.app.render_ui(ctx))
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.after(1.0 / 60.0, events)
    }

    fn press(&mut self, key: Key) -> FullOutput {
        let event = |pressed| {
            Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
        };
        let out = self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
        out
    }

    fn click(&mut self, pos: Pos2) -> FullOutput {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)])
    }

    fn open_id(&self) -> &str {
        match &self.app.route {
            ActiveRoute::Viewer(id) => id,
            other => panic!("no clip is open: {other:?}"),
        }
    }
}

fn texts(out: &FullOutput) -> Vec<String> {
    let of = |shape: &egui::Shape| match shape {
        egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
        _ => None,
    };
    out.shapes.iter().filter_map(|s| of(&s.shape)).collect()
}

fn full_screen_commands(out: &FullOutput) -> Vec<bool> {
    let commands = &out.viewport_output[&ViewportId::ROOT].commands;
    commands.iter().filter_map(|c| match c { ViewportCommand::Fullscreen(on) => Some(*on), _ => None }).collect()
}

const VIDEO: Pos2 = Pos2::new(488.0, 300.0);

#[test]
fn keys_play_skip_and_step() {
    let mut rig = Rig::watching();
    rig.press(Key::Space);
    assert!(rig.vs().playing);
    // Held down, it's still one press.
    let space = Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    rig.frame(vec![space.clone()]);
    rig.frame(vec![space.clone()]);
    rig.frame(vec![space]);
    assert!(!rig.vs().playing);
    rig.frame(vec![]);

    rig.vs().playhead_secs = 7.0;
    rig.press(Key::ArrowLeft);
    assert_eq!(rig.vs().playhead_secs, 2.0);
    rig.press(Key::ArrowLeft);
    assert_eq!(rig.vs().playhead_secs, 0.0, "not before the start");
    rig.press(Key::ArrowRight);
    assert_eq!(rig.vs().playhead_secs, 5.0);
    rig.vs().playhead_secs = 119.0;
    rig.press(Key::ArrowRight);
    assert_eq!(rig.vs().playhead_secs, 120.0, "not past the end");

    rig.vs().playhead_secs = 10.0;
    rig.vs().playing = true;
    rig.press(Key::Period);
    assert!(!rig.vs().playing, "stepping pauses");
    assert!((rig.vs().playhead_secs - 10.0 - 1.0 / 60.0).abs() < 1e-6);
    rig.press(Key::Comma);
    assert!((rig.vs().playhead_secs - 10.0).abs() < 1e-6);
}

#[test]
fn i_and_o_set_the_trim_like_its_handles() {
    let mut rig = Rig::watching();
    rig.vs().playhead_secs = 30.0;
    rig.press(Key::I);
    rig.vs().playing = true;
    rig.vs().playhead_secs = 40.0;
    rig.press(Key::O);
    rig.vs().playing = false;
    assert_eq!(rig.vs().range(), (30.0, 40.0));
    // Never closer than the handles can get.
    rig.vs().playhead_secs = 50.0;
    rig.press(Key::I);
    assert_eq!(rig.vs().range(), (39.8, 40.0));
    let clip = rig.app.clips[0].clone();
    assert_eq!(EditList::load(&clip.file_path).unwrap().trim, Some((39.8, 40.0)));
    assert!(rig.vs().undo.is_empty(), "the handles aren't undone either");

    // The parts of a split clip have no such ends.
    rig.vs().start_editing(&clip);
    let parts = rig.vs().edit.clone();
    rig.press(Key::I);
    assert_eq!(rig.vs().edit, parts);
}

#[test]
fn keys_wait_for_fields_buttons_menus_and_dialogs() {
    let mut rig = Rig::watching();
    let note = metal_ui::views::details::note_id(&rig.app.clips[0].id);
    rig.vs().playhead_secs = 30.0;
    rig.ctx.memory_mut(|m| m.request_focus(note));
    rig.frame(vec![]);
    for key in [Key::Space, Key::ArrowRight, Key::I, Key::F, Key::P, Key::PageDown, Key::Questionmark] {
        rig.press(key);
    }
    rig.ctx.memory_mut(|m| m.surrender_focus(note));
    rig.frame(vec![]);

    rig.app.pending_delete = Some(rig.app.clips[0].id.clone());
    rig.frame(vec![]);
    for key in [Key::Space, Key::ArrowRight, Key::I, Key::F, Key::PageDown, Key::F1] {
        rig.press(key);
    }
    let first = rig.app.clips[0].id.clone();
    assert_eq!(rig.open_id(), first);
    assert!(!rig.app.show_shortcuts && !rig.app.full_screen.is_on());
    assert!(!rig.vs().playing);
    assert_eq!((rig.vs().playhead_secs, rig.vs().trim_start_secs), (30.0, 0.0));
    rig.press(Key::Escape);
    assert!(rig.app.pending_delete.is_none());
    rig.frame(vec![]);

    // Space presses the button that has the keyboard, and only that.
    for _ in 0..60 {
        let out = rig.press(Key::Tab).platform_output;
        if out.events.iter().any(|e| e.widget_info().label.as_deref() == Some("Play (Space)")) {
            rig.press(Key::Space);
            assert!(rig.vs().playing, "pressed once, not twice");
            return;
        }
    }
    panic!("the play button can't be reached");
}

#[test]
fn page_keys_go_through_what_the_library_shows() {
    let mut rig = Rig::watching();
    for i in [0, 2, 3] {
        let id = rig.app.clips[i].id.clone();
        rig.app.edit_clip(&id, ClipEdit::Favorite(true));
    }
    let ids: Vec<String> = rig.app.clips.iter().map(|c| c.id.clone()).collect();
    rig.app.filter.favorites_only = true;
    rig.open(0);
    let out = rig.press(Key::PageUp);
    assert_eq!(rig.open_id(), ids[0]);
    assert!(texts(&out).iter().all(|t| t != LAST_CLIP));
    assert!(texts(&rig.frame(vec![])).iter().any(|t| t == FIRST_CLIP));

    // What was changed in the clip that's left is kept.
    rig.vs().playhead_secs = 30.0;
    rig.press(Key::I);
    rig.vs().note_draft = "Good one".into();
    rig.press(Key::PageDown);
    assert_eq!(rig.open_id(), ids[2], "the second isn't a favorite");
    assert!(rig.vs().playing);
    assert_eq!(rig.app.clips[0].note, "Good one");
    assert_eq!(EditList::load(&rig.app.clips[0].file_path).unwrap().trim, Some((30.0, 120.0)));
    assert_eq!(EditList::load(&rig.app.clips[2].file_path).unwrap(), EditList::default());

    // It keeps its place when it no longer fits the filter.
    rig.app.edit_clip(&ids[2], ClipEdit::Favorite(false));
    rig.frame(vec![]);
    rig.press(Key::PageDown);
    assert_eq!(rig.open_id(), ids[3]);
    rig.press(Key::PageDown);
    assert_eq!(rig.open_id(), ids[3]);
    assert!(texts(&rig.frame(vec![])).iter().any(|t| t == LAST_CLIP));
    rig.press(Key::PageUp);
    assert_eq!(rig.open_id(), ids[0]);
}

#[test]
fn going_on_never_leaves_a_picture_of_what_was_just_hidden() {
    let mut rig = Rig::watching();
    let (id, thumb) = (rig.app.clips[0].id.clone(), rig.app.clips[0].thumbnail_path.clone().unwrap());
    let hidden = BlurBox { x: 0.1, y: 0.1, w: 0.5, h: 0.5, style: BlurStyle::Solid };
    rig.vs().blur.open = true;
    rig.vs().change(|edit| edit.blur.push(hidden));
    rig.press(Key::PageDown);
    assert_ne!(rig.open_id(), id);
    assert!(!thumb.exists());
    let clip = rig.app.clips.iter().find(|c| c.id == id).unwrap();
    assert_eq!(EditList::load(&clip.file_path).unwrap().blur, [hidden]);
}

#[test]
fn full_screen_comes_and_goes_without_touching_the_clip() {
    let mut rig = Rig::watching();
    let id = rig.open_id().to_owned();
    assert_eq!(full_screen_commands(&rig.press(Key::F)), [true]);
    assert_eq!(full_screen_commands(&rig.press(Key::Escape)), [false]);
    assert_eq!(rig.open_id(), id, "Esc only leaves full screen");

    // A double-click never plays for a moment.
    rig.click(VIDEO);
    assert!(!rig.vs().playing);
    assert_eq!(full_screen_commands(&rig.click(VIDEO)), [true]);
    rig.after(1.0, vec![]);
    assert!(!rig.vs().playing);
    // A single one does, once no second one came.
    rig.click(VIDEO);
    rig.after(0.4, vec![]);
    assert!(rig.vs().playing && rig.app.full_screen.is_on());
    rig.after(1.0, vec![]);
    rig.click(VIDEO);
    assert_eq!(full_screen_commands(&rig.click(VIDEO)), [false]);

    // Whatever closes the clip also ends it.
    rig.press(Key::F);
    rig.app.route = ActiveRoute::Library;
    assert_eq!(full_screen_commands(&rig.frame(vec![])), [false]);
}

#[test]
fn full_screen_controls_come_with_the_mouse_and_go() {
    let mut rig = Rig::watching();
    for size in [MIN_SIZE, [1280.0, 760.0], [2560.0, 1440.0]] {
        rig.size = size;
        rig.press(Key::F);
        let shown = |out: &FullOutput| texts(out).iter().any(|t| t.contains("2:00.00"));
        rig.after(3.0, vec![]);
        rig.after(0.5, vec![]);
        let out = rig.frame(vec![]);
        assert!(!shown(&out), "{size:?}: {:?}", texts(&out));
        assert_eq!(out.platform_output.cursor_icon, egui::CursorIcon::None);
        rig.frame(vec![Event::PointerMoved(Pos2::new(100.0, 100.0))]);
        rig.frame(vec![Event::PointerMoved(Pos2::new(160.0, 130.0))]);
        let out = rig.after(0.3, vec![]);
        assert_eq!(texts(&out), ["0:00.00 / 2:00.00"], "nothing but the controls");
        // The bar takes the playhead along.
        rig.click(Pos2::new(size[0] * 0.5, size[1] - 14.0 - 36.0 - 16.0));
        assert!((rig.vs().playhead_secs - 60.0).abs() < 0.5, "{size:?}: {}", rig.vs().playhead_secs);
        rig.vs().playhead_secs = 0.0;
        rig.press(Key::F);
    }
}

#[test]
fn the_shortcuts_page_opens_anywhere_and_fits() {
    let mut rig = Rig::watching();
    rig.app.config.clip_hotkey = "Ctrl+F6".into();
    rig.app.config.gif_hotkey.clear();
    for size in [MIN_SIZE, [1280.0, 760.0]] {
        rig.size = size;
        for route in [ActiveRoute::Library, ActiveRoute::Settings] {
            rig.app.route = route;
            rig.press(Key::F1);
            rig.frame(vec![]);
            let out = rig.frame(vec![]);
            let shown = texts(&out);
            let place = |text: &str| {
                let found = out.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect()),
                    _ => None,
                });
                found.unwrap_or_else(|| panic!("no {text}"))
            };
            assert!(place("SHORTCUTS").bottom() < place("WATCHING A CLIP").top());
            for (_, what) in SHORTCUTS.iter().flat_map(|(_, rows)| rows.iter()) {
                assert!(size == MIN_SIZE || shown.iter().any(|t| t == what), "{what} is missing or cut off");
            }
            assert!(size == MIN_SIZE || shown.iter().any(|t| t == "Ctrl+F6"));
            rig.press(Key::Escape);
            assert!(!rig.app.show_shortcuts);
            rig.frame(vec![]);
        }
    }
    rig.app.route = ActiveRoute::Settings;
    rig.app.settings_ui.active_section = metal_ui::views::settings::SettingsSection::Hotkeys;
    let out = rig.frame(vec![]);
    let button = out.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.text() == "All shortcuts" => Some(t.visual_bounding_rect().center()),
        _ => None,
    });
    rig.click(button.expect("the button on the hotkeys page"));
    assert!(rig.app.show_shortcuts);
}

/// The frame number is its brightness, so every picture tells where it's from.
fn video(path: &Path, secs: u32) {
    let source = "color=s=640x360:r=30,format=yuv420p,geq=lum='16+2*mod(N,100)':cb=128:cr=128";
    let status = Command::new(discover_ffmpeg().unwrap().ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", source])
        .args(["-t", &secs.to_string(), "-c:v", "libx264", "-preset", "ultrafast", "-qp", "4", "-g", "30"])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

/// The number of a frame from `video`, modulo 100, by how bright its lower right corner is.
fn number(rgb: [u8; 3]) -> i32 {
    ((f64::from(rgb[0]) * 219.0 / 255.0) / 2.0).round() as i32
}

fn timeline(path: &Path, parts: &[(f64, f64)], boxes: Vec<BlurBox>) -> Timeline {
    let source = Source { size: (640, 360), fps: 30, boxes, ..Source::default() };
    Timeline {
        segments: parts.iter().map(|(start, end)| Segment::new(path, *start, *end)).collect(),
        sources: [(PathBuf::from(path), source)].into(),
        room: (320, 180),
        ..Timeline::default()
    }
}

const CORNER: BlurBox = BlurBox { x: 0.0, y: 0.0, w: 0.5, h: 0.5, style: BlurStyle::Solid };

#[test]
fn a_silent_loop_keeps_cuts_and_hidden_parts_and_starts_over() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("clip.mp4");
    video(&path, 3);
    let parts = timeline(&path, &[(2.0, 2.2), (0.5, 0.7)], vec![CORNER]);
    let playing = SilentLoop::start(discover_ffmpeg().unwrap(), parts, (0.0, 0.4), || ()).unwrap();
    let (mut numbers, started) = (Vec::new(), Instant::now());
    while numbers.len() < 24 {
        assert!(started.elapsed() < Duration::from_secs(30), "{numbers:?}");
        if let Ok(picture) = playing.poll() {
            assert_eq!(picture.size, [320, 180]);
            let at = |x: usize, y: usize| picture.pixels[y * 320 + x];
            assert!(at(40, 40).r() < 6, "the hidden part is covered");
            let p = at(300, 160);
            numbers.push(number([p.r(), p.g(), p.b()]));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let wanted: Vec<i32> = (60..66).chain(15..21).cycle().take(24).collect();
    let close = numbers.iter().zip(&wanted).all(|(got, wanted)| (got - wanted).abs() <= 1);
    assert!(close, "{numbers:?}");
}

#[test]
fn a_saved_picture_is_what_is_on_screen_and_replaces_nothing() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("clip.mp4");
    video(&path, 3);
    let shown = || timeline(&path, &[(1.0, 2.0), (0.0, 0.5)], vec![CORNER]);
    // A quarter into the second part.
    let save = || save_frame(shown(), 1.0 + 7.0 / 30.0, dir.path(), "Hades: II").unwrap();
    let (first, second) = (save(), save());
    assert_ne!(first, second);
    assert_eq!(first.parent().unwrap(), dir.path().join(SCREENSHOTS_DIR));
    assert!(first.file_name().unwrap().to_string_lossy().starts_with("Hades_ II_2"));
    let picture = image::open(first).unwrap().into_rgb8();
    assert_eq!(picture.dimensions(), (640, 360), "as large as the video, not as the window");
    assert!((number(picture.get_pixel(600, 300).0) - 7).abs() <= 1);
    assert!(picture.get_pixel(80, 80).0[0] < 6, "the hidden part is covered");
}

#[test]
fn saving_a_picture_says_where_it_went() {
    use std::sync::Mutex;
    static SHOWN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let mut rig = library_with_a_real_clip();
    rig.app.jobs.desktop.show_file = |path| {
        SHOWN.lock().unwrap().push(path.to_path_buf());
        Ok(())
    };
    rig.open(0);
    rig.press(Key::P);
    let started = Instant::now();
    while rig.app.saved_picture.is_none() {
        assert!(started.elapsed() < Duration::from_secs(30), "{:?}", rig.app.notice);
        std::thread::sleep(Duration::from_millis(20));
        rig.frame(vec![]);
    }
    let file = rig.app.saved_picture.clone().unwrap().0;
    let out = rig.frame(vec![]);
    let at = |text: &str| {
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
    };
    let name = file.file_name().unwrap().to_string_lossy();
    assert!(at(&format!("Picture saved in Screenshots: {name}")).is_some(), "{:?}", texts(&out));
    rig.click(at("Show in folder").unwrap());
    assert_eq!(*SHOWN.lock().unwrap(), [file]);
    assert_eq!(rig.app.clips.len(), 2, "a picture isn't a clip");
}

/// A broken clip as the newest, so the real one is a card.
fn library_with_a_real_clip() -> Rig {
    let dir = tempdir().unwrap();
    let store = FsLibraryStore::new(dir.path().to_path_buf());
    for (i, name) in ["real", "broken"].into_iter().enumerate() {
        let file_path = dir.path().join(format!("{name}.mp4"));
        if name == "real" {
            video(&file_path, 3);
        } else {
            std::fs::write(&file_path, "not a video").unwrap();
        }
        let clip = ClipMetadata {
            id: name.into(),
            title: name.into(),
            game: "Hades".into(),
            created_at: chrono::Utc::now() - chrono::Duration::hours(i as i64),
            duration_secs: 3.0,
            width: 640,
            height: 360,
            fps: 30,
            file_path,
            ..ClipMetadata::default()
        };
        store.save_sidecar(&clip).unwrap();
    }
    Rig::new(dir)
}

#[test]
fn a_card_plays_only_while_the_mouse_rests_on_it() {
    let mut rig = library_with_a_real_clip();
    // Without the big picture, both are cards.
    let newest = ClipMetadata { id: "newest".into(), file_path: rig.dir.path().join("newest.mp4"), ..rig.app.clips[0].clone() };
    rig.app.clips.insert(0, newest);
    rig.frame(vec![]);
    let (real, broken) = (Pos2::new(120.0, 560.0), Pos2::new(420.0, 560.0));
    let plays_within = |rig: &mut Rig, secs: f64| {
        let started = Instant::now();
        while started.elapsed().as_secs_f64() < secs && !rig.app.hover.is_playing() {
            std::thread::sleep(Duration::from_millis(20));
            rig.after(0.02, vec![]);
        }
        rig.app.hover.is_playing()
    };
    rig.frame(vec![Event::PointerMoved(real)]);
    rig.after(0.4, vec![]);
    std::thread::sleep(Duration::from_millis(600));
    rig.frame(vec![]);
    assert!(!rig.app.hover.is_playing(), "too soon");
    assert!(plays_within(&mut rig, 20.0));
    rig.frame(vec![Event::PointerMoved(Pos2::new(1200.0, 20.0))]);
    assert!(!rig.app.hover.is_playing(), "stops at once");

    rig.frame(vec![Event::PointerMoved(broken)]);
    assert!(!plays_within(&mut rig, 2.0), "a broken one keeps its picture");

    rig.frame(vec![Event::PointerMoved(real)]);
    assert!(plays_within(&mut rig, 20.0));
    rig.focused = false;
    rig.frame(vec![]);
    assert!(!plays_within(&mut rig, 1.5), "the window isn't in use");
    rig.focused = true;
    assert!(plays_within(&mut rig, 20.0));
    rig.app.renaming = Some(metal_ui::views::rename_modal::Renaming::new("real".into(), "real".into()));
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert!(!plays_within(&mut rig, 1.5), "a dialog is open");
    rig.app.renaming = None;
    rig.frame(vec![]);

    // Nothing is known about what an unreadable edit hides.
    std::fs::write(EditList::path_for(&rig.dir.path().join("real.mp4")), "broken").unwrap();
    rig.frame(vec![Event::PointerMoved(Pos2::new(1200.0, 20.0))]);
    rig.frame(vec![Event::PointerMoved(real)]);
    assert!(!plays_within(&mut rig, 2.0));
}
