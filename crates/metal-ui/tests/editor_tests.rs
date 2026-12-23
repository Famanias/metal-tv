use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use metal_core::edit::{original_is_shareable, BlurBox, BlurStyle, EditList, TrackVolume};
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, ClipMetadata, SessionEvent, TrackKind};
use metal_core::traits::LibraryStore;
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::theme::apply_theme;
use metal_ui::views::details::ClipEdit;
use metal_ui::views::viewer::ViewerState;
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

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// Main clip with game sound and a microphone, opened.
fn with_sound() -> Rig {
    let mut rig = Rig::new();
    let tracks = vec![AudioTrack::new(TrackKind::Game, 0), AudioTrack::new(TrackKind::Mic, 1)];
    let main = ClipMetadata { tracks, ..rig.main() };
    rig.app.store.save_sidecar(&main).unwrap();
    rig.app.refresh_library();
    rig.open();
    rig
}

fn volume(kind: TrackKind, gain: f32, muted: bool) -> TrackVolume {
    TrackVolume { kind, gain, muted }
}

/// The mute button of the first track, and the start handle of the trim.
const MUTE: Pos2 = Pos2::new(44.0, 673.0);
const TRIM_START: Pos2 = Pos2::new(29.0, 588.0);

#[test]
fn volume_mute_and_trim_are_there_when_the_clip_is_opened_again() {
    let mut rig = with_sound();
    assert_eq!(rig.saved(), EditList::default());
    rig.vs().tracks[0].gain = 0.5;
    rig.vs().tracks[1].muted = true;
    (rig.vs().trim_start_secs, rig.vs().trim_end_secs) = (2.0, 8.0);
    rig.frame(vec![]);
    let saved = rig.saved();
    let volumes = [volume(TrackKind::Game, 0.5, false), volume(TrackKind::Mic, 1.0, true)];
    assert_eq!((&saved.volumes[..], saved.trim), (&volumes[..], Some((2.0, 8.0))));
    assert_eq!(rig.main().tracks[1], AudioTrack::new(TrackKind::Mic, 1), "not in the details file");

    rig.open();
    let vs = rig.vs();
    assert_eq!((vs.tracks[0].gain, vs.tracks[1].muted), (0.5, true));
    assert_eq!((vs.range(), vs.playhead_secs), ((2.0, 8.0), 2.0));
    assert_eq!(rig.saved(), saved, "opening it changes nothing");

    // Undo takes back the hidden part, not what was set after it.
    rig.vs().change(|edit| edit.blur = vec![BlurBox { x: 0.0, y: 0.0, w: 0.5, h: 0.5, style: BlurStyle::Solid }]);
    rig.vs().tracks[0].gain = 0.25;
    rig.vs().trim_end_secs = 7.0;
    rig.press(Key::Z, Modifiers::COMMAND);
    let saved = rig.saved();
    assert!(saved.blur.is_empty());
    assert_eq!((saved.volumes[0].gain, saved.trim), (0.25, Some((2.0, 7.0))));

    // Cut into parts there's no trim, and one part becomes the trim again.
    let main = rig.main();
    rig.vs().start_editing(&main);
    rig.frame(vec![]);
    let saved = rig.saved();
    assert_eq!((saved.trim, saved.segments[0].start, saved.segments[0].end), (None, 2.0, 7.0));
    rig.open();
    rig.vs().stop_editing(&main);
    rig.frame(vec![]);
    let saved = rig.saved();
    assert_eq!((saved.trim, saved.segments.len()), (Some((2.0, 7.0)), 0));

    // Back to normal leaves no file.
    for track in &mut rig.vs().tracks {
        (track.gain, track.muted) = (1.0, false);
    }
    (rig.vs().trim_start_secs, rig.vs().trim_end_secs) = (0.0, 10.0);
    rig.frame(vec![]);
    assert!(!EditList::path_for(&main.file_path).exists());

    // A trim past the end is fitted to the clip.
    EditList { trim: Some((4.0, 60.0)), ..EditList::default() }.save(&main.file_path).unwrap();
    rig.open();
    assert_eq!(rig.vs().range(), (4.0, 10.0));

    // An edit that can't be read isn't replaced by a volume or a trim.
    let file = EditList::path_for(&main.file_path);
    std::fs::write(&file, "{").unwrap();
    rig.open();
    rig.vs().tracks[0].muted = true;
    rig.vs().trim_end_secs = 5.0;
    rig.frame(vec![]);
    rig.app.open_clip_viewer("other");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
}

#[test]
fn a_mute_or_a_drag_is_saved_however_the_clip_is_left() {
    let mut rig = with_sound();
    let main = rig.main();
    rig.vs().exported = Some("old.mp4".into());
    rig.frame(vec![Event::PointerMoved(MUTE)]);
    rig.frame(vec![button(MUTE, true)]);
    rig.frame(vec![button(MUTE, false)]);
    assert!(rig.vs().tracks[0].muted);
    assert_eq!(rig.saved().silent(), [TrackKind::Game]);
    assert_eq!(rig.vs().exported, None, "an older export still has the sound");

    // Saved on release, not during the drag.
    let hold = |rig: &mut Rig, to: Pos2| {
        rig.vs().trim_start_secs = 0.0;
        rig.frame(vec![Event::PointerMoved(TRIM_START)]);
        rig.frame(vec![button(TRIM_START, true)]);
        rig.frame(vec![Event::PointerMoved(to)]);
        assert!(rig.vs().trim_start_secs > 1.0);
    };
    let to = Pos2::new(400.0, TRIM_START.y);
    hold(&mut rig, to);
    assert_eq!(rig.saved().trim, None);
    rig.vs().exported = Some("old.mp4".into());
    rig.frame(vec![Event::PointerMoved(to + egui::vec2(9.0, 0.0))]);
    assert_eq!(rig.vs().exported, None);
    rig.frame(vec![button(to, false)]);
    let trim = Some(rig.vs().range());
    assert_eq!(rig.saved().trim, trim);

    let routes: [fn(&mut Rig); 4] = [
        |rig| rig.app.route = ActiveRoute::Library,
        |rig| rig.app.open_clip_viewer("other"),
        |rig| eframe::App::on_exit(&mut rig.app, None),
        |rig| assert!(rig.app.edit_clip("main", ClipEdit::Title("renamed".into()))),
    ];
    for leave in routes {
        EditList::default().save(&main.file_path).unwrap();
        rig.open();
        hold(&mut rig, to);
        assert_eq!(rig.saved().trim, None);
        leave(&mut rig);
        rig.frame(vec![]);
        let saved = EditList::load(&rig.main().file_path).unwrap();
        assert!(saved.trim.is_some());
        rig.frame(vec![button(to, false)]);
    }
}

#[test]
fn a_joined_clips_volume_outlives_the_join() {
    let main = ClipMetadata { duration_secs: 10.0, ..ClipMetadata::default() };
    let tracks = vec![AudioTrack::new(TrackKind::Mic, 0)];
    let other = ClipMetadata { file_path: "other.mp4".into(), tracks, ..main.clone() };
    let edit = EditList { volumes: vec![volume(TrackKind::Mic, 1.0, true)], ..EditList::default() };
    let mut vs = ViewerState::for_clip(&main);
    vs.restore(edit.clone());
    assert!(vs.tracks.is_empty());
    assert_eq!(vs.edit_to_save(&main), edit);

    vs.add_clip(&main, &other);
    assert!(vs.tracks[0].muted, "it counts again for the same kind of track");
    vs.tracks[0].muted = false;
    vs.add_clip(&main, &other);
    assert!(vs.edit_to_save(&main).volumes.is_empty());
}

#[test]
fn a_length_found_out_later_keeps_the_saved_trim() {
    let main = ClipMetadata { duration_secs: 10.0, ..ClipMetadata::default() };
    let unknown = ClipMetadata::default();
    for trim in [None, Some((2.0, 8.0))] {
        let edit = EditList { trim, ..EditList::default() };
        let mut vs = ViewerState::for_clip(&unknown);
        vs.restore(edit.clone());
        assert_eq!(vs.edit_to_save(&unknown), edit, "nothing to compare it with yet");
        assert_eq!(vs.edit_to_save(&main), edit);
        vs.follow_length(&main);
        assert_eq!(vs.range(), trim.unwrap_or((0.0, 10.0)));
        assert_eq!(vs.edit_to_save(&main), edit);
    }
    // A corrected length isn't a trim.
    let mut vs = ViewerState::for_clip(&main);
    for duration_secs in [10.5, 9.0] {
        let now = ClipMetadata { duration_secs, ..main.clone() };
        vs.follow_length(&now);
        assert_eq!(vs.edit_to_save(&now), EditList::default());
    }
}
