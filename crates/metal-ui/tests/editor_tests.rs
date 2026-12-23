use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use metal_core::edit::{original_is_shareable, BlurBox, BlurStyle, EditList};
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, ClipMetadata, SessionEvent, TrackKind};
use metal_core::traits::LibraryStore;
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ui::app::MetalApp;
use metal_ui::theme::apply_theme;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};

struct Rig {
    app: MetalApp,
    ctx: egui::Context,
    dir: TempDir,
}

fn clip(dir: &Path, name: &str, tracks: Vec<AudioTrack>) {
    let path = dir.join(format!("{name}.mp4"));
    let status = Command::new(discover_ffmpeg().unwrap().ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .args(["testsrc2=s=640x360:r=30", "-t", "10", "-c:v", "libx264", "-preset", "ultrafast"])
        .args(["-pix_fmt", "yuv420p"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let clip = ClipMetadata {
        id: name.into(),
        title: name.into(),
        game: "VALORANT".into(),
        duration_secs: 10.0,
        width: 640,
        height: 360,
        fps: 30,
        file_path: path,
        tracks,
        events: vec![SessionEvent {
            at_ms: 4000,
            kind: "bookmark".into(),
            source: "hotkey".into(),
            label: String::new(),
        }],
        ..ClipMetadata::default()
    };
    FsLibraryStore::new(dir.to_path_buf()).save_sidecar(&clip).unwrap();
}

impl Rig {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        clip(dir.path(), "main", vec![]);
        clip(dir.path(), "other", vec![AudioTrack::new(TrackKind::Mic, 0)]);
        let mut rig = Self { app: MetalApp::new(Some(dir.path().into())), ctx: egui::Context::default(), dir };
        rig.app.mixer.quiet.store(true, Ordering::Relaxed);
        apply_theme(&rig.ctx);
        rig.open();
        rig
    }

    fn open(&mut self) {
        self.app.open_clip_viewer("main");
        self.app.viewer.as_mut().unwrap().playing = false;
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn frame(&mut self, events: Vec<Event>) {
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0)));
        let modifiers = match events.first() {
            Some(Event::Key { modifiers, .. }) => *modifiers,
            _ => Modifiers::NONE,
        };
        let input = RawInput { screen_rect, events, modifiers, ..Default::default() };
        let _ = self.ctx.run(input, |c| self.app.render_ui(c));
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        let event = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        self.frame(vec![event]);
        self.frame(vec![]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        let button = |pos, pressed| {
            let button = PointerButton::Primary;
            Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
        };
        self.frame(vec![Event::PointerMoved(from)]);
        self.frame(vec![button(from, true)]);
        self.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
        self.frame(vec![Event::PointerMoved(to)]);
        self.frame(vec![button(to, false)]);
        self.frame(vec![]);
    }

    fn vs(&mut self) -> &mut metal_ui::views::viewer::ViewerState {
        self.app.viewer.as_mut().unwrap()
    }

    fn main(&self) -> ClipMetadata {
        self.app.clips.iter().find(|c| c.id == "main").unwrap().clone()
    }

    fn saved(&self) -> EditList {
        EditList::load(&self.dir.path().join("main.mp4")).unwrap()
    }
}

#[test]
fn cutting_reordering_and_undoing_are_saved_beside_the_clip() {
    let mut rig = Rig::new();
    let (main, other) = (rig.main(), rig.dir.path().join("other.mp4"));
    let original = std::fs::read(&main.file_path).unwrap();
    rig.vs().start_editing(&main);
    rig.frame(vec![]);
    assert_eq!(rig.saved(), EditList::default(), "opening the editor isn't an edit");

    rig.vs().playhead_secs = 4.0;
    rig.press(Key::S, Modifiers::NONE);
    let cut = |s: &EditList| s.segments.iter().map(|s| (s.start, s.end)).collect::<Vec<_>>();
    assert_eq!(cut(&rig.saved()), [(0.0, 4.0), (4.0, 10.0)]);

    rig.vs().move_selected(-1);
    rig.frame(vec![]);
    assert_eq!(cut(&rig.saved()), [(4.0, 10.0), (0.0, 4.0)]);
    let markers = rig.vs().markers(&main).iter().map(|m| m.0).collect::<Vec<_>>();
    assert_eq!(markers, [0.0, 10.0], "a bookmark on the cut shows on both sides");

    rig.press(Key::Delete, Modifiers::NONE);
    assert_eq!(cut(&rig.saved()), [(0.0, 4.0)]);
    rig.press(Key::Z, Modifiers::COMMAND);
    rig.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(cut(&rig.saved()), [(0.0, 4.0), (4.0, 10.0)]);

    // A joined clip's microphone gets a volume, and the parts come back after reopening.
    let added = rig.app.clips.iter().find(|c| c.id == "other").unwrap().clone();
    rig.vs().add_clip(&main, &added);
    rig.frame(vec![]);
    rig.open();
    let vs = rig.vs();
    assert!(vs.is_editing());
    assert!(vs.edit.segments.iter().any(|s| s.source == other));
    assert_eq!(vs.tracks.iter().map(|t| t.kind).collect::<Vec<_>>(), [TrackKind::Mic]);
    assert_eq!(vs.trimmed_duration(), 20.0);

    rig.vs().stop_editing(&main);
    rig.frame(vec![]);
    assert_eq!(rig.saved(), EditList::default());
    rig.vs().clip_around(&main, 4.0);
    assert_eq!(rig.vs().range(), (0.0, 10.0));
    assert_eq!(std::fs::read(&main.file_path).unwrap(), original, "the clip is never changed");
}

#[test]
fn a_box_drawn_on_the_picture_stops_the_original_from_being_shared() {
    let mut rig = Rig::new();
    let main = rig.main();
    assert_eq!(rig.app.shareable_file(&main), Some(main.file_path.clone()));

    rig.vs().blur.open = true;
    rig.vs().blur.style = BlurStyle::Solid;
    rig.frame(vec![]);
    // With no sound the video is 645x363 at (318, 141).
    let at = |x: f32, y: f32| Pos2::new(318.0 + x * 645.0, 141.0 + y * 363.0);
    rig.drag(at(0.1, 0.5), at(0.3, 0.7));
    let boxes = rig.saved().blur;
    assert_eq!(boxes.len(), 1);
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    let b = boxes[0];
    assert!(near(b.x, 0.1) && near(b.y, 0.5) && near(b.w, 0.2) && near(b.h, 0.2), "{b:?}");
    assert_eq!(b.style, BlurStyle::Solid);
    assert!(!original_is_shareable(&main.file_path));
    assert_eq!(rig.app.shareable_file(&main), None, "nothing safe to share yet");

    // Move it, then resize it by its corner.
    rig.drag(at(0.2, 0.6), at(0.4, 0.6));
    assert!(near(rig.saved().blur[0].x, 0.3));
    rig.drag(at(0.5, 0.7), at(0.6, 0.9));
    let b = rig.saved().blur[0];
    assert!(near(b.x, 0.3) && near(b.w, 0.3) && near(b.h, 0.4), "{b:?}");

    // An export may be shared, until what's hidden changes.
    rig.vs().trim_end_secs = 1.0;
    rig.app.export_current_clip(metal_ui::jobs::Then::Keep);
    let started = Instant::now();
    while rig.app.jobs.busy() {
        assert!(started.elapsed().as_secs() < 60, "export never finished");
        std::thread::sleep(Duration::from_millis(50));
        rig.frame(vec![]);
    }
    // It may have finished after the last frame looked.
    rig.frame(vec![]);
    let exported = rig.app.shareable_file(&main).expect("the export is safe to share");
    assert!(exported.exists() && exported != main.file_path);
    rig.press(Key::Delete, Modifiers::NONE);
    assert!(rig.saved().blur.is_empty());
    rig.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(rig.app.shareable_file(&main), None);

    // An edit that can't be read is treated as hiding something, and isn't overwritten.
    std::fs::write(EditList::path_for(&main.file_path), "{").unwrap();
    rig.open();
    assert_eq!(rig.app.shareable_file(&main), None);
    assert!(!original_is_shareable(&main.file_path));
}

#[test]
fn changing_the_speed_keeps_the_moment_and_whether_it_plays() {
    let mut rig = Rig::new();
    let start = Instant::now();
    let play_until = |rig: &mut Rig, at: f64| {
        let mut before = rig.vs().playhead_secs;
        while rig.vs().playhead_secs < at {
            rig.frame(vec![]);
            let now = rig.vs().playhead_secs;
            assert!(now >= before, "jumped back from {before} to {now}");
            before = now;
            assert!(start.elapsed() < Duration::from_secs(40), "playback stands still");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    rig.vs().playing = true;
    play_until(&mut rig, 1.0);
    for speed in [2.0, 0.25, 1.5] {
        rig.vs().speed = speed;
        rig.frame(vec![]);
        assert!(rig.app.player.as_ref().unwrap().playing().is_some_and(|p| p.2 == speed));
        let on = rig.vs().playhead_secs + 0.2;
        play_until(&mut rig, on);
        assert!(rig.vs().playing);
    }

    rig.app.player.as_mut().unwrap().stop_playback();
    rig.vs().playing = false;
    let at = rig.vs().playhead_secs;
    rig.vs().speed = 0.5;
    rig.frame(vec![]);
    assert!(rig.app.player.as_ref().unwrap().playing().is_none());
    assert_eq!(rig.vs().playhead_secs, at);

    // Without looping it stops at the end, and Play starts over.
    rig.vs().looping = false;
    rig.vs().speed = 2.0;
    rig.vs().playhead_secs = 9.0;
    rig.vs().playing = true;
    while rig.vs().playing {
        rig.frame(vec![]);
        assert!(start.elapsed() < Duration::from_secs(40), "it doesn't end");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(rig.vs().playhead_secs > 9.95, "{}", rig.vs().playhead_secs);
    assert_eq!(rig.vs().speed, 2.0);
    rig.open();
    assert_eq!(rig.vs().speed, 1.0, "a clip opens at normal speed");
}

/// Red, green and blue in the middle of the picture.
fn middle(jpg: &Path) -> [u8; 3] {
    let picture = image::open(jpg).unwrap().into_rgb8();
    picture.get_pixel(picture.width() / 2, picture.height() / 2).0
}

impl Rig {
    /// Tabs to a button and presses it, wherever it is on screen.
    fn push_button(&mut self, label: &str) {
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        for _ in 0..60 {
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0)));
            let input = RawInput { screen_rect, events: vec![key(Key::Tab)], ..Default::default() };
            let out = self.ctx.run(input, |c| self.app.render_ui(c)).platform_output;
            if out.events.iter().any(|e| e.widget_info().label.as_deref() == Some(label)) {
                self.frame(vec![key(Key::Space)]);
                self.ctx.memory_mut(|m| m.focused().map(|id| m.surrender_focus(id)));
                return;
            }
        }
        panic!("no button called {label}");
    }

    fn frames_until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed().as_secs() < 30, "{what}");
            std::thread::sleep(Duration::from_millis(20));
            self.frame(vec![]);
        }
    }
}

#[test]
fn a_chosen_thumbnail_follows_the_cuts_and_survives_undo_and_hiding() {
    let mut rig = Rig::new();
    let (main, thumb) = (rig.main(), rig.dir.path().join("main.mp4.thumb.jpg"));
    rig.frames_until("the scan made none", |rig| rig.main().thumbnail_path.is_some());
    let added = rig.app.clips.iter().find(|c| c.id == "other").unwrap().clone();

    // The part from 4 to 10 seconds, then the other clip.
    rig.vs().start_editing(&main);
    rig.vs().playhead_secs = 4.0;
    rig.vs().split(&main);
    rig.vs().editor.selected = 0;
    rig.vs().delete_selected();
    rig.vs().add_clip(&main, &added);
    rig.vs().playhead_secs = 8.0;
    assert_eq!(rig.vs().moment_of(&main), None, "that's the other clip");
    rig.vs().playhead_secs = 2.0;
    assert_eq!(rig.vs().moment_of(&main), Some(6.0));

    let old = std::fs::read(&thumb).unwrap();
    rig.push_button("Use as thumbnail");
    assert_eq!(rig.saved().thumbnail_at, Some(6.0));
    let changed = |rig: &mut Rig| rig.vs().status_message.as_deref() == Some("Thumbnail changed");
    rig.frames_until("no word of the new thumbnail", changed);
    assert_ne!(std::fs::read(&thumb).unwrap(), old);

    rig.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(rig.saved().thumbnail_at, Some(6.0), "Undo took the thumbnail back");

    // It isn't made again for every box, only once hiding is done.
    let whole = BlurBox { x: 0.0, y: 0.0, w: 1.0, h: 1.0, style: BlurStyle::Solid };
    rig.vs().blur.open = true;
    rig.vs().change(|edit| edit.blur.push(whole));
    rig.frame(vec![]);
    assert_ne!(middle(&thumb), [0; 3]);
    rig.app.route = metal_ui::app::ActiveRoute::Library;
    rig.frames_until("still not covered", |_| middle(&thumb).iter().all(|c| *c < 8));
    assert_eq!(rig.saved().thumbnail_at, Some(6.0));
}

#[test]
fn the_scan_covers_what_was_hidden_before_thumbnails_did() {
    let mut rig = Rig::new();
    let (main, thumb) = (rig.main(), rig.dir.path().join("main.mp4.thumb.jpg"));
    rig.frames_until("the scan made none", |rig| rig.main().thumbnail_path.is_some());
    rig.app.viewer = None;
    rig.app.route = metal_ui::app::ActiveRoute::Library;
    rig.frame(vec![]);
    assert!(rig.app.thumbs.contains_key(&thumb), "the library shows it");

    let whole = BlurBox { x: 0.0, y: 0.0, w: 1.0, h: 1.0, style: BlurStyle::Solid };
    let edit = EditList { blur: vec![whole], ..EditList::default() };
    edit.save(&main.file_path).unwrap();
    let shown = rig.app.thumbs[&thumb].id();
    rig.app.reload_library();
    rig.frames_until("still not covered", |rig| {
        thumb.exists()
            && middle(&thumb).iter().all(|c| *c < 8)
            && rig.app.thumbs.get(&thumb).is_some_and(|t| t.id() != shown)
    });

    // An edit that can't be read may hide something, so nothing is shown.
    std::fs::write(EditList::path_for(&main.file_path), "{").unwrap();
    rig.app.reload_library();
    rig.frames_until("still there", |rig| !thumb.exists() && !rig.app.thumbs.contains_key(&thumb));
}
