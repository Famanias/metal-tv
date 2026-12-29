//! What the library does with several clips at once, and undoing a delete.

use super::{ActiveRoute, MetalApp, OLDER_EXPORT};
use crate::jobs::Recycle;
use crate::recycle::{put_back, Recycled};
use crate::theme::{BG_SURFACE, BORDER_ACTIVE};
use crate::views::album_modal::AddingToAlbum;
use crate::views::details::ClipEdit;
use crate::views::library::{GroupAction, SEARCH_FIELD};
use crate::views::drive_card::count_clips;
use crate::widgets::{primary_button, CONTROL_H};
use egui::{vec2, Align2, Id, Key, Margin, Modifiers, Order, Stroke};
use metal_core::edit::EditList;
use metal_core::sounds::Sound;
use metal_core::library::FsLibraryStore;
use metal_core::models::ClipMetadata;
use metal_core::traits::LibraryStore;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc::{channel, TryRecvError};
use std::time::{Duration, Instant};

const MESSAGE_FOR: Duration = Duration::from_secs(8);

/// Something that went well, shown over the library for a moment.
pub struct Message {
    text: String,
    until: Instant,
    /// The files of each clip that Undo brings back.
    undo: Vec<Vec<Recycled>>,
}

impl Message {
    fn new(text: String) -> Self {
        Self { text, until: Instant::now() + MESSAGE_FOR, undo: Vec::new() }
    }
}

/// How deleting clips went.
#[derive(Default)]
pub struct Deleted {
    gone: Vec<(PathBuf, Vec<Recycled>)>,
    /// Why each of the others is still there.
    failed: Vec<String>,
}

fn delete_all(store: &FsLibraryStore, clips: &[ClipMetadata], recycle: Recycle) -> Deleted {
    let mut done = Deleted::default();
    for clip in clips {
        let moved = RefCell::new(Vec::new());
        let result = store.delete_clip(clip, &|file| {
            let in_bin = recycle(file)?;
            moved.borrow_mut().push(Recycled { file: file.to_path_buf(), in_bin });
            Ok(())
        });
        match result {
            Ok(()) => done.gone.push((clip.file_path.clone(), moved.into_inner())),
            Err(e) => done.failed.push(e.to_string()),
        }
    }
    done
}

impl MetalApp {
    pub(super) fn selected_clips(&self) -> Vec<ClipMetadata> {
        self.filter.selection.of(&self.clips).into_iter().cloned().collect()
    }

    fn clips_at(&self, files: &[PathBuf]) -> Vec<ClipMetadata> {
        self.clips.iter().filter(|c| files.contains(&c.file_path)).cloned().collect()
    }

    pub(super) fn apply_group_action(&mut self, action: GroupAction) {
        let clips = self.selected_clips();
        match action {
            GroupAction::Copy => self.copy_clips(&clips),
            GroupAction::Favorite => {
                let on = !clips.iter().all(|c| c.favorite);
                let changed: Vec<_> = clips.into_iter().filter(|c| c.favorite != on).collect();
                if self.edit_clips(&changed, &ClipEdit::Favorite(on)) && on {
                    self.play(Sound::Favorite);
                }
            }
            GroupAction::AddToAlbum => self.ask_for_album(&clips),
            GroupAction::Delete => self.ask_delete_selected = true,
        }
    }

    pub(super) fn ask_for_album(&mut self, clips: &[ClipMetadata]) {
        self.adding_to_album = Some(AddingToAlbum::new(clips.iter().map(|c| c.id.clone()).collect()));
    }

    /// Clips were dropped on an album, or on the button for a new one.
    pub(super) fn drop_on_album(&mut self, files: &[PathBuf], album: Option<String>) {
        let clips = self.clips_at(files);
        match album {
            Some(album) => self.add_to_album(&clips, album),
            None => self.ask_for_album(&clips),
        }
    }

    pub(super) fn add_to_album(&mut self, clips: &[ClipMetadata], album: String) {
        if self.edit_clips(clips, &ClipEdit::AddTag(album.clone())) {
            self.message = Some(Message::new(format!("{} added to {album}", count_clips(clips.len() as u32))));
        }
    }

    /// Makes the same change to each clip. Returns whether all of them were saved.
    fn edit_clips(&mut self, clips: &[ClipMetadata], edit: &ClipEdit) -> bool {
        let failed = clips.iter().filter(|c| !self.edit_clip(&c.id, edit.clone())).count();
        // One clip's own message says why.
        if failed > 0 && clips.len() > 1 {
            let why = self.notice.take().unwrap_or_default();
            self.notice = Some(format!("{failed} of {} clips weren't changed. {why}", clips.len()));
        }
        failed == 0
    }

    /// The files of these clips that may leave this PC, and what to tell the user about the rest.
    /// `done` is what happens to them.
    fn files_to_send(&self, clips: &[ClipMetadata], done: &str) -> (Vec<PathBuf>, Option<String>) {
        let outdated = |c: &ClipMetadata| FsLibraryStore::private_since(&c.file_path).is_some();
        if let [clip] = clips {
            let why = if outdated(clip) {
                Some(format!("{OLDER_EXPORT}, so it can't be {done}. Share the clip it came from instead."))
            } else {
                let why = self.private_in(clip);
                why.map(|why| format!("{why}, so the original can't be {done}. Use Share instead."))
            };
            if why.is_some() {
                return (Vec::new(), why);
            }
        }
        let (send, keep): (Vec<_>, Vec<_>) =
            clips.iter().partition(|c| !outdated(c) && self.private_in(c).is_none());
        let trimmed = |c: &&ClipMetadata| {
            EditList::load(&c.file_path).is_ok_and(|edit| edit.trim.is_some() && edit.segments.is_empty())
        };
        const WHY: &str = "because something in them is hidden or muted";
        let note = match (keep.len(), clips.len()) {
            (0, 1) => send.iter().any(trimmed).then(|| format!("The whole clip was {done}. Use Share for the trimmed one.")),
            (0, _) => send.iter().any(trimmed).then(|| format!("Whole clips were {done}. Use Share for a trimmed one.")),
            (left, all) if left == all => Some(format!("None of these clips can be {done}, {WHY}. Use Share instead.")),
            (left, all) => Some(format!("{left} of {all} clips weren't {done}, {WHY}. Use Share for those.")),
        };
        (send.into_iter().map(|c| c.file_path.clone()).collect(), note)
    }

    pub(super) fn copy_clips(&mut self, clips: &[ClipMetadata]) {
        let (files, note) = self.files_to_send(clips, "copied");
        self.notice = note;
        if files.is_empty() {
            return;
        }
        match (self.jobs.desktop.copy_files)(&files) {
            Err(e) => {
                self.notice = Some(e);
                self.play(Sound::Failed);
            }
            Ok(()) => {
                self.message = Some(Message::new(format!("{} copied", count_clips(files.len() as u32))));
                self.play(Sound::Copied);
            }
        }
    }

    pub(super) fn drag_out(&mut self, files: &[PathBuf]) {
        let (files, note) = self.files_to_send(&self.clips_at(files), "dragged out");
        self.notice = note;
        if !files.is_empty() {
            (self.jobs.desktop.drag_files)(&files);
            self.dragged_out = files;
        }
    }

    /// Moves clips to the Recycle Bin. One is done at once, more on another thread.
    pub(super) fn delete_clips(&mut self, mut clips: Vec<ClipMetadata>) {
        if self.deleting.is_some() {
            self.notice = Some("Wait until the other clips are deleted.".into());
            return;
        }
        let asked = clips.len();
        clips.retain(|c| !self.jobs.needs(&c.file_path));
        self.notice = match asked - clips.len() {
            0 => None,
            1 if asked == 1 => Some("Delete this clip once its export has finished.".into()),
            n => Some(format!("{n} of {asked} clips weren't deleted, because an export still needs them.")),
        };
        if clips.is_empty() {
            return;
        }
        // Release the file before removing it.
        self.player = None;
        self.hover.stop();
        let (tx, rx) = channel();
        let (store, recycle, one) = (self.store.clone(), self.jobs.desktop.recycle, clips.len() == 1);
        if !one {
            self.message = Some(Message::new(format!("Deleting {}...", count_clips(clips.len() as u32))));
        }
        std::thread::spawn(move || drop(tx.send(delete_all(&store, &clips, recycle))));
        if one {
            self.clips_deleted(rx.recv().unwrap_or_default());
        } else {
            self.deleting = Some(rx);
        }
    }

    fn poll_deleting(&mut self) {
        let done = match self.deleting.as_ref().map(|rx| rx.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(done) => done.unwrap_or_default(),
        };
        self.deleting = None;
        self.clips_deleted(done);
    }

    fn clips_deleted(&mut self, done: Deleted) {
        let (gone, failed) = (done.gone.len(), done.failed.len());
        if let Some(why) = done.failed.first() {
            self.notice = Some(match failed + gone {
                1 => format!("Couldn't delete clip: {why}"),
                all => {
                    let before = self.notice.take().map(|n| format!(" {n}")).unwrap_or_default();
                    format!("{failed} of {all} clips couldn't be deleted: {why}.{before}")
                }
            });
        }
        self.message = None;
        self.play(if failed == 0 { Sound::Deleted } else { Sound::Failed });
        if gone == 0 {
            return;
        }
        self.clips.retain(|c| !done.gone.iter().any(|(file, _)| *file == c.file_path));
        self.count_storage();
        self.reload_library();
        self.message = Some(Message {
            undo: done.gone.into_iter().map(|(_, files)| files).collect(),
            ..Message::new(format!("{} deleted", count_clips(gone as u32)))
        });
        let open = matches!(&self.route, ActiveRoute::Viewer(id) if self.clips.iter().any(|c| c.id == *id));
        if !open && self.route != ActiveRoute::Settings {
            self.show_prep_share = false;
            self.route = ActiveRoute::Library;
        }
    }

    pub fn undo_delete(&mut self) {
        let Some(message) = self.message.take_if(|m| !m.undo.is_empty()) else { return };
        let all = message.undo.len();
        let failed: Vec<_> = message.undo.iter().filter_map(|files| put_back(files).err()).collect();
        if let Some(why) = failed.first() {
            self.notice = Some(match all {
                1 => format!("The clip couldn't be put back: {why}."),
                _ => format!("{} of {all} clips couldn't be put back: {why}.", failed.len()),
            });
        }
        self.play(if failed.is_empty() { Sound::PutBack } else { Sound::Failed });
        if failed.len() < all {
            let back = count_clips((all - failed.len()) as u32);
            self.message = Some(Message::new(format!("{back} put back")));
            self.reload_library();
        }
    }

    /// The message over the library, with Undo after a delete.
    pub(super) fn show_message(&mut self, ctx: &egui::Context) {
        self.poll_deleting();
        if self.deleting.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        } else {
            self.message.take_if(|m| m.until <= Instant::now());
        }
        let Some(message) = self.message.as_ref().filter(|_| self.route == ActiveRoute::Library) else {
            return;
        };
        ctx.request_repaint_after(message.until.saturating_duration_since(Instant::now()));
        if self.filter.selection.is_dragging_clips() {
            return;
        }
        let undo = !message.undo.is_empty();
        let typing = ctx.memory(|m| m.has_focus(Id::new(SEARCH_FIELD)) || m.top_modal_layer().is_some());
        let mut clicked = undo && !typing && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
        // Above the exports that are running.
        let at = ctx.available_rect().center_bottom() - vec2(0.0, 20.0);
        egui::Area::new(Id::new("library_message"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(at)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_ACTIVE))
                    .corner_radius(4.0)
                    .inner_margin(Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_min_height(CONTROL_H);
                            ui.spacing_mut().item_spacing.x = 16.0;
                            ui.add(egui::Label::new(&message.text).extend());
                            clicked |= undo && primary_button(ui, "Undo").clicked();
                        });
                    });
            });
        if clicked {
            self.undo_delete();
        }
    }
}
