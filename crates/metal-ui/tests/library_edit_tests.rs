use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use metal_core::library::FsLibraryStore;
use metal_core::models::ClipMetadata;
use metal_core::traits::LibraryStore;
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::qa_seed::seed_qa_clips;
use metal_ui::theme::apply_theme;
use metal_ui::views::details::{add_tag, ClipEdit};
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

fn type_line(ctx: &egui::Context, app: &mut MetalApp, text: &str) {
    let press = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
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
        id: id.into(),
        game: game.into(),
        title: title.into(),
        tags: tags.iter().map(|t| t.to_string()).collect(),
        favorite,
        ..ClipMetadata::default()
    };
    let clips = [
        clip("1", "VALORANT", "Ace on Ascent", &["Clutch"], false),
        clip("2", "Counter-Strike 2", "Mirage", &["clutch", "ÉPIQUE"], true),
        clip("3", "VALORANT", "Warmup", &[], true),
    ];
    let found = |query: &str, favorites_only| -> Vec<String> {
        let filter = LibraryFilterState {
            search_query: query.into(),
            favorites_only,
            ..LibraryFilterState::default()
        };
        filter_clips(&clips, &filter).iter().map(|c| c.id.clone()).collect()
    };
    assert_eq!(found("", false), ["1", "2", "3"]);
    assert_eq!(found("clutch", false), ["1", "2"], "tags, whatever their case");
    assert_eq!(found("#clutch valorant", false), ["1"], "a tag and a game");
    assert_eq!(found("épique", false), ["2"]);
    assert_eq!(found("", true), ["2", "3"]);
    assert_eq!(found("clutch", true), ["2"]);
    assert!(found("clutch dota", false).is_empty());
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
    let id = app.clips[0].id.clone();
    let star = Pos2::new(399.0, 142.0);
    click(&ctx, &mut app, star);
    assert_eq!(app.route, ActiveRoute::Library);
    assert!(app.clips[0].favorite && on_disk(&app, &id).favorite);
    click(&ctx, &mut app, star);
    assert!(!app.clips[0].favorite && !on_disk(&app, &id).favorite);
}

#[test]
fn viewer_saves_a_new_title_and_tag() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    let id = app.clips[0].id.clone();
    app.open_clip_viewer(&id);
    frame(&ctx, &mut app, vec![]);

    // Star, title and tag field, left to right above the video.
    click(&ctx, &mut app, Pos2::new(30.0, 79.0));
    assert!(on_disk(&app, &id).favorite);
    click(&ctx, &mut app, Pos2::new(530.0, 79.0));
    type_line(&ctx, &mut app, "#clutch");
    assert_eq!(on_disk(&app, &id).tags, ["clutch"]);

    click(&ctx, &mut app, Pos2::new(400.0, 79.0));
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
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        frame(&ctx, &mut app, vec![]);
        let clip = app.clips.iter().find(|c| c.id == id).unwrap();
        assert!(clip.favorite && clip.tags == ["ace"]);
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
    click(&ctx, &mut app, Pos2::new(700.0, 220.0));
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
fn a_clip_with_hidden_parts_is_not_copied() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = seeded(dir.path());
    // An edit that can't be read counts as hiding something.
    let edit = metal_core::edit::EditList::path_for(&app.clips[0].file_path);
    std::fs::write(edit, "broken").unwrap();
    pick(&ctx, &mut app, "Copy");
    assert!(app.notice.as_deref().is_some_and(|n| n.contains("hidden")));
}
