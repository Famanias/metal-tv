//! Selecting clips in the library, and what can be done with all of them at once.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use metal_core::edit::{EditList, TrackVolume};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, TrackKind};
use metal_core::traits::LibraryStore;
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::drag_out::files_as_data;
use metal_ui::qa_seed::{seed_qa_clips, show_qa_drive};
use metal_ui::recycle::{put_back, Recycled};
use metal_ui::startup::MIN_SIZE;
use metal_ui::theme::apply_theme;
use metal_ui::views::library::{SortBy, SEARCH_FIELD, SORT_MENU};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};
use windows::Win32::System::Com::{
    CoInitializeEx, COINIT_APARTMENTTHREADED, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{ReleaseStgMedium, CF_HDROP};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

/// Files that were copied or dragged out, by every test here. Each looks for its own.
static OUTSIDE: Mutex<Vec<(char, PathBuf)>> = Mutex::new(Vec::new());

fn note(what: char, files: &[PathBuf]) {
    OUTSIDE.lock().unwrap().extend(files.iter().map(|f| (what, f.clone())));
}

/// Moves files to a folder instead of the real Recycle Bin. Refuses some.
fn pretend_bin(file: &Path) -> std::io::Result<PathBuf> {
    if file.to_string_lossy().contains("qa_clip_3") {
        return Err(std::io::Error::other("it's stuck"));
    }
    let bin = file.with_file_name("bin");
    std::fs::create_dir_all(&bin)?;
    let bin = bin.join(file.file_name().unwrap()).with_extension("binned");
    let bin = PathBuf::from(format!("{}-{}", bin.display(), file.to_string_lossy().len()));
    std::fs::rename(file, &bin).map(|()| bin)
}

struct Setup {
    app: MetalApp,
    ctx: egui::Context,
    size: Vec2,
    keys: Modifiers,
    dir: TempDir,
}

fn setup() -> Setup {
    let dir = tempdir().unwrap();
    seed_qa_clips(dir.path()).unwrap();
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    let mut app = MetalApp::new(Some(dir.path().into()));
    let desktop = &mut app.jobs.desktop;
    desktop.copy_files = |files| {
        note('c', files);
        Ok(())
    };
    desktop.drag_files = |files| note('d', files);
    desktop.over_another_window = || false;
    desktop.recycle = pretend_bin;
    let mut s = Setup { app, ctx, size: egui::vec2(1280.0, 760.0), keys: Modifiers::NONE, dir };
    s.frame(vec![]);
    s
}

impl Setup {
    fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, self.size));
        let input = RawInput { screen_rect, events, modifiers: self.keys, ..Default::default() };
        self.ctx.run(input, |c| self.app.render_ui(c))
    }

    fn button(&self, pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: self.keys }
    }

    fn press(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![self.button(pos, true)]);
    }

    fn release(&mut self, pos: Pos2) {
        self.frame(vec![self.button(pos, false)]);
        self.frame(vec![]);
    }

    fn click(&mut self, pos: Pos2) {
        self.press(pos);
        self.release(pos);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.frame(vec![]);
    }

    fn find(&mut self, text: &str) -> Option<Pos2> {
        fn look(shape: &egui::Shape, text: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text().contains(text) => {
                    Some(t.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| look(s, text)),
                _ => None,
            }
        }
        // The first one draws what the last input changed.
        self.frame(vec![]);
        self.frame(vec![]).shapes.iter().rev().find_map(|s| look(&s.shape, text))
    }

    fn click_text(&mut self, text: &str) {
        let at = self.find(text).unwrap_or_else(|| panic!("{text} isn't on screen"));
        self.click(at);
    }

    /// The middle of a clip's card.
    fn card(&self, clip: usize) -> Pos2 {
        let id = egui::Id::new(("clip_card", &self.app.clips[clip].file_path));
        self.ctx.read_response(id).expect("it isn't on screen").rect.center()
    }

    fn selected(&self) -> Vec<usize> {
        let is_in = |(i, c)| self.app.filter.selection.contains(c).then_some(i);
        self.app.clips.iter().enumerate().filter_map(is_in).collect()
    }

    fn sent(&self, what: char) -> usize {
        let ours = |f: &PathBuf| f.starts_with(self.dir.path());
        OUTSIDE.lock().unwrap().iter().filter(|(w, f)| *w == what && ours(f)).count()
    }

    fn wait(&mut self, until: impl Fn(&mut Self) -> bool) {
        let start = Instant::now();
        while !until(self) {
            assert!(start.elapsed().as_secs() < 20, "it never happened: {:?}", self.app.notice);
            std::thread::sleep(Duration::from_millis(10));
            self.frame(vec![]);
        }
    }
}

fn mute(clip: &ClipMetadata) {
    let volumes = vec![TrackVolume { kind: TrackKind::Mic, gain: 1.0, muted: true }];
    EditList { volumes, ..EditList::default() }.save(&clip.file_path).unwrap();
}

#[test]
fn clicks_and_keys_select() {
    let mut s = setup();
    s.keys = Modifiers::COMMAND;
    s.click(s.card(1));
    assert_eq!(s.selected(), [1]);
    s.keys = Modifiers::SHIFT;
    s.click(s.card(3));
    assert_eq!(s.selected(), [1, 2, 3]);
    s.keys = Modifiers::NONE;
    s.click(s.card(2));
    assert_eq!((s.selected(), &s.app.route), (vec![1, 3], &ActiveRoute::Library), "it doesn't open now");
    assert!(s.find("2 clips, ").is_some());

    s.key(Key::Escape, Modifiers::NONE);
    assert!(s.selected().is_empty());
    s.app.filter.search_query = "clutch".into();
    s.key(Key::A, Modifiers::COMMAND);
    assert_eq!(s.selected().len(), 2, "only what's shown");
    s.app.filter.search_query = "nothing like this".into();
    s.frame(vec![]);
    s.app.filter.search_query.clear();
    s.frame(vec![]);
    assert!(s.selected().is_empty(), "what's hidden can't stay selected");

    // Ctrl+A and Delete belong to the search while it's being typed in. Escape ends only the search.
    s.key(Key::A, Modifiers::COMMAND);
    assert_eq!(s.selected().len(), 6);
    s.key(Key::F, Modifiers::COMMAND);
    assert!(s.ctx.memory(|m| m.has_focus(egui::Id::new(SEARCH_FIELD))));
    s.key(Key::Delete, Modifiers::NONE);
    assert!(!s.app.ask_delete_selected);
    s.key(Key::Escape, Modifiers::NONE);
    assert_eq!((s.app.filter.searching, s.selected().len()), (false, 6));

    // A dialog has the keys for itself.
    s.key(Key::Delete, Modifiers::NONE);
    assert!(s.app.ask_delete_selected && s.find("DELETE 6 CLIPS?").is_some());
    s.key(Key::Escape, Modifiers::NONE);
    assert_eq!((s.app.ask_delete_selected, s.selected().len()), (false, 6));

    s.click(Pos2::new(16.0, 600.0));
    assert!(s.selected().is_empty(), "a click beside the clips");
    s.click(s.card(1));
    assert!(matches!(s.app.route, ActiveRoute::Viewer(_)));
}

#[test]
fn a_box_selects_what_it_touches() {
    let mut s = setup();
    // From the left margin over the first two cards below the big picture.
    let (start, end) = (Pos2::new(16.0, 520.0), s.card(2));
    s.press(start);
    s.frame(vec![Event::PointerMoved(end)]);
    assert_eq!(s.selected(), [1, 2], "while it's drawn");
    s.release(end);
    assert_eq!(s.selected(), [1, 2]);
    assert_eq!(s.app.route, ActiveRoute::Library);

    // With Ctrl it adds to them.
    s.keys = Modifiers::COMMAND;
    let gap = Pos2::new(s.card(3).x, 520.0);
    s.press(gap);
    s.frame(vec![Event::PointerMoved(s.card(3))]);
    s.release(s.card(3));
    assert_eq!(s.selected(), [1, 2, 3]);
    s.keys = Modifiers::NONE;

    // In a small window it scrolls along, and what scrolled away stays in the box.
    s.app.filter.grid_mode = false;
    s.size = MIN_SIZE.into();
    s.frame(vec![]);
    s.frame(vec![]);
    let start = Pos2::new(16.0, 120.0);
    s.press(start);
    let below = Pos2::new(300.0, 545.0);
    for _ in 0..60 {
        s.frame(vec![Event::PointerMoved(below)]);
    }
    assert_eq!(s.selected().len(), 6);
    s.release(below);

    // The window is still resized at its edge.
    s.app.filter.selection.clear();
    s.press(Pos2::new(3.0, 300.0));
    s.frame(vec![Event::PointerMoved(s.card(4))]);
    assert!(s.selected().is_empty());
}

#[test]
fn deleting_many_can_be_undone_and_says_what_failed() {
    let mut s = setup();
    show_qa_drive(&mut s.app, "idle", &s.ctx);
    let before = s.app.clips.clone();
    let stuck = before.iter().position(|c| c.file_path.ends_with("qa_clip_3.mp4")).unwrap();
    EditList { trim: Some((1.0, 2.0)), ..EditList::default() }.save(&before[0].file_path).unwrap();
    let edit = EditList::path_for(&before[0].file_path);
    s.key(Key::A, Modifiers::COMMAND);
    s.key(Key::Delete, Modifiers::NONE);
    assert!(s.find("One of them is also on Google Drive").is_some());
    assert!(before.iter().all(|c| c.file_path.exists()), "it asks first");
    s.click_text("Delete Clips");
    s.wait(|s| s.app.clips.len() == 1);
    assert_eq!(s.app.clips[0].id, before[stuck].id);
    assert_eq!(s.selected(), [0], "the one that's left stays selected");
    let notice = s.app.notice.take().unwrap();
    assert!(notice.contains("1 of 6 clips couldn't be deleted") && notice.contains("stuck"), "{notice}");
    assert!(!before[0].file_path.exists() && !edit.exists());

    // Something else has taken the place of one of them.
    std::fs::write(&before[1].file_path, "another video").unwrap();
    assert!(s.find("5 clips deleted").is_some());
    s.key(Key::Z, Modifiers::COMMAND);
    s.wait(|s| s.app.clips.len() == 6);
    let notice = s.app.notice.take().unwrap();
    assert!(notice.contains("1 of 5 clips couldn't be put back"), "{notice}");
    assert_eq!(std::fs::read(&before[1].file_path).unwrap(), b"another video", "never replaced");
    assert!(edit.exists());
    for (i, old) in before.iter().enumerate().filter(|(i, _)| *i != 1) {
        let now = s.app.clips.iter().find(|c| c.id == old.id).unwrap_or_else(|| panic!("{i} is back"));
        assert_eq!((&now.tags, &now.thumbnail_path, now.favorite), (&old.tags, &old.thumbnail_path, old.favorite));
    }
    assert!(s.find("4 clips put back").is_some());
}

#[test]
fn a_clip_restored_from_the_real_recycle_bin_is_whole() {
    let dir = tempdir().unwrap();
    let video = dir.path().join("Game").join("ace é.mp4");
    let details = FsLibraryStore::sidecar_path_for(&video);
    std::fs::create_dir(dir.path().join("Game")).unwrap();
    std::fs::write(&video, "video").unwrap();
    std::fs::write(&details, "details").unwrap();
    let recycled = [&video, &details].map(|file| Recycled {
        file: file.clone(),
        in_bin: metal_ui::recycle::recycle(file).unwrap(),
    });
    // An empty folder may have been tidied away.
    std::fs::remove_dir(dir.path().join("Game")).unwrap();
    put_back(&recycled).unwrap();
    assert_eq!(std::fs::read_to_string(&video).unwrap(), "video");
    assert_eq!(std::fs::read_to_string(&details).unwrap(), "details");
    for Recycled { in_bin, .. } in &recycled {
        let name = in_bin.file_name().unwrap().to_string_lossy().replacen("$R", "$I", 1);
        assert!(!in_bin.exists() && !in_bin.with_file_name(name).exists(), "nothing is left in the bin");
    }
    assert!(put_back(&recycled).is_err());
}

#[test]
fn copy_favorite_and_album_work_on_all_selected_clips() {
    let mut s = setup();
    s.key(Key::A, Modifiers::COMMAND);
    mute(&s.app.clips[1]);
    // An edit that can't be read counts as hiding something.
    std::fs::write(EditList::path_for(&s.app.clips[2].file_path), "broken").unwrap();
    s.click_text("Copy");
    assert_eq!(s.sent('c'), 4);
    let notice = s.app.notice.take().unwrap();
    assert!(notice.contains("2 of 6 clips weren't copied") && notice.contains("hidden or muted"), "{notice}");

    s.click_text("Favorite");
    assert!(s.app.store.list_clips().unwrap().iter().all(|c| c.favorite));
    s.click_text("Unfavorite");
    assert!(!s.app.store.list_clips().unwrap().iter().any(|c| c.favorite));

    s.click_text("Add to album");
    assert!(s.find("ADD 6 CLIPS TO ALBUM").is_some());
    s.click_text("ranked");
    assert!(s.app.store.list_clips().unwrap().iter().all(|c| c.tags.contains(&"ranked".to_owned())));
    assert!(s.find("6 clips added to ranked").is_some());
}

#[test]
fn clips_are_dropped_on_an_album_or_dragged_out_of_the_window() {
    let mut s = setup();
    let from = s.card(1);
    s.press(from);
    s.frame(vec![Event::PointerMoved(from + egui::vec2(30.0, 0.0))]);
    let album = s.find("ranked").expect("albums show while dragging");
    s.frame(vec![Event::PointerMoved(album)]);
    s.release(album);
    assert_eq!(s.app.clips[1].tags, ["ranked"]);
    assert_eq!((s.sent('d'), &s.app.route), (0, &ActiveRoute::Library));

    // All that's selected goes along, but for what has to stay here.
    s.key(Key::A, Modifiers::COMMAND);
    mute(&s.app.clips[2]);
    let from = s.card(1);
    s.press(from);
    s.frame(vec![Event::PointerMoved(from + egui::vec2(30.0, 0.0))]);
    let outside = Pos2::new(-40.0, 300.0);
    s.frame(vec![Event::PointerMoved(outside)]);
    assert_eq!(s.sent('d'), 5);
    assert!(s.app.notice.take().unwrap().contains("1 of 6 clips weren't dragged out"));
    // The button isn't up yet.
    s.frame(vec![Event::PointerMoved(outside - egui::vec2(9.0, 0.0))]);
    assert_eq!(s.sent('d'), 5, "only once");
    s.release(outside);

    // They come back over the window, and are let go of there.
    let file = Some(s.app.clips[0].file_path.clone());
    let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, s.size));
    let over = vec![egui::HoveredFile { path: file.clone(), ..Default::default() }];
    let dropped = vec![egui::DroppedFile { path: file, ..Default::default() }];
    for input in [
        RawInput { screen_rect, hovered_files: over, ..Default::default() },
        RawInput { screen_rect, dropped_files: dropped, ..Default::default() },
    ] {
        let out = s.ctx.run(input, |c| s.app.render_ui(c));
        let import = |s: &egui::epaint::ClippedShape| {
            matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "DROP TO IMPORT")
        };
        assert!(!out.shapes.iter().any(import));
    }
    assert!(s.app.jobs.list().is_empty() && s.app.notice.is_none(), "{:?}", s.app.notice);

    // Another program's window lies on top of ours.
    s.app.filter.selection.clear();
    s.app.jobs.desktop.over_another_window = || true;
    s.press(from);
    s.frame(vec![Event::PointerMoved(from + egui::vec2(30.0, 0.0))]);
    s.frame(vec![Event::PointerMoved(from + egui::vec2(40.0, 0.0))]);
    assert_eq!(s.sent('d'), 6);
}

/// Dropping it can't be tested without a real mouse.
#[test]
fn dragged_files_are_offered_as_a_list_of_files() {
    let dir = tempdir().unwrap();
    let files: Vec<PathBuf> = ["one/ace é.mp4", "two/1v5, clutch.mp4"]
        .map(|f| dir.path().join(f).components().collect())
        .into();
    for file in &files {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "video").unwrap();
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let data = files_as_data(&files).unwrap();
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let mut medium = data.GetData(&format).unwrap();
        let list = HDROP(medium.u.hGlobal.0);
        let mut found = Vec::new();
        for i in 0..DragQueryFileW(list, u32::MAX, None) {
            let mut name = [0u16; 1024];
            let len = DragQueryFileW(list, i, Some(&mut name)) as usize;
            found.push(PathBuf::from(String::from_utf16_lossy(&name[..len])));
        }
        ReleaseStgMedium(&mut medium);
        let real = |f: &PathBuf| std::fs::canonicalize(f).unwrap();
        assert_eq!(found.iter().map(real).collect::<Vec<_>>(), files.iter().map(real).collect::<Vec<_>>());
    }
}

#[test]
fn sorting_moves_clips_and_only_newest_has_the_big_picture() {
    let mut s = setup();
    // The clips below the newest are at least three hours old, which can be yesterday.
    let by_day = |s: &mut Setup| s.find("TODAY").or(s.find("YESTERDAY")).is_some();
    assert!(by_day(&mut s));
    s.ctx.memory_mut(|m| m.open_popup(egui::Id::new(SORT_MENU)));
    s.click_text("Longest first");
    assert_eq!(s.app.filter.sort, SortBy::Longest);
    assert!(!by_day(&mut s));
    s.frame(vec![]);
    let session = s.app.clips.iter().position(|c| c.is_full_recording).unwrap();
    assert!(s.card(session).y < 300.0, "the longest is first, right below the filters");
    s.app.filter.sort = SortBy::Game;
    assert!(s.find("APEX LEGENDS").unwrap().y < s.find("COUNTER-STRIKE 2").unwrap().y);
}

#[test]
fn a_clip_is_new_until_it_is_opened() {
    let s = setup();
    let new = |app: &MetalApp| app.clips.iter().filter(|c| c.is_new).count();
    let mut app = s.app;
    assert_eq!(new(&app), 2);
    let clip = app.clips.iter().find(|c| c.is_new).unwrap().clone();
    let details = FsLibraryStore::sidecar_path_for(&clip.file_path);
    assert!(std::fs::read_to_string(&details).unwrap().contains("\"is_new\": true"));
    app.open_clip_viewer(&clip.id);
    // Left out rather than `false`, as in the files that older versions wrote.
    assert!(!std::fs::read_to_string(&details).unwrap().contains("is_new"));
    app.refresh_library();
    assert_eq!(new(&app), 1);
}
