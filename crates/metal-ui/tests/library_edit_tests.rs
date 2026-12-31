use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, TrackKind};
use metal_core::traits::LibraryStore;
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::qa_seed::seed_qa_clips;
use metal_ui::theme::apply_theme;
use metal_ui::views::details::{note_id, ADD_TAG, CLIP_TITLE, add_tag, albums, ClipEdit};
use metal_ui::views::library::{filter_clips, LibraryFilterState};
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn frame(ctx: &egui::Context, app: &mut MetalApp, events: Vec<Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0))),
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |c| app.render_ui(c));
}

fn click(ctx: &egui::Context, app: &mut MetalApp, pos: Pos2) {
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(ctx, app, vec![Event::PointerMoved(pos)]);
    frame(ctx, app, vec![button(true)]);
    frame(ctx, app, vec![button(false)]);
}

/// Below the open clip's title, beside the video.
const STAR: Pos2 = Pos2::new(1213.0, 256.0);
const TRASH: Pos2 = Pos2::new(1241.0, 256.0);

fn click_widget(ctx: &egui::Context, app: &mut MetalApp, id: egui::Id) {
    frame(ctx, app, vec![]);
    let place = ctx.read_response(id).expect("it isn't on screen").rect;
    click(ctx, app, place.left_center() + egui::vec2(8.0, 0.0));
}

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

fn type_line(ctx: &egui::Context, app: &mut MetalApp, text: &str) {
    frame(ctx, app, vec![press(Key::A, Modifiers::COMMAND)]);
    frame(ctx, app, vec![Event::Text(text.into())]);
    frame(ctx, app, vec![press(Key::Enter, Modifiers::NONE)]);
    frame(ctx, app, vec![]);
}

fn seeded(dir: &Path) -> (egui::Context, MetalApp) {
    seed_qa_clips(dir).unwrap();
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    let mut app = MetalApp::new(Some(dir.into()));
    frame(&ctx, &mut app, vec![]);
    (ctx, app)
}

fn on_disk(app: &MetalApp, id: &str) -> ClipMetadata {
    let clips = app.store.list_clips().unwrap();
    clips.into_iter().find(|c| c.id == id).unwrap()
}

#[test]
fn search_covers_title_game_and_tags_and_combines_with_favorites() {
    let clip = |id: &str, game: &str, title: &str, tags: &[&str], favorite| ClipMetadata {
        note: format!("Seen by Player{id}"),
        id: id.into(),
        game: game.into(),
        title: title.into(),
        tags: tags.iter().map(|t| t.to_string()).collect(),
        favorite,
        ..ClipMetadata::default()
    };
    let clips = [
        clip("1", "VALORANT", "Ace on Ascent", &["Clutch"], false),
        ClipMetadata { map: "Dust II".into(), ..clip("2", "Counter-Strike 2", "Mirage", &["clutch", "ÉPIQUE"], true) },
        clip("3", "VALORANT", "Warmup", &[], true),
    ];
    let found = |query: &str, favorites_only| -> Vec<String> {
        let filter = LibraryFilterState {
            search_query: query.into(),
            favorites_only,
            ..LibraryFilterState::default()
        };
        filter_clips(&clips, &filter, None).iter().map(|c| c.id.clone()).collect()
    };
    assert_eq!(found("", false), ["1", "2", "3"]);
    assert_eq!(found("clutch", false), ["1", "2"], "tags, whatever their case");
    assert_eq!(found("#clutch valorant", false), ["1"], "a tag and a game");
    assert_eq!(found("épique", false), ["2"]);
    assert_eq!(found("dust", false), ["2"], "the map");
    assert_eq!(found("", true), ["2", "3"]);
    assert_eq!(found("clutch", true), ["2"]);
    assert!(found("clutch dota", false).is_empty());
    assert_eq!(found("player3 warmup", false), ["3"], "a note and a title");

    // `Clutch` and `clutch` are one album, spelled like on the oldest clip.
    assert_eq!(albums(&clips), ["clutch", "ÉPIQUE"]);
    let filter = LibraryFilterState {
        selected_album: Some("CLUTCH".into()),
        ..LibraryFilterState::default()
    };
    let ids: Vec<_> = filter_clips(&clips, &filter, None).iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["1", "2"]);
}

#[test]
fn tags_are_tidied_and_never_doubled() {
    let mut tags = vec![];
    for text in ["  #Ace ", "ace", "one   vs\tfive", " ", "#", &"x".repeat(50)] {
        add_tag(&mut tags, text);
    }
    assert_eq!(tags, ["Ace", "one vs five", &"x".repeat(32)]);
}

#[test]
fn star_on_a_card_saves_without_opening_the_clip() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    // On the big picture of the newest clip, and on the card of the next one.
    for (i, star) in [(0, Pos2::new(270.0, 401.0)), (1, Pos2::new(308.0, 561.0))] {
        let id = app.clips[i].id.clone();
        click(&ctx, &mut app, star);
        assert_eq!(app.route, ActiveRoute::Library);
        assert!(app.clips[i].favorite && on_disk(&app, &id).favorite);
        click(&ctx, &mut app, star);
        assert!(!app.clips[i].favorite && !on_disk(&app, &id).favorite);
    }
}

#[test]
fn viewer_saves_a_new_title_and_tag() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let id = app.clips[0].id.clone();
    app.open_clip_viewer(&id);
    frame(&ctx, &mut app, vec![]);

    click(&ctx, &mut app, STAR);
    assert!(on_disk(&app, &id).favorite);
    click_widget(&ctx, &mut app, egui::Id::new(ADD_TAG));
    type_line(&ctx, &mut app, "#clutch");
    assert_eq!(on_disk(&app, &id).tags, ["clutch"]);

    click_widget(&ctx, &mut app, egui::Id::new(CLIP_TITLE));
    type_line(&ctx, &mut app, "Last one standing");
    let saved = on_disk(&app, &id);
    assert_eq!(saved.title, "Last one standing");
    assert!(saved.file_path.ends_with("Last one standing.mp4"));
    assert_eq!((saved.favorite, saved.tags.len()), (true, 1));
    assert_eq!(app.route, ActiveRoute::Viewer(id), "the viewer stays on the renamed clip");
}

#[test]
fn an_edit_is_not_undone_by_a_reload_that_read_the_library_before_it() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let id = app.clips[0].id.clone();
    app.reload_library();
    // Long enough for that reload to have read everything; its result is now waiting.
    std::thread::sleep(Duration::from_millis(300));
    app.edit_clip(&id, ClipEdit::Favorite(true));
    app.edit_clip(&id, ClipEdit::AddTag("ace".into()));
    app.edit_clip(&id, ClipEdit::Note("mine".into()));
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        frame(&ctx, &mut app, vec![]);
        let clip = app.clips.iter().find(|c| c.id == id).unwrap();
        assert!(clip.favorite && clip.tags == ["ace"] && clip.note == "mine");
    }
}

#[test]
fn an_edit_is_not_undone_by_details_read_from_the_file_before_it() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let id = app.clips[0].id.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    app.enrich_rx = Some(rx);
    let older = ClipMetadata { duration_secs: 77.0, ..app.clips[0].clone() };
    app.edit_clip(&id, ClipEdit::Favorite(true));
    tx.send(older).unwrap();
    frame(&ctx, &mut app, vec![]);
    assert!(app.clips[0].favorite);
    assert_eq!(app.clips[0].duration_secs, 77.0);
}

/// The real background scan, writing the same sidecar as the edits.
#[test]
fn edits_made_while_a_new_video_is_scanned_are_kept() {
    let dir = tempdir().unwrap();
    let video = dir.path().join("new.mp4");
    let ffmpeg = metal_ffmpeg::discovery::discover_ffmpeg().expect("ffmpeg.exe required").ffmpeg;
    let made = std::process::Command::new(ffmpeg)
        .args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x180:rate=30"])
        .args(["-pix_fmt", "yuv420p"])
        .arg(&video)
        .status()
        .unwrap();
    assert!(made.success());

    let mut app = MetalApp::new(Some(dir.path().into()));
    let id = app.clips[0].id.clone();
    let started = Instant::now();
    let mut tags = 0;
    loop {
        app.edit_clip(&id, ClipEdit::AddTag(format!("tag {tags}")));
        tags += 1;
        let saved = on_disk(&app, &id);
        assert_eq!(saved.tags.len(), tags);
        if saved.duration_secs > 0.0 && saved.thumbnail_path.is_some() {
            break;
        }
        assert!(started.elapsed().as_secs() < 20, "the scan never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.notice.is_none(), "{:?}", app.notice);
    assert!(FsLibraryStore::thumbnail_path_for(&video).exists());
}

/// Where a piece of text is on screen, if it is.
fn find_text(ctx: &egui::Context, app: &mut MetalApp, text: &str) -> Option<Pos2> {
    fn look(shape: &egui::Shape, text: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| look(s, text)),
            _ => None,
        }
    }
    let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0)));
    let out = ctx.run(RawInput { screen_rect, ..Default::default() }, |c| app.render_ui(c));
    out.shapes.iter().rev().find_map(|s| look(&s.shape, text))
}

const FIRST_CARD: Pos2 = Pos2::new(200.0, 220.0);

fn open_menu(ctx: &egui::Context, app: &mut MetalApp) {
    let button = |pressed| Event::PointerButton {
        pos: FIRST_CARD,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(ctx, app, vec![Event::PointerMoved(FIRST_CARD)]);
    frame(ctx, app, vec![button(true)]);
    frame(ctx, app, vec![button(false)]);
    frame(ctx, app, vec![]);
}

fn pick(ctx: &egui::Context, app: &mut MetalApp, item: &str) {
    open_menu(ctx, app);
    let at = find_text(ctx, app, item).unwrap_or_else(|| panic!("{item} isn't in the menu"));
    click(ctx, app, at);
    frame(ctx, app, vec![]);
    assert!(find_text(ctx, app, "Show in folder").is_none(), "{item} left the menu open");
}

#[test]
fn right_click_menu_works_on_the_clip_it_was_opened_on() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let id = app.clips[0].id.clone();
    let old_file = app.clips[0].file_path.clone();

    // Clicking away only closes the menu, even over another clip.
    open_menu(&ctx, &mut app);
    assert!(find_text(&ctx, &mut app, "Show in folder").is_some());
    click(&ctx, &mut app, Pos2::new(700.0, 560.0));
    assert!(find_text(&ctx, &mut app, "Show in folder").is_none());
    assert_eq!(app.route, ActiveRoute::Library, "that click must not open a clip");

    pick(&ctx, &mut app, "Add to favorites");
    assert!(on_disk(&app, &id).favorite);

    pick(&ctx, &mut app, "Rename");
    type_line(&ctx, &mut app, "Ace on Ascent");
    assert!(app.renaming.is_none());
    let renamed = on_disk(&app, &id);
    assert_eq!(renamed.title, "Ace on Ascent");
    assert!(renamed.file_path.exists() && !old_file.exists());

    // A clip that arrives while the menu is open moves the others, not the menu.
    open_menu(&ctx, &mut app);
    let delete = find_text(&ctx, &mut app, "Delete").unwrap();
    app.clips.rotate_right(1);
    frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, delete);
    assert_eq!(app.pending_delete.as_ref(), Some(&id));
    assert!(renamed.file_path.exists(), "deleting asks first");
    app.pending_delete = None;
    app.clips.rotate_left(1);
    frame(&ctx, &mut app, vec![]);

    pick(&ctx, &mut app, "Trim");
    assert_eq!(app.route, ActiveRoute::Viewer(id.clone()));
    assert!(app.viewer.as_ref().unwrap().is_editing());
    app.route = ActiveRoute::Library;
    frame(&ctx, &mut app, vec![]);

    pick(&ctx, &mut app, "Share");
    assert_eq!(app.route, ActiveRoute::Viewer(id));
    assert!(app.show_prep_share);
}

#[test]
fn adding_to_an_album_uses_the_name_that_exists() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let id = app.clips[0].id.clone();

    // The field has the keyboard as soon as it opens. A seeded clip already has `clutch`.
    pick(&ctx, &mut app, "Add to album");
    type_line(&ctx, &mut app, "#CLUTCH");
    assert!(app.adding_to_album.is_none());
    assert_eq!(on_disk(&app, &id).tags, ["clutch"]);

    pick(&ctx, &mut app, "Add to album");
    let ranked = find_text(&ctx, &mut app, "ranked").expect("albums it isn't in are listed");
    click(&ctx, &mut app, ranked);
    assert_eq!(on_disk(&app, &id).tags, ["clutch", "ranked"]);

    pick(&ctx, &mut app, "Add to album");
    frame(&ctx, &mut app, vec![Event::Text("half".into())]);
    frame(&ctx, &mut app, vec![press(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![]);
    assert!(app.adding_to_album.is_none());
    assert_eq!(on_disk(&app, &id).tags.len(), 2, "Escape adds nothing");

    app.filter.selected_album = Some("gone".into());
    frame(&ctx, &mut app, vec![]);
    let clear = find_text(&ctx, &mut app, "Clear Filters").expect("nothing matches");
    click(&ctx, &mut app, clear);
    assert_eq!(app.filter.selected_album, None);
    // Its folder follows, on another thread.
    let folder = dir.path().join("Albums").join("ranked");
    let shortcuts = || std::fs::read_dir(&folder).map_or(0, |files| files.count());
    let start = std::time::Instant::now();
    while shortcuts() == 0 && start.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(shortcuts() > 0, "no shortcuts in {folder:?}");
}

/// Types in the notes box of the first clip and leaves the keyboard there.
fn write_note(ctx: &egui::Context, app: &mut MetalApp, text: &str) -> String {
    let id = app.clips[0].id.clone();
    app.open_clip_viewer(&id);
    frame(ctx, app, vec![]);
    click_widget(ctx, app, note_id(&id));
    frame(ctx, app, vec![press(Key::A, Modifiers::COMMAND)]);
    frame(ctx, app, vec![Event::Text(text.into())]);
    assert_eq!(app.viewer.as_ref().unwrap().note_draft, text);
    id
}

#[test]
fn a_note_is_kept_however_the_clip_is_left() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let other = app.clips[1].id.clone();

    let id = write_note(&ctx, &mut app, "escape");
    frame(&ctx, &mut app, vec![press(Key::Escape, Modifiers::NONE)]);
    assert_eq!(on_disk(&app, &id).note, "escape");

    write_note(&ctx, &mut app, "library");
    click(&ctx, &mut app, Pos2::new(60.0, 25.0));
    assert_eq!(app.route, ActiveRoute::Library);
    assert_eq!(on_disk(&app, &id).note, "library");

    write_note(&ctx, &mut app, "delete");
    click(&ctx, &mut app, TRASH);
    assert_eq!(app.pending_delete.take().as_ref(), Some(&id));
    assert_eq!(on_disk(&app, &id).note, "delete", "it goes to the Recycle Bin with the clip");

    write_note(&ctx, &mut app, "another clip");
    app.open_clip_viewer(&other);
    assert_eq!(on_disk(&app, &id).note, "another clip");
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.viewer.as_ref().unwrap().note_draft, "");

    write_note(&ctx, &mut app, "rename");
    click_widget(&ctx, &mut app, egui::Id::new(CLIP_TITLE));
    type_line(&ctx, &mut app, "New name");
    assert!(on_disk(&app, &id).file_path.ends_with("New name.mp4"));
    assert_eq!(on_disk(&app, &id).note, "rename");

    write_note(&ctx, &mut app, "Closed\nwhile typing");
    eframe::App::on_exit(&mut app, None);
    drop(app);
    let app = MetalApp::new(Some(dir.path().into()));
    assert_eq!(app.clips[0].note, "Closed\nwhile typing", "also there the next time");
}

#[test]
fn a_note_that_could_not_be_saved_is_tried_again() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let id = write_note(&ctx, &mut app, "keep me");
    let details = FsLibraryStore::sidecar_path_for(&app.clips[0].file_path);
    let busy = std::fs::File::options().read(true).share_mode(0).open(details).unwrap();
    frame(&ctx, &mut app, vec![press(Key::Escape, Modifiers::NONE)]);
    assert!(app.notice.is_some());
    assert_eq!(app.viewer.as_ref().unwrap().note_draft, "keep me");
    drop(busy);
    eframe::App::on_exit(&mut app, None);
    assert_eq!(on_disk(&app, &id).note, "keep me");
}

#[test]
fn typing_a_note_never_edits_the_clip() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let id = app.clips[0].id.clone();
    app.open_clip_viewer(&id);
    let clip = app.clips[0].clone();
    let vs = app.viewer.as_mut().unwrap();
    vs.playing = false;
    vs.start_editing(&clip);
    vs.playhead_secs = 60.0;
    vs.split(&clip);
    let parts = vs.edit.segments.clone();
    frame(&ctx, &mut app, vec![]);
    click_widget(&ctx, &mut app, note_id(&id));
    assert!(ctx.memory(|m| m.has_focus(note_id(&id))));
    // S splits, Delete removes a part and Ctrl+Z takes the split back, unless it's being typed.
    frame(&ctx, &mut app, vec![press(Key::S, Modifiers::NONE), Event::Text("s".into())]);
    frame(&ctx, &mut app, vec![press(Key::Delete, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![press(Key::Z, Modifiers::COMMAND)]);
    let vs = app.viewer.as_ref().unwrap();
    assert_eq!(vs.edit.segments, parts);
}

#[test]
fn a_clip_with_hidden_parts_is_not_copied() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    // An edit that can't be read counts as hiding something.
    let edit = metal_core::edit::EditList::path_for(&app.clips[0].file_path);
    std::fs::write(edit, "broken").unwrap();
    pick(&ctx, &mut app, "Copy");
    assert!(app.notice.as_deref().is_some_and(|n| n.contains("hidden")));
}

/// What was copied or shown in its folder, by every test here. Each looks for its own files.
static OUTSIDE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[test]
fn copying_and_showing_a_clip_say_what_is_muted_or_trimmed() {
    use metal_core::edit::{EditList, MadeFrom, TrackVolume};
    use metal_ui::jobs::{Desktop, JobQueue};
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let desktop = Desktop {
        copy_text: |_| Ok(()),
        copy_files: |files| {
            OUTSIDE.lock().unwrap().extend(files.iter().map(|f| format!("copied {}", f.display())));
            Ok(())
        },
        drag_files: |_| {},
        over_another_window: || false,
        recycle: |_| Err(std::io::Error::other("not in this test")),
        show_file: |file| {
            OUTSIDE.lock().unwrap().push(format!("shown {}", file.display()));
            Ok(())
        },
        toast: |_, _, _, _, _| {},
        play: |_, sound| OUTSIDE.lock().unwrap().push(format!("sound {sound:?}")),
    };
    app.jobs = JobQueue::new(app.secrets.clone(), desktop);
    let clip = app.clips[0].clone();
    let count = |what: &str| {
        let wanted = format!("{what} {}", clip.file_path.display());
        OUTSIDE.lock().unwrap().iter().filter(|t| **t == wanted).count()
    };
    let says = |app: &mut MetalApp, text: &str| {
        let notice = app.notice.take();
        assert!(notice.as_deref().is_some_and(|n| n.contains(text)), "{notice:?}");
    };

    pick(&ctx, &mut app, "Copy");
    assert_eq!((count("copied"), app.notice.take()), (1, None));
    pick(&ctx, &mut app, "Show in folder");
    assert_eq!((count("shown"), app.notice.take()), (1, None));

    EditList { trim: Some((5.0, 9.0)), ..EditList::default() }.save(&clip.file_path).unwrap();
    pick(&ctx, &mut app, "Copy");
    assert_eq!(count("copied"), 2);
    says(&mut app, "whole clip was copied");

    let volumes = vec![TrackVolume::new(TrackKind::Mic, 1.0, true)];
    EditList { volumes, ..EditList::default() }.save(&clip.file_path).unwrap();
    pick(&ctx, &mut app, "Copy");
    assert_eq!(count("copied"), 2, "it still has the sound in it");
    says(&mut app, "muted");
    pick(&ctx, &mut app, "Show in folder");
    assert_eq!(count("shown"), 2);
    says(&mut app, "original");

    // An export of another clip, which has been muted since.
    let other = app.clips[1].file_path.clone();
    let made = MadeFrom { video: other.clone(), hidden: vec![], heard: vec![TrackKind::Mic] };
    let linked = |made_from| {
        FsLibraryStore::new(dir.path().into()).update_clip(&clip.file_path, |c| c.made_from = made_from).unwrap()
    };
    linked(vec![made]);
    EditList::default().save(&clip.file_path).unwrap();
    let volumes = vec![TrackVolume::new(TrackKind::Mic, 1.0, true)];
    EditList { volumes, ..EditList::default() }.save(&other).unwrap();
    pick(&ctx, &mut app, "Copy");
    assert_eq!(count("copied"), 2);
    says(&mut app, "Share the clip it came from");
    pick(&ctx, &mut app, "Show in folder");
    says(&mut app, "share the clip it came from");
    linked(vec![]);

    // Muted in the open clip, and back in the library before that's saved.
    EditList::default().save(&clip.file_path).unwrap();
    app.open_clip_viewer(&clip.id);
    app.viewer.as_mut().unwrap().tracks[0].muted = true;
    app.route = ActiveRoute::Library;
    frame(&ctx, &mut app, vec![]);
    pick(&ctx, &mut app, "Copy");
    assert_eq!(count("copied"), 2);
    says(&mut app, "muted");
}

#[test]
fn a_new_storage_limit_is_saved_without_unfinished_settings() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let saved = || metal_core::config::AppConfig::load_or_default(&dir.path().join("config.toml")).unwrap();
    app.config.save_atomic(&app.config_path).unwrap();
    app.config.fps = 144; // Changed on the settings page, but not saved there.
    app.show_storage_modal = true;
    frame(&ctx, &mut app, vec![]);
    app.config.storage_cap_gb = Some(200);
    frame(&ctx, &mut app, vec![press(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![]);
    assert!(!app.show_storage_modal);
    assert_eq!(saved().storage_cap_gb, Some(200));
    assert_ne!(saved().fps, 144);
}

#[test]
fn a_copy_made_in_explorer_is_its_own_clip() {
    let dir = tempdir().unwrap();
    let (_, app) = seeded(dir.path());
    let original = app.clips[0].file_path.clone();
    drop(app);
    let copy = original.with_file_name("a copy.mp4");
    std::fs::copy(&original, &copy).unwrap();
    let details = FsLibraryStore::sidecar_path_for(&original);
    std::fs::copy(details, FsLibraryStore::sidecar_path_for(&copy)).unwrap();

    let mut app = MetalApp::new(Some(dir.path().into()));
    app.refresh_library();
    let id = |app: &MetalApp, file: &Path| app.clips.iter().find(|c| c.file_path == file).unwrap().id.clone();
    let (first, second) = (id(&app, &original), id(&app, &copy));
    assert_ne!(first, second);
    let was = app.clips.iter().find(|c| c.id == second).unwrap().favorite;
    assert!(app.edit_clip(&second, ClipEdit::Favorite(!was)));
    app.refresh_library();
    assert_eq!((id(&app, &original), id(&app, &copy)), (first, second.clone()), "they keep their IDs");
    let star = |file: &Path| FsLibraryStore::saved_details(file).unwrap().favorite;
    assert_eq!((star(&original), star(&copy)), (was, !was));
}
