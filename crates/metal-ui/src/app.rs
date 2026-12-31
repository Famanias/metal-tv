use crate::albums::AlbumFolders;
use crate::audio_player::TrackMixer;
use crate::big_picture::BigPicture;
use crate::drive::DriveLink;
use crate::game_art::GameArt;
use crate::hover::{play_clip, HoverPreview};
use crate::ipc_client::{shut_down_recorder, start_recorder, BackgroundDaemonClient, DaemonIpcClient};
use crate::jobs::{Desktop, ExportJob, JobQueue, JobState, Then};
use crate::mic_test::{MicTestPhase, MicTester};
use crate::player::ClipPlayer;
use crate::save_frame::save_frame;
use crate::share::check_setup;
use crate::share::secrets::{Secret, SecretStore};
use crate::startup::{is_hidden, set_launch_on_startup, WindowMemory};
use crate::theme::{format_bytes, load_script_fonts, poster, BG_CANVAS, TEXT_PRIMARY};
use crate::tray::{TrayCommand, TrayHandle};
use crate::views::add_clip_modal::{show_add_clip_modal, AddClipAction};
use crate::views::album_modal::{show_album_modal, AddingToAlbum, AlbumAction};
use crate::views::delete_modal::{show_delete_modal, DeleteModalAction};
use crate::views::details::{add_tag, known_spelling, note_id, ClipEdit, DetailsAction};
use crate::views::drive_card::count_clips;
use crate::views::elevation_bar::{show_elevation_bar, ElevationBarAction};
use crate::views::empty_state::{show_empty_state, EmptyStateAction};
use crate::views::full_screen::{FullScreen, FIRST_CLIP, LAST_CLIP};
use crate::views::jobs::{show_jobs_strip, show_quit_modal, JobAction, QuitModalAction};
use crate::views::library::{
    get_or_load_thumbnail, show_library, shown_clips, LibraryAction, LibraryFilterState, LibraryTotals,
    Pictures,
};
use crate::views::prep_share::{show_prep_share_modal, PrepShareAction, SharePlatform};
use crate::views::rename_modal::{show_rename_modal, RenameModalAction, Renaming};
use crate::views::settings::{
    rail_width, show_settings, show_settings_rail, SettingsAction, SettingsSection, SettingsUiState,
};
use crate::views::shortcuts::show_shortcuts;
use crate::views::storage_modal::{show_storage_modal, StorageModalAction};
use crate::updates::{install_blocker, recorder_running, stop_recorder, Updates};
use crate::views::titlebar::{show_status, show_titlebar, Recorder, TitlebarAction, TitlebarPage, TITLEBAR_H};
use crate::views::update_bar::{show_update_bar, UpdateBarAction};
use crate::views::viewer::{clip_picture, show_viewer, ViewerAction, ViewerState};
use crate::win_shell::{
    launch_elevated_self, open_url, pick_folder_dialog, pick_videos_dialog,
    reveal_in_explorer, spawn_sibling_daemon,
};
use crate::widgets::keys_are_free;
use crate::window_resize::handle_window_resize;
use metal_cloud::state::{state_path, CloudState};
use metal_core::config::{default_config_path, AppConfig};
use metal_core::voice_match::print_path;
use metal_core::edit::{
    blur_presets_path, load_blur_presets, original_is_shareable, save_blur_presets, BlurPreset,
    EditList, FrameShape,
};
use metal_core::hotkeys::key_problem;
use metal_core::ipc::IpcRequest;
use metal_core::library::{protected_bytes, FsLibraryStore};
use metal_core::models::{CaptureStatus, ClipMetadata, ExportRequest, ExportTarget};
use metal_core::share::ShareService;
use metal_core::sounds::{Sound, SoundSettings};
use metal_core::moments::{add_bookmark, remove_bookmark, rename_bookmark, FROM_APP};
use metal_core::traits::LibraryStore;
use metal_ffmpeg::animation::AnimationFormat;
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ffmpeg::import::is_video;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::probe::probe_media;
use metal_ffmpeg::thumbnail::{drop_stale_thumbnail, generate_thumbnail};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod clips;
use clips::{Deleted, Message};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveRoute {
    Library,
    Viewer(String),
    Settings,
}

pub type FolderPickerHook = Box<dyn Fn(Option<&std::path::Path>) -> Result<Option<PathBuf>, String>>;

/// Copies what was read from the video file, and nothing the user can edit.
fn copy_file_details(to: &mut ClipMetadata, from: &ClipMetadata) {
    to.duration_secs = from.duration_secs;
    to.width = from.width;
    to.height = from.height;
    to.fps = from.fps;
    to.size_bytes = from.size_bytes;
    to.tracks.clone_from(&from.tracks);
    to.thumbnail_path.clone_from(&from.thumbnail_path);
}

/// The moment a clip's thumbnail shows until another one is chosen.
pub fn usual_moment(duration_secs: f64) -> f64 {
    (duration_secs * 0.1).clamp(0.5, 3.0).min(duration_secs * 0.5)
}

const THUMBNAIL_CHANGED: &str = "Thumbnail changed";
const OLDER_EXPORT: &str = "Something in this export was hidden or muted since it was made";

/// A thumbnail that was made for the open clip.
struct MadeThumbnail {
    video: PathBuf,
    /// Whether the user clicked for it, and waits to hear how it went.
    asked: bool,
    result: Result<(), String>,
}

pub struct MetalApp {
    /// As shown on the settings page, where changes wait for its button.
    pub config: AppConfig,
    /// The settings without the changes that are still waiting.
    pub saved_config: AppConfig,
    pub config_path: PathBuf,
    pub store: FsLibraryStore,
    pub ipc: BackgroundDaemonClient,
    pub daemon_online: bool,
    pub status: CaptureStatus,
    pub clips: Vec<ClipMetadata>,
    pub used_bytes: u64,
    /// The part of `used_bytes` the storage limit applies to: clips Metal TV made.
    pub capped_bytes: u64,
    /// The part of `capped_bytes` that may not be deleted.
    pub protected_bytes: u64,
    /// Something that went wrong away from any screen that could show it.
    pub notice: Option<String>,
    reload_rx: Option<std::sync::mpsc::Receiver<Vec<ClipMetadata>>>,
    pub route: ActiveRoute,
    pub filter: LibraryFilterState,
    pub viewer: Option<ViewerState>,
    pub settings_ui: SettingsUiState,
    pub share_platform: SharePlatform,
    pub share_status: Option<String>,
    pub show_storage_modal: bool,
    pub show_prep_share: bool,
    pub show_add_clip: bool,
    pub blur_presets: Vec<BlurPreset>,
    pub renaming: Option<Renaming>,
    pub adding_to_album: Option<AddingToAlbum>,
    /// Clip waiting on the delete confirmation.
    pub pending_delete: Option<String>,
    /// The same for every selected clip.
    pub ask_delete_selected: bool,
    deleting: Option<std::sync::mpsc::Receiver<Deleted>>,
    message: Option<Message>,
    /// The files that were last dragged out of the window. They may come back in.
    dragged_out: Vec<PathBuf>,
    /// The daemon's `library_version` this list of clips reflects.
    pub library_version: u64,
    /// Clips renamed on the phone whose files couldn't be renamed.
    keep_names: HashSet<String>,
    pub thumbs: HashMap<PathBuf, egui::TextureHandle>,
    big_picture: BigPicture,
    game_art: GameArt,
    pub hover: HoverPreview,
    album_folders: AlbumFolders,
    /// The window is in the tray, so nothing is drawn that takes memory.
    hidden: bool,
    was_focused: bool,
    /// The clips changed, so one may have a title in a script whose font isn't loaded yet.
    new_titles: bool,
    pub player: Option<ClipPlayer>,
    pub enrich_rx: Option<std::sync::mpsc::Receiver<ClipMetadata>>,
    thumbnail_rx: Option<std::sync::mpsc::Receiver<MadeThumbnail>>,
    /// When the viewer said the thumbnail was changed.
    thumbnail_said: Option<Instant>,
    pub jobs: JobQueue,
    exports_seen: u64,
    pub secrets: SecretStore,
    pub drive: DriveLink,
    /// Service `share_problem` and `secret_saved` were looked up for.
    share_service: ShareService,
    /// What still has to be set up before uploading.
    pub share_problem: Option<String>,
    /// Asking whether to quit, as that would lose something.
    pub ask_quit: bool,
    /// Quitting: close once the jobs have stopped, or by then.
    quit_by: Option<Instant>,
    pub folder_picker_rx: Option<std::sync::mpsc::Receiver<Result<Option<PathBuf>, String>>>,
    pub folder_picker_hook: Option<FolderPickerHook>,
    videos_rx: Option<std::sync::mpsc::Receiver<Result<Vec<PathBuf>, String>>>,
    pub mic_test: MicTester,
    pub mixer: Arc<TrackMixer>,
    pub tray: TrayHandle,
    pub updates: Updates,
    pub window: Option<WindowMemory>,
    elevation_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    dismissed_elevated_target: Option<String>,
    pub full_screen: FullScreen,
    pub show_shortcuts: bool,
    /// The clips as the library last showed the open one among them, by ID.
    order: Vec<String>,
    /// The picture that was saved last, until its message goes.
    pub saved_picture: Option<(PathBuf, Instant)>,
    picture_rx: Option<std::sync::mpsc::Receiver<Result<PathBuf, String>>>,
}

/// The nearest clip before (-1) or after (1) `id` that's still there.
fn neighbour(order: &[String], clips: &[ClipMetadata], id: &str, by: isize) -> Option<String> {
    let at = order.iter().position(|other| other == id)?;
    let there = |id: &&String| clips.iter().any(|c| c.id == **id);
    let found = if by < 0 { order[..at].iter().rev().find(there) } else { order[at + 1..].iter().find(there) };
    found.cloned()
}

/// A clip copied in Explorer has the ID of the original, so what's done to one would be done to the
/// other. The oldest file keeps the ID, as in the recorder's uploader.
fn tell_copies_apart(clips: &mut [ClipMetadata]) {
    let mut same: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, clip) in clips.iter().enumerate() {
        same.entry(clip.id.clone()).or_default().push(i);
    }
    for mut copies in same.into_values().filter(|c| c.len() > 1) {
        copies.sort_by_cached_key(|i| {
            let file = &clips[*i].file_path;
            (std::fs::metadata(file).and_then(|m| m.created()).ok(), file.clone())
        });
        for i in copies.into_iter().skip(1) {
            clips[i].id = uuid::Uuid::new_v4().to_string();
        }
    }
}

const UNSAVED_SETTINGS: &str = "Your changes in Settings aren't saved yet";

impl MetalApp {
    pub fn new(clips_dir_override: Option<PathBuf>) -> Self {
        let isolated = clips_dir_override.is_some();
        let config_path = clips_dir_override
            .as_ref()
            .map(|dir| dir.join("config.toml"))
            .unwrap_or_else(default_config_path);
        let secrets = match &clips_dir_override {
            Some(dir) => SecretStore::named(&format!("MetalTV-isolated/{}", dir.display())),
            None => SecretStore::new(),
        };
        let drive = DriveLink::new(&config_path, &secrets);
        let (mut config, unreadable) = AppConfig::load_or_recover(&config_path);
        if let Some(dir) = clips_dir_override {
            config.clips_dir = dir;
        }
        let saved_config = config.clone();
        let store = FsLibraryStore::new(config.clips_dir.clone());
        let tray = if isolated {
            TrayHandle::disabled()
        } else {
            TrayHandle::try_create(&config.clip_hotkey, &config.record_hotkey)
        };

        let mut app = Self {
            config,
            saved_config,
            config_path,
            store,
            ipc: if isolated {
                BackgroundDaemonClient::disabled()
            } else {
                BackgroundDaemonClient::default()
            },
            daemon_online: false,
            status: CaptureStatus::default(),
            clips: Vec::new(),
            used_bytes: 0,
            capped_bytes: 0,
            protected_bytes: 0,
            notice: None,
            reload_rx: None,
            route: ActiveRoute::Library,
            filter: LibraryFilterState::default(),
            viewer: None,
            settings_ui: SettingsUiState::default(),
            share_platform: SharePlatform::Discord,
            share_status: None,
            show_storage_modal: false,
            show_prep_share: false,
            show_add_clip: false,
            blur_presets: Vec::new(),
            renaming: None,
            adding_to_album: None,
            pending_delete: None,
            ask_delete_selected: false,
            deleting: None,
            message: None,
            dragged_out: Vec::new(),
            library_version: 0,
            keep_names: HashSet::new(),
            thumbs: HashMap::new(),
            big_picture: BigPicture::default(),
            game_art: GameArt::default(),
            hover: HoverPreview::default(),
            album_folders: AlbumFolders::default(),
            hidden: false,
            was_focused: true,
            new_titles: false,
            player: None,
            enrich_rx: None,
            thumbnail_rx: None,
            thumbnail_said: None,
            jobs: JobQueue::new(secrets.clone(), Desktop::default()),
            exports_seen: 0,
            drive,
            secrets,
            share_service: ShareService::Off,
            share_problem: None,
            ask_quit: false,
            quit_by: None,
            folder_picker_rx: None,
            folder_picker_hook: None,
            videos_rx: None,
            mic_test: MicTester::new(),
            mixer: TrackMixer::new(),
            tray,
            updates: if isolated {
                Updates::new(None)
            } else {
                Updates::from_release_feed()
            },
            window: None,
            elevation_rx: None,
            dismissed_elevated_target: None,
            full_screen: FullScreen::default(),
            show_shortcuts: false,
            order: Vec::new(),
            saved_picture: None,
            picture_rx: None,
        };
        if let Some(backup) = unreadable {
            app.settings_ui.feedback_message = Some(format!(
                "Your settings couldn't be read, so defaults are in use. The old file is at {}",
                backup.display()
            ));
            app.route = ActiveRoute::Settings;
        }
        app.settings_ui.voice_taught = print_path(&app.config_path).exists();
        match load_blur_presets(&blur_presets_path(&app.config_path)) {
            Ok(presets) => app.blur_presets = presets,
            Err(_) => {
                // The next save would replace it, so keep the unreadable one.
                let path = blur_presets_path(&app.config_path);
                let _ = std::fs::rename(&path, path.with_extension("unreadable.json"));
            }
        }
        app.refresh_library();
        app.refresh_share();
        app
    }

    /// Probes real duration/dimensions and generates thumbnails in background for any clip
    /// missing a `.meta.json` duration or `.thumb.jpg`, or whose thumbnail doesn't follow its edit
    /// file, saving sidecars so next launch is instant.
    pub fn start_library_enrichment(&mut self) {
        let clips = self.clips.clone();
        let root = self.config.clips_dir.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.enrich_rx = Some(rx);

        std::thread::spawn(move || {
            FsLibraryStore::new(root.clone()).link_old_exports(&clips);
            let pending: Vec<ClipMetadata> = clips
                .into_iter()
                .filter_map(|mut c| {
                    let thumb = FsLibraryStore::thumbnail_path_for(&c.file_path);
                    if drop_stale_thumbnail(&c.file_path, &thumb) {
                        c.thumbnail_path = None;
                        // Off the screen now, whether or not a new one can be made.
                        let _ = tx.send(c.clone());
                    }
                    let missing = c.duration_secs <= 0.0
                        || c.thumbnail_path.as_ref().is_none_or(|p| !p.exists());
                    missing.then_some(c)
                })
                .collect();
            if pending.is_empty() {
                return;
            }
            let Ok(paths) = discover_ffmpeg() else {
                return;
            };
            let store = FsLibraryStore::new(root);
            let Ok(job) = JobObject::new() else { return };
            for mut clip in pending {
                let mut changed = false;
                if clip.duration_secs <= 0.0 {
                    if let Ok(probe) = probe_media(&paths, &clip.file_path) {
                        if probe.duration_secs > 0.0 {
                            clip.duration_secs = probe.duration_secs;
                            clip.width = probe.width;
                            clip.height = probe.height;
                            clip.fps = probe.fps;
                            clip.tracks = probe.tracks;
                            clip.size_bytes = probe.size_bytes;
                            changed = true;
                        }
                    }
                }
                let thumb_path = FsLibraryStore::thumbnail_path_for(&clip.file_path);
                if !thumb_path.exists() && clip.duration_secs > 0.0 {
                    let seek = usual_moment(clip.duration_secs);
                    if generate_thumbnail(&paths, &job, &clip.file_path, &thumb_path, seek).is_ok() {
                        clip.thumbnail_path = Some(thumb_path);
                        changed = true;
                    }
                } else if thumb_path.exists() && clip.thumbnail_path.is_none() {
                    clip.thumbnail_path = Some(thumb_path);
                    changed = true;
                }
                if changed {
                    // The clip may have been edited or deleted since the library was read.
                    let _ = store.update_clip(&clip.file_path, |saved| {
                        saved.id.clone_from(&clip.id);
                        copy_file_details(saved, &clip);
                    });
                    if tx.send(clip).is_err() {
                        // A newer reload has taken over.
                        break;
                    }
                }
            }
        });
    }

    /// Makes the open clip's thumbnail again once another moment was chosen or other parts are
    /// hidden, on another thread. While parts are being hidden it waits until that's finished.
    fn keep_thumbnail(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.thumbnail_rx {
            let made = match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                made => made.ok(),
            };
            self.thumbnail_rx = None;
            if let Some(made) = made {
                self.show_made_thumbnail(made);
            }
        }
        let Some(vs) = self.viewer.as_mut() else { return };
        if self.thumbnail_said.is_some_and(|at| at.elapsed() > Duration::from_secs(4)) {
            self.thumbnail_said = None;
            vs.status_message.take_if(|m| m == THUMBNAIL_CHANGED);
        }
        let now = (vs.edit.blur.clone(), vs.edit.thumbnail_at);
        let hiding = vs.blur.open && matches!(self.route, ActiveRoute::Viewer(_));
        let asked = vs.thumbnail_of.is_none();
        if vs.thumbnail_of.as_ref() == Some(&now) || (hiding && !asked) {
            return;
        }
        let Some(clip) = self.clips.iter().find(|c| c.id == vs.clip_id) else { return };
        let (video, seek, chosen) = (clip.file_path.clone(), usual_moment(clip.duration_secs), now.1);
        vs.thumbnail_of = Some(now);
        let (tx, rx) = std::sync::mpsc::channel();
        self.thumbnail_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let thumb = FsLibraryStore::thumbnail_path_for(&video);
            let make = || {
                let paths = discover_ffmpeg().map_err(|e| e.to_string())?;
                let job = JobObject::new().map_err(|e| e.to_string())?;
                generate_thumbnail(&paths, &job, &video, &thumb, seek).map_err(|e| e.to_string())?;
                match EditList::load(&video) {
                    Ok(edit) if edit.thumbnail_at == chosen => Ok(()),
                    _ => Err("your choice couldn't be saved".to_owned()),
                }
            };
            let result = make();
            if result.is_err() {
                drop_stale_thumbnail(&video, &thumb);
            }
            let _ = tx.send(MadeThumbnail { video, asked, result });
            ctx.request_repaint();
        });
    }

    fn show_made_thumbnail(&mut self, made: MadeThumbnail) {
        let thumb = FsLibraryStore::thumbnail_path_for(&made.video);
        self.thumbs.remove(&thumb);
        let clip = self.clips.iter_mut().find(|c| c.file_path == made.video);
        let open = clip.and_then(|clip| {
            clip.thumbnail_path = thumb.exists().then_some(thumb);
            self.viewer.as_mut().filter(|vs| vs.clip_id == clip.id)
        });
        let Some(vs) = open else {
            // Renamed or left in the meantime. The scan makes what's still missing.
            self.reload_library();
            return;
        };
        if made.asked {
            self.thumbnail_said = Some(Instant::now());
            vs.status_message = Some(match made.result {
                Ok(()) => THUMBNAIL_CHANGED.into(),
                Err(e) => format!("Couldn't change the thumbnail: {e}"),
            });
        }
    }

    /// Reads the library now, holding up the window until it's done.
    pub fn refresh_library(&mut self) {
        self.store = FsLibraryStore::new(self.config.clips_dir.clone());
        self.reload_rx = None;
        let clips = self.store.list_clips().unwrap_or_default();
        self.set_clips(clips);
    }

    /// Reads the library on another thread. Replaces a reload already under way, whose results
    /// could be out of date.
    pub fn reload_library(&mut self) {
        self.store = FsLibraryStore::new(self.config.clips_dir.clone());
        let store = FsLibraryStore::new(self.config.clips_dir.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        self.reload_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(store.list_clips().unwrap_or_default());
        });
    }

    fn set_clips(&mut self, mut clips: Vec<ClipMetadata>) {
        // A clip without saved details gets a new id on every scan. Keep the known one, or an
        // open viewer would lose its clip.
        let known: HashMap<&PathBuf, &String> =
            self.clips.iter().map(|c| (&c.file_path, &c.id)).collect();
        for clip in &mut clips {
            if let Some(id) = known.get(&clip.file_path) {
                clip.id.clone_from(id);
            }
        }
        // The pictures of clips that were edited on the phone since the last time are other ones now.
        let edited: HashMap<&PathBuf, _> =
            self.clips.iter().map(|c| (&c.file_path, c.changed.get("edit"))).collect();
        for clip in &clips {
            if edited.get(&clip.file_path).is_some_and(|before| *before != clip.changed.get("edit")) {
                self.thumbs.remove(&FsLibraryStore::thumbnail_path_for(&clip.file_path));
            }
        }
        tell_copies_apart(&mut clips);
        self.clips = clips;
        self.new_titles = true;
        self.count_storage();
        self.album_folders.follow(&self.config.clips_dir, &self.clips);
        self.start_library_enrichment();
        self.follow_order();
        self.follow_phone();
    }

    /// Finishes what the recorder leaves to the app after changes from the phone: only the app knows
    /// which files it's using.
    fn follow_phone(&mut self) {
        if matches!(&self.route, ActiveRoute::Viewer(id) if !self.clips.iter().any(|c| c.id == *id)) {
            // The open clip was deleted.
            self.player = None;
            self.viewer = None;
            self.show_prep_share = false;
            self.route = ActiveRoute::Library;
        }
        if matches!(self.route, ActiveRoute::Viewer(_)) {
            self.follow_edit();
            return;
        }
        let can = |c: &&ClipMetadata| {
            c.rename_file && !self.keep_names.contains(&c.id) && !self.jobs.needs(&c.file_path)
        };
        let renamed = self.clips.iter().filter(can);
        let renamed: Vec<(String, String)> = renamed.map(|c| (c.id.clone(), c.title.clone())).collect();
        for (id, title) in renamed {
            // If it doesn't work, the clip has its new title anyway. Trying again can wait for the
            // next start.
            let notice = self.notice.take();
            if !self.edit_clip(&id, ClipEdit::Title(title)) {
                self.keep_names.insert(id);
            }
            self.notice = notice;
        }
    }

    /// Shows what the phone made of the open clip, unless it's being edited here: then the edit that
    /// is saved last wins.
    fn follow_edit(&mut self) {
        let Some(vs) = self.viewer.as_mut().filter(|vs| !vs.edit_failed && vs.drag.is_none()) else { return };
        let Some(clip) = self.clips.iter().find(|c| c.id == vs.clip_id).cloned() else { return };
        let Ok(edit) = EditList::load(&clip.file_path) else { return };
        let kept = vs.saved_edit.as_ref().is_some_and(|saved| *saved == vs.edit_to_save(&clip));
        if !kept || vs.saved_edit.as_ref() == Some(&edit) {
            return;
        }
        vs.take_over(&clip, edit, &self.clips);
        self.open_player(&clip);
    }

    /// Follows what the library shows. A clip that no longer fits the filter since it was opened
    /// keeps its place.
    fn follow_order(&mut self) {
        let Some(open) = &self.viewer else { return };
        let shown = shown_clips(&self.clips, &self.filter, &self.drive);
        if shown.iter().any(|c| c.id == open.clip_id) {
            self.order = shown.into_iter().map(|c| c.id.clone()).collect();
        }
    }

    /// Whether there's a clip before and after the open one.
    fn ends(&self) -> (bool, bool) {
        let id = self.viewer.as_ref().map_or("", |vs| &vs.clip_id);
        let there = |by| neighbour(&self.order, &self.clips, id, by).is_some();
        (there(-1), there(1))
    }

    /// Opens the clip before (-1) or after (1) the open one.
    fn open_other_clip(&mut self, ctx: &egui::Context, by: isize) {
        let Some(vs) = self.viewer.as_mut() else { return };
        let Some(id) = neighbour(&self.order, &self.clips, &vs.clip_id, by) else {
            vs.say(ctx, if by < 0 { FIRST_CLIP } else { LAST_CLIP });
            return;
        };
        let uncovered = self.uncovered().map(str::to_owned);
        self.open_clip_viewer(&id);
        self.filter.selected_clip_id = Some(id);
        // The thumbnail of the clip that was left may show what's hidden by now, and only the open
        // clip's is made again. The scan makes the missing ones.
        if let Some(left) = self.clips.iter_mut().find(|c| Some(&c.id) == uncovered.as_ref()) {
            let thumb = FsLibraryStore::thumbnail_path_for(&left.file_path);
            let _ = std::fs::remove_file(&thumb);
            left.thumbnail_path = None;
            self.thumbs.remove(&thumb);
            self.reload_library();
        }
    }

    /// Saves what's on screen as a picture, on another thread.
    fn save_picture(&mut self, ctx: &egui::Context) {
        let open = self.viewer.as_ref().zip(self.player.as_ref()).filter(|_| self.picture_rx.is_none());
        let Some((vs, player)) = open else { return };
        let game = self.clips.iter().find(|c| c.id == vs.clip_id).map_or("", |c| &c.game).to_owned();
        let (timeline, at) = ((*player.timeline()).clone(), vs.playhead_secs);
        let (library, ctx) = (self.config.clips_dir.clone(), ctx.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        self.picture_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(save_frame(timeline, at, &library, &game));
            ctx.request_repaint();
        });
    }

    fn poll_picture(&mut self, ctx: &egui::Context) {
        const SAID_FOR: Duration = Duration::from_secs(12);
        // In full screen its message can't be seen yet.
        if let Some((_, at)) = self.saved_picture.as_mut().filter(|_| self.full_screen.is_on()) {
            *at = Instant::now();
        }
        self.saved_picture.take_if(|(_, at)| at.elapsed() > SAID_FOR);
        let Some(result) = self.picture_rx.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        self.picture_rx = None;
        let said = match result {
            Ok(path) => {
                self.saved_picture = Some((path, Instant::now()));
                self.play(Sound::Screenshot);
                "Picture saved in Screenshots"
            }
            Err(e) => {
                self.notice = Some(format!("The picture couldn't be saved: {e}"));
                self.play(Sound::Failed);
                "The picture couldn't be saved"
            }
        };
        if let Some(vs) = self.viewer.as_mut() {
            vs.say(ctx, said);
        }
    }

    fn count_storage(&mut self) {
        self.used_bytes = self.clips.iter().map(|c| c.size_bytes).sum();
        let ours = self.clips.iter().filter(|c| c.made_by_us);
        self.capped_bytes = ours.map(|c| c.size_bytes).sum();
        self.protected_bytes = protected_bytes(&self.clips);
    }

    /// Saves what was typed in the notes box, if it isn't saved yet.
    fn keep_note(&mut self) {
        let Some(vs) = self.viewer.as_ref().filter(|vs| vs.note_draft != vs.note_saved) else {
            return;
        };
        let (id, note) = (vs.clip_id.clone(), vs.note_draft.clone());
        let saved = self.edit_clip(&id, ClipEdit::Note(note.clone()));
        if let Some(vs) = self.viewer.as_mut() {
            vs.note_failed = !saved;
            if saved {
                vs.note_saved = note;
            }
        }
    }

    /// Makes a change the user asked for, on disk first and then in the list. Returns whether it
    /// was saved.
    pub fn edit_clip(&mut self, clip_id: &str, edit: ClipEdit) -> bool {
        let Some(idx) = self.clips.iter().position(|c| c.id == clip_id) else {
            return false;
        };
        let path = self.clips[idx].file_path.clone();
        if matches!(edit, ClipEdit::Title(_)) {
            if self.jobs.needs(&path) {
                self.notice = Some("Rename this clip once its export has finished.".into());
                return false;
            }
            self.keep_edit();
        }
        let result = if let ClipEdit::Title(title) = &edit {
            // Release the file before renaming it. The viewer opens it again on the next frame.
            self.player = None;
            self.store.rename_clip(&self.clips[idx], title)
        } else {
            let edit = match edit {
                ClipEdit::AddTag(tag) => ClipEdit::AddTag(known_spelling(&self.clips, &tag)),
                edit => edit,
            };
            self.store.update_clip(&path, |c| {
                c.id = clip_id.to_owned();
                match edit {
                    ClipEdit::Favorite(on) => c.favorite = on,
                    ClipEdit::Note(note) => c.note = note,
                    ClipEdit::AddTag(tag) => add_tag(&mut c.tags, &tag),
                    ClipEdit::RemoveTag(tag) => c.tags.retain(|t| *t != tag),
                    ClipEdit::AddBookmark(at) => {
                        add_bookmark(&mut c.events, at, FROM_APP, "");
                    }
                    ClipEdit::RenameBookmark(at, name) => {
                        rename_bookmark(&mut c.events, at, &name);
                    }
                    ClipEdit::RemoveBookmark(at) => {
                        remove_bookmark(&mut c.events, at);
                    }
                    ClipEdit::Title(_) => {}
                }
            })
        };
        let failed = match result {
            Ok(saved) => {
                if let Some(vs) = self.viewer.as_mut().filter(|vs| vs.clip_id == clip_id) {
                    for edit in vs.undo.iter_mut().chain(&mut vs.saved_edit).chain([&mut vs.edit]) {
                        edit.replace_source(&path, &saved.file_path);
                    }
                }
                self.clips[idx] = saved;
                self.new_titles = true;
                self.count_storage();
                self.album_folders.follow(&self.config.clips_dir, &self.clips);
                false
            }
            Err(e) => {
                self.notice = Some(format!("Couldn't save the change: {e}"));
                true
            }
        };
        // A reload already under way may have read this clip before the change.
        if failed || self.reload_rx.is_some() {
            self.reload_library();
        }
        !failed
    }

    pub fn open_clip_viewer(&mut self, clip_id: &str) {
        self.keep_note();
        self.keep_edit_for_good();
        if let Some(idx) = self.clips.iter().position(|c| c.id == clip_id) {
            // If duration hasn't been probed yet, probe immediately so Viewer never loops at 0.2s/0.5s
            if self.clips[idx].duration_secs <= 0.0 {
                if let Ok(paths) = discover_ffmpeg() {
                    if let Ok(probe) = probe_media(&paths, &self.clips[idx].file_path) {
                        if probe.duration_secs > 0.0 {
                            self.clips[idx].duration_secs = probe.duration_secs;
                            self.clips[idx].width = probe.width;
                            self.clips[idx].height = probe.height;
                            self.clips[idx].fps = probe.fps;
                            self.clips[idx].tracks = probe.tracks;
                            let probed = self.clips[idx].clone();
                            let _ = self.store.update_clip(&probed.file_path, |saved| {
                                saved.id.clone_from(&probed.id);
                                copy_file_details(saved, &probed);
                            });
                        }
                    }
                }
            }
            self.no_longer_new(idx);
            let clip = self.clips[idx].clone();
            let mut viewer = ViewerState::for_clip(&clip);
            match EditList::load(&clip.file_path) {
                Ok(edit) => {
                    viewer.restore(edit.clone(), &self.clips);
                    viewer.saved_edit = Some(edit);
                }
                Err(_) => {
                    viewer.saved_edit = None;
                    viewer.status_message = Some(
                        "This clip's saved edit can't be read, so it can't be shared until you \
                         hide the parts again."
                            .into(),
                    );
                }
            }
            viewer.thumbnail_of = Some((viewer.edit.blur.clone(), viewer.edit.thumbnail_at));
            self.viewer = Some(viewer);
            self.follow_order();
            self.open_player(&clip);
            self.route = ActiveRoute::Viewer(clip.id);
        }
    }

    fn no_longer_new(&mut self, idx: usize) {
        let clip = &mut self.clips[idx];
        if std::mem::take(&mut clip.is_new) {
            // If it can't be saved, it's only new again the next time.
            let _ = self.store.update_clip(&clip.file_path, |saved| saved.is_new = false);
            // It may have read this clip before that.
            if self.reload_rx.is_some() {
                self.reload_library();
            }
        }
    }

    /// Does what was picked on a clip in the library.
    fn apply_library_action(&mut self, action: LibraryAction) {
        match action {
            LibraryAction::OpenClip(id) => self.open_clip_viewer(&id),
            LibraryAction::ToggleFavorite(id) => {
                let on = self.clips.iter().any(|c| c.id == id && !c.favorite);
                if self.edit_clip(&id, ClipEdit::Favorite(on)) && on {
                    self.play(Sound::Favorite);
                }
            }
            LibraryAction::Trim(id) => {
                self.open_clip_viewer(&id);
                let clip = self.clips.iter().find(|c| c.id == id);
                if let Some((clip, vs)) = clip.zip(self.viewer.as_mut()) {
                    vs.start_editing(clip);
                }
            }
            LibraryAction::Share(id) => {
                self.open_clip_viewer(&id);
                self.open_share();
            }
            LibraryAction::Copy(id) => {
                let clip = self.clips.iter().find(|c| c.id == id).cloned();
                self.copy_clips(clip.as_slice());
            }
            LibraryAction::ShowInFolder(id) => {
                let Some(clip) = self.clips.iter().find(|c| c.id == id) else { return };
                let private = match self.private_in(clip) {
                    _ if FsLibraryStore::private_since(&clip.file_path).is_some() => {
                        Some(format!("{OLDER_EXPORT}. To send it, share the clip it came from."))
                    }
                    why => why.map(|why| {
                        format!("{why}, but this is the original with everything in it. Use Share to send it.")
                    }),
                };
                self.notice = (self.jobs.desktop.show_file)(&clip.file_path).err().or(private);
            }
            LibraryAction::Rename(id) => {
                let title = self.clips.iter().find(|c| c.id == id).map(|c| c.title.clone());
                self.renaming = title.map(|title| Renaming::new(id, title));
            }
            LibraryAction::AddToAlbum(id) => {
                self.adding_to_album = Some(AddingToAlbum::new(vec![id]));
            }
            LibraryAction::UploadToDrive(id) => {
                let Some(clip) = self.clips.iter().find(|c| c.id == id) else { return };
                let path = clip.file_path.clone();
                // Other people's videos get a new ID on every scan until it's saved.
                if !FsLibraryStore::sidecar_path_for(&path).exists() {
                    let _ = self.store.update_clip(&path, |saved| saved.id = id);
                }
                self.drive.upload(&self.ipc, path);
            }
            LibraryAction::Delete(id) => self.pending_delete = Some(id),
            LibraryAction::Selected(action) => self.apply_group_action(action),
            LibraryAction::Dropped(files, album) => self.drop_on_album(&files, album),
            LibraryAction::DragOut(files) => self.drag_out(&files),
            LibraryAction::OpenStorageModal => self.show_storage_modal = true,
            LibraryAction::Import => self.pick_videos(),
            LibraryAction::Pick(_) | LibraryAction::None => {}
        }
    }

    fn open_share(&mut self) {
        self.show_prep_share = true;
        self.share_status = None;
        self.refresh_share();
    }

    fn open_player(&mut self, clip: &ClipMetadata) {
        if let Some(vs) = &self.viewer {
            let timeline = vs.timeline(clip, &self.clips);
            let mixer = Arc::clone(&self.mixer);
            let mut player = ClipPlayer::open(clip.file_path.clone(), timeline, mixer);
            if !vs.playing {
                player.show(vs.playhead_secs);
            }
            self.player = Some(player);
        }
    }

    /// Saves the open clip's edit if that hasn't happened yet, like halfway through a drag.
    fn keep_edit(&mut self) {
        let open = self.viewer.as_ref().map(|vs| &vs.clip_id);
        let clip = self.clips.iter().find(|c| Some(&c.id) == open).cloned();
        if let Some(clip) = clip {
            self.save_edit(&clip);
        }
    }

    /// The same, before the clip is let go of. If saving failed earlier it's tried once more:
    /// nothing else remembers what was hidden.
    fn keep_edit_for_good(&mut self) {
        if self.viewer.as_ref().is_some_and(|vs| vs.edit_failed) {
            let open = self.viewer.as_ref().map(|vs| &vs.clip_id);
            let clip = self.clips.iter().find(|c| Some(&c.id) == open).cloned();
            if let Some((clip, vs)) = clip.zip(self.viewer.as_mut()) {
                match self.store.save_edit(&clip.file_path, &clip.id, &vs.edit_to_save(&clip)) {
                    Ok(()) => vs.edit_failed = false,
                    Err(e) => {
                        self.notice = Some(format!(
                            "Your edit of {} couldn't be saved, so nothing in it is hidden or muted: {e}",
                            clip.title
                        ));
                    }
                }
            }
        }
        self.keep_edit();
    }

    /// Keeps the open clip's edit beside it as it changes.
    fn save_edit(&mut self, clip: &ClipMetadata) {
        let Some(vs) = self.viewer.as_mut() else { return };
        let edit = vs.edit_to_save(clip);
        let current = match &vs.saved_edit {
            Some(saved) => *saved == edit,
            None => edit.blur.is_empty(),
        };
        if current {
            return;
        }
        let saved = self.store.save_edit(&clip.file_path, &clip.id, &edit);
        vs.edit_failed = saved.is_err();
        if let Err(e) = saved {
            vs.status_message = Some(format!("Your edit couldn't be saved: {e}"));
        }
        // Not tried again until the next change, or when the clip is left.
        vs.saved_edit = Some(edit);
    }

    /// Why a clip's own file may not leave this PC, or `None` if it may. If the clip is open, what
    /// it hides and mutes right now counts too, saved or not.
    fn private_in(&self, clip: &ClipMetadata) -> Option<&'static str> {
        let open = self.viewer.as_ref().filter(|vs| vs.clip_id == clip.id);
        let hidden = open.is_some_and(|vs| !vs.edit.blur.is_empty());
        let muted = open.is_some_and(|vs| vs.tracks.iter().any(|t| t.volume() == 0.0));
        if !hidden && !muted && original_is_shareable(&clip.file_path) {
            return None;
        }
        // An edit that can't be read counts as hiding something.
        let only_sound = EditList::load(&clip.file_path).is_ok_and(|edit| edit.blur.is_empty());
        Some(match only_sound && !hidden {
            true => "Sound in this clip is muted",
            false => "Parts of this clip are hidden",
        })
    }

    /// A file of the open clip that may leave this PC: its own, or an export if something is
    /// hidden or muted.
    pub fn shareable_file(&self, clip: &ClipMetadata) -> Option<PathBuf> {
        let vs = self.viewer.as_ref()?;
        let outdated = FsLibraryStore::private_since(&clip.file_path).is_some();
        if !outdated && self.private_in(clip).is_none() {
            return Some(clip.file_path.clone());
        }
        vs.exported.as_ref().filter(|e| e.is_shareable(&vs.tracks)).map(|e| e.file.clone())
    }

    /// Queues an export of what's set up in the viewer.
    pub fn export_current_clip(&mut self, then: Then) {
        self.queue_export(then, None);
    }

    pub fn queue_export(&mut self, then: Then, animation: Option<AnimationFormat>) {
        if self.is_restarting() {
            return;
        }
        let Some(v) = &self.viewer else { return };
        let Some(clip) = self.clips.iter().find(|c| c.id == v.clip_id) else {
            return;
        };
        self.share_status = None;
        self.jobs.add(ExportJob {
            clip: clip.clone(),
            request: ExportRequest {
                segments: v.output_segments(&clip.file_path),
                output_path: PathBuf::new(),
                target: v.target,
                tracks: v.tracks.clone(),
                frame: v.frame,
                blur: v.edit.blur.clone(),
                encoder: self.status.encoder,
            },
            animation,
            encoder_checked: self.daemon_online,
            encoder_override: self.config.encoder_override,
            library: self.config.clips_dir.clone(),
            then,
            toast: self.config.toast_enabled.then_some(self.config.toast_corner),
            sounds: self.saved_config.sounds.clone(),
        });
    }

    /// Queues an export followed by an upload to the service the user set up.
    pub fn share_current_clip(&mut self) {
        self.refresh_share();
        if self.share_problem.is_none() {
            self.export_current_clip(Then::Share(self.config.share.clone()));
        }
    }

    /// Looks up whether sharing is ready to use. Reads Credential Manager and contacts nobody.
    fn refresh_share(&mut self) {
        let service = self.config.share.service;
        self.share_service = service;
        let secret = match service {
            ShareService::Off => Ok(None),
            service => self.secrets.load(service),
        };
        self.settings_ui.secret_saved = matches!(secret, Ok(Some(_)));
        self.share_problem = secret
            .and_then(|s| check_setup(&self.config.share, &s.unwrap_or_default()))
            .err();
    }

    fn play(&self, sound: Sound) {
        (self.jobs.desktop.play)(&self.saved_config.sounds, sound);
    }

    fn apply_job_action(&mut self, action: JobAction) {
        match action {
            JobAction::Cancel(id) => self.jobs.cancel(id),
            JobAction::Retry(id) => self.jobs.retry(id, &self.config.share),
            JobAction::Dismiss(id) => self.jobs.dismiss(id),
            JobAction::CopyLink(id) => {
                let job = self.jobs.list().into_iter().find(|j| j.id == id);
                if let Some(JobState::Done { link: Some(link), .. }) = job.map(|j| j.state) {
                    self.notice = (self.jobs.desktop.copy_text)(&link).err();
                    self.play(if self.notice.is_none() { Sound::Copied } else { Sound::Failed });
                }
            }
            JobAction::ClearNotice => self.notice = None,
            JobAction::ShowPicture => {
                if let Some((file, _)) = &self.saved_picture {
                    self.notice = (self.jobs.desktop.show_file)(file).err();
                }
            }
            JobAction::ClearPicture => self.saved_picture = None,
        }
    }

    /// Quitting now would lose something: a job that runs, or settings that aren't saved.
    fn quitting_loses_something(&self) -> bool {
        self.jobs.busy() || self.has_unsaved_settings()
    }

    /// Without a tray icon nothing could bring a hidden window back.
    fn close_hides(&self) -> bool {
        self.tray.active && !self.saved_config.close_quits
    }

    /// Hides the window instead of closing it, or holds back quitting while that would lose
    /// something, until the user gives it up.
    fn guard_quit(&mut self, ctx: &egui::Context) {
        let busy = self.jobs.busy();
        if ctx.input(|i| i.viewport().close_requested()) && self.quit_by.is_none() {
            if self.close_hides() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_in_tray(ctx);
            } else if self.quitting_loses_something() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.ask_quit = true;
            }
        }
        if self.ask_quit {
            match show_quit_modal(ctx, busy, self.has_unsaved_settings()) {
                QuitModalAction::KeepRunning => self.ask_quit = false,
                QuitModalAction::QuitAnyway => {
                    self.ask_quit = false;
                    self.jobs.cancel_all();
                    // Long enough to clean up a half-made export, but not to wait for a server.
                    self.quit_by = Some(Instant::now() + Duration::from_secs(3));
                }
                QuitModalAction::None => {}
            }
        }
        if self.quit_by.is_some_and(|by| !busy || Instant::now() > by) {
            self.quit(ctx);
        }
    }

    /// Hides the window. The recorder, the hotkeys, exports and uploads go on.
    fn hide_in_tray(&mut self, ctx: &egui::Context) {
        self.ask_quit = false;
        self.keep_note();
        self.keep_edit();
        if let Some(vs) = self.viewer.as_mut() {
            vs.playing = false;
        }
        if let Some(player) = self.player.as_mut() {
            player.stop_playback();
        }
        // `restore_main_window` shows it behind winit's back, which then skips hiding a window it
        // takes to be hidden already.
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        self.play(Sound::Hidden);
        if !self.saved_config.tray_notice_shown {
            let (title, text) = ("Still running in the tray", "Right-click its icon to quit");
            (self.jobs.desktop.toast)(self.saved_config.toast_corner, title, text, "", false);
            self.change_setting(|c| c.tray_notice_shown = true);
        }
    }

    /// Closes the app and, in `on_exit`, the recorder. Asks first if that would lose something.
    fn quit_or_ask(&mut self, ctx: &egui::Context) {
        if self.quitting_loses_something() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.ask_quit = true;
        } else {
            self.quit(ctx);
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        // Closing isn't held back from here on.
        self.quit_by.get_or_insert_with(Instant::now);
        self.player = None;
        self.tray.remove();
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn pick_videos(&mut self) {
        if self.videos_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.videos_rx = Some(rx);
        std::thread::spawn(move || drop(tx.send(pick_videos_dialog())));
    }

    /// Queues videos to be copied into the library.
    pub fn import(&mut self, files: Vec<PathBuf>) {
        if self.is_restarting() {
            return;
        }
        let given = files.len();
        let ours = |file: &PathBuf| file.starts_with(&self.config.clips_dir);
        let (there, others): (Vec<_>, Vec<_>) = files.into_iter().partition(ours);
        let videos: Vec<PathBuf> = others.into_iter().filter(|f| is_video(f)).collect();
        self.notice = match given - videos.len() {
            0 => None,
            n if n == there.len() => Some("Videos in your clips folder are in your library already.".into()),
            1 if given == 1 => Some("This file can't be imported. Only videos can.".into()),
            n => Some(format!("{n} of {given} files weren't imported. Only videos from other folders can be.")),
        };
        for file in videos {
            let title = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            self.jobs.add(ExportJob {
                clip: ClipMetadata {
                    id: uuid::Uuid::new_v4().to_string(),
                    title,
                    is_new: true,
                    game: FsLibraryStore::IMPORTS_DIR.into(),
                    file_path: file,
                    ..ClipMetadata::default()
                },
                request: ExportRequest {
                    segments: Vec::new(),
                    output_path: PathBuf::new(),
                    target: ExportTarget::Original,
                    tracks: Vec::new(),
                    frame: FrameShape::Original,
                    blur: Vec::new(),
                    encoder: self.status.encoder,
                },
                animation: None,
                encoder_checked: self.daemon_online,
                encoder_override: self.config.encoder_override,
                library: self.config.clips_dir.clone(),
                then: Then::Import,
                toast: None,
                sounds: self.saved_config.sounds.clone(),
            });
        }
    }

    /// Videos dragged from Explorer onto any page.
    fn take_dropped(&mut self, ctx: &egui::Context) {
        let (over, dropped) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        // Clips on their way out can come back over the window, or be let go of there.
        let ours = |path: Option<&PathBuf>| path.is_some_and(|p| self.dragged_out.contains(p));
        if ctx.input(|i| i.raw.hovered_files.iter().any(|f| ours(f.path.as_ref())))
            || dropped.iter().any(|f| ours(f.path.as_ref()))
        {
            return;
        }
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.dragged_out.clear();
        }
        if !dropped.is_empty() {
            self.import(dropped.into_iter().filter_map(|f| f.path).collect());
        } else if over {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop_videos"));
            let (painter, screen) = (ctx.layer_painter(layer), ctx.screen_rect());
            painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(215));
            let font = poster("DROP TO IMPORT", 64.0);
            painter.text(screen.center(), egui::Align2::CENTER_CENTER, "DROP TO IMPORT", font, TEXT_PRIMARY);
        }
    }

    fn start_folder_picker(&mut self) {
        if let Some(hook) = self.folder_picker_hook.as_ref() {
            let res = hook(Some(self.config.clips_dir.as_path()));
            self.apply_folder_picker_result(res);
            return;
        }
        if self.folder_picker_rx.is_some() {
            return;
        }
        let initial = self.config.clips_dir.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.folder_picker_rx = Some(rx);
        self.settings_ui.feedback_message = Some("Opening folder picker...".to_string());
        std::thread::spawn(move || {
            let res = pick_folder_dialog(Some(initial.as_path()));
            let _ = tx.send(res);
        });
    }

    fn apply_folder_picker_result(&mut self, res: Result<Option<PathBuf>, String>) {
        match res {
            Ok(Some(path)) => {
                self.settings_ui.folder_draft = None;
                let saved = self.change_setting(|c| c.clips_dir.clone_from(&path));
                self.reload_library();
                self.settings_ui.feedback_message =
                    saved.then(|| format!("Storage folder updated: {}", path.display()));
            }
            Ok(None) => {
                self.settings_ui.feedback_message = None;
            }
            Err(e) => {
                self.settings_ui.feedback_message = Some(format!("Folder picker error: {e}"));
            }
        }
    }

    /// Changes one setting straight away. Others that are being changed on the settings page aren't
    /// saved along: that's what its button is for.
    /// Returns whether it could be saved.
    fn change_setting(&mut self, change: impl Fn(&mut AppConfig)) -> bool {
        change(&mut self.config);
        change(&mut self.saved_config);
        let saved = AppConfig::load_or_default(&self.config_path).ok();
        let mut config =
            saved.filter(|_| self.config_path.exists()).unwrap_or_else(|| self.saved_config.clone());
        change(&mut config);
        let saved = config.save_atomic(&self.config_path);
        if let Err(e) = &saved {
            self.notice = Some(format!("The change couldn't be saved: {e}"));
        }
        self.ipc.send_async(IpcRequest::UpdateConfig { config: Box::new(config) });
        saved.is_ok()
    }

    /// Something on the settings page still waits for its button.
    pub fn has_unsaved_settings(&self) -> bool {
        let folder = self.settings_ui.folder_draft.as_ref();
        self.config != self.saved_config
            || !self.settings_ui.secret_draft.0.is_empty()
            || folder.is_some_and(|f| *f != self.config.clips_dir.to_string_lossy())
    }

    /// Takes back the reminder once there's nothing left to save.
    fn settings_are_settled(&mut self) {
        self.notice = self.notice.take().filter(|n| n != UNSAVED_SETTINGS);
    }

    fn poll_daemon(&mut self, ctx: &egui::Context) {
        self.ipc.wake(ctx);
        let (online, status) = self.ipc.snapshot();
        let source_changed = self.daemon_online != online
            || self.status.state != status.state
            || self.status.active_source_label != status.active_source_label
            || self.status.waiting_for != status.waiting_for;
        self.daemon_online = online;
        self.status = status;
        if online && source_changed && self.route == ActiveRoute::Settings {
            self.ipc.refresh_targets();
        }
        if online && self.status.library_version != self.library_version {
            self.library_version = self.status.library_version;
            self.reload_library();
        }

        let news = self.drive.poll(online, &self.status.drive, &self.secrets, &self.ipc);
        self.notice = news.or(self.notice.take());

        let (targets, targets_version) = self.ipc.targets_snapshot();
        if targets_version != self.settings_ui.targets_version {
            self.settings_ui.targets = targets;
            self.settings_ui.targets_version = targets_version;
            self.settings_ui.refreshing_targets = false;
        } else if !self.daemon_online && self.settings_ui.refreshing_targets {
            self.settings_ui.refreshing_targets = false;
            self.settings_ui.feedback_message =
                Some("Daemon offline — start Metal TV daemon to list windows & monitors".into());
        }

        if let Some(picked) = self.videos_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.videos_rx = None;
            match picked {
                Ok(files) => self.import(files),
                Err(e) => self.notice = Some(e),
            }
        }

        if let Some(rx) = &self.folder_picker_rx {
            if let Ok(res) = rx.try_recv() {
                self.folder_picker_rx = None;
                self.apply_folder_picker_result(res);
            }
        }

        if let Some(clips) = self.reload_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.reload_rx = None;
            self.set_clips(clips);
        }

        if let Some(rx) = &self.enrich_rx {
            while let Ok(updated) = rx.try_recv() {
                if let Some(existing) = self
                    .clips
                    .iter_mut()
                    .find(|c| c.file_path == updated.file_path)
                {
                    copy_file_details(existing, &updated);
                    self.thumbs.remove(&FsLibraryStore::thumbnail_path_for(&updated.file_path));
                }
            }
        }

        let exports = self.jobs.exports_made();
        if exports != self.exports_seen {
            self.exports_seen = exports;
            if let Some(vs) = self.viewer.as_mut() {
                let clip = self.clips.iter().find(|c| c.id == vs.clip_id);
                let made = clip.and_then(|c| {
                    let parts = vs.output_segments(&c.file_path);
                    self.jobs.export_of(&c.id, &parts, &vs.edit.blur, &vs.tracks)
                });
                vs.exported = made.or(vs.exported.take());
            }
            self.reload_library();
        }
    }

    fn poll_updates(&mut self, ctx: &egui::Context) {
        self.updates.poll(self.config.check_for_updates);
        let Some(stopped) = self.updates.recorder_stopped() else {
            return;
        };
        // An export may have started while the recorder was finishing.
        let result = match install_blocker(self.status.state, self.jobs.busy()) {
            Some(why) => stopped.and(Err(why.into())),
            None => stopped.and_then(|()| self.updates.launch_installer()),
        };
        match result {
            Ok(()) => self.quit(ctx),
            Err(e) => {
                self.updates.problem = Some(e);
                // Does nothing if the recorder is still there.
                let _ = spawn_sibling_daemon();
            }
        }
    }

    /// Whether the app is about to close for its restart as administrator. A job started now would
    /// keep it open, with the recorder already stopped.
    fn is_restarting(&mut self) -> bool {
        let restarting = self.elevation_rx.is_some();
        if restarting {
            self.notice = Some("Wait until Metal TV has restarted.".into());
        }
        restarting
    }

    fn begin_elevated_restart(&mut self) {
        if self.elevation_rx.is_some() {
            return;
        }
        if let Some(why) = install_blocker(self.status.state, self.jobs.busy()) {
            self.settings_ui.elevation_error = Some(why.into());
            return;
        }
        self.settings_ui.elevation_error = None;
        self.settings_ui.restarting_as_admin = true;
        let stop_daemon = self.ipc.is_enabled();
        let wait_pid = std::process::id();
        let (tx, rx) = std::sync::mpsc::channel();
        self.elevation_rx = Some(rx);
        std::thread::spawn(move || {
            let res = if stop_daemon {
                let client = DaemonIpcClient::default();
                stop_recorder(|r| client.send(r), recorder_running, Duration::from_secs(30))
                    .and_then(|()| launch_elevated_self(wait_pid))
            } else {
                launch_elevated_self(wait_pid)
            };
            let _ = tx.send(res);
        });
    }

    fn poll_elevation_restart(&mut self, ctx: &egui::Context) {
        if self.status.elevated_target.as_deref() != self.dismissed_elevated_target.as_deref()
            && self.dismissed_elevated_target.is_some()
        {
            self.dismissed_elevated_target = None;
        }
        self.settings_ui.restarting_as_admin = self.elevation_rx.is_some();
        let Some(rx) = &self.elevation_rx else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(res) => res,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("Administrator restart failed.".into()),
        };
        self.elevation_rx = None;
        self.settings_ui.restarting_as_admin = false;
        match result {
            Ok(()) => self.quit(ctx),
            Err(e) => {
                self.settings_ui.elevation_error = Some(e);
                if self.ipc.is_enabled() {
                    let _ = spawn_sibling_daemon();
                }
            }
        }
    }

    fn apply_titlebar_action(&mut self, ctx: &egui::Context, action: TitlebarAction) {
        match action {
            TitlebarAction::RefreshTargets => self.ipc.refresh_targets(),
            TitlebarAction::Capture(source) => {
                self.change_setting(|c| c.capture_source = source.clone());
            }
            TitlebarAction::StartRecorder => {
                if self.ipc.is_enabled() {
                    std::thread::spawn(start_recorder);
                }
            }
            TitlebarAction::BackToLibrary => {
                if self.route == ActiveRoute::Settings && self.has_unsaved_settings() {
                    self.notice = Some(UNSAVED_SETTINGS.into());
                }
                self.player = None;
                self.route = ActiveRoute::Library;
                self.show_prep_share = false;
            }
            TitlebarAction::OpenSettings => {
                self.player = None;
                self.route = ActiveRoute::Settings;
                self.show_prep_share = false;
                self.ipc.send_async(IpcRequest::ListTargets);
            }
            TitlebarAction::Minimize => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            TitlebarAction::ToggleMaximize => {
                let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }
            TitlebarAction::Close if self.close_hides() => self.hide_in_tray(ctx),
            TitlebarAction::Close => self.quit_or_ask(ctx),
            TitlebarAction::OtherClip(by) => self.open_other_clip(ctx, by),
            TitlebarAction::None => {}
        }
    }

    /// The recorder's status with its menu, its lower left corner at `corner`, or its right end
    /// there if it's `on_right`.
    fn show_status_at(&mut self, ui: &mut egui::Ui, corner: egui::Pos2, max_width: f32, on_right: bool) {
        let size = egui::vec2(max_width, 34.0);
        let (min, layout) = if on_right {
            (corner - size, egui::Layout::right_to_left(egui::Align::Center))
        } else {
            (corner - egui::vec2(0.0, size.y), egui::Layout::left_to_right(egui::Align::Center))
        };
        let place = egui::Rect::from_min_size(min, size);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(layout));
        let recorder = Recorder {
            status: &self.status,
            online: self.daemon_online,
            clip_hotkey: &self.config.clip_hotkey,
            source: &self.config.capture_source,
            targets: &self.settings_ui.targets,
        };
        let action = show_status(&mut ui, recorder, max_width, egui::AboveOrBelow::Above);
        let ctx = ui.ctx().clone();
        self.apply_titlebar_action(&ctx, action);
    }

    /// A clip whose pictures may show something that's hidden by now, because its new thumbnail
    /// isn't made yet.
    fn uncovered(&self) -> Option<&str> {
        let vs = self.viewer.as_ref()?;
        let made_with = vs.thumbnail_of.as_ref().map(|(blur, _)| blur);
        (self.thumbnail_rx.is_some() || made_with != Some(&vs.edit.blur)).then_some(&vs.clip_id)
    }

    pub fn render_ui(&mut self, ctx: &egui::Context) {
        self.poll_daemon(ctx);
        self.guard_quit(ctx);
        let jobs = self.jobs.list();

        for cmd in self.tray.poll_commands() {
            match cmd {
                TrayCommand::OpenWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayCommand::SaveReplay => {
                    self.ipc.send_async(IpcRequest::SaveClip {
                        game_override: None,
                    });
                }
                TrayCommand::ToggleRecording => {
                    if self.status.state == metal_core::models::CaptureState::Recording {
                        self.ipc.send_async(IpcRequest::StopRecording);
                    } else {
                        self.ipc.send_async(IpcRequest::StartRecording {
                            game_override: None,
                        });
                    }
                }
                TrayCommand::Quit => self.quit_or_ask(ctx),
            }
        }
        self.poll_updates(ctx);
        self.poll_elevation_restart(ctx);
        self.sync_mic_test(ctx);
        self.poll_picture(ctx);
        let help = |i: &mut egui::InputState| {
            [egui::Key::F1, egui::Key::Questionmark].map(|key| i.consume_key(egui::Modifiers::NONE, key)).contains(&true)
        };
        if (self.show_shortcuts || keys_are_free(ctx)) && ctx.input_mut(help) {
            self.show_shortcuts = !self.show_shortcuts;
        }

        let open_clip = match &self.route {
            ActiveRoute::Viewer(id) => self.clips.iter().find(|c| c.id == *id).cloned(),
            _ => None,
        };
        if std::mem::take(&mut self.new_titles) {
            load_script_fonts(ctx, self.clips.iter().flat_map(|c| [&*c.title, &*c.game]));
        }
        let full = self.full_screen.is_on() && open_clip.is_some();
        if full {
            self.full_screen.follow_mouse(ctx);
        }
        let ends = self.ends();
        let page = match (&self.route, &open_clip) {
            (ActiveRoute::Settings, _) => TitlebarPage::Settings,
            (ActiveRoute::Viewer(_), Some(_)) => TitlebarPage::Clip { ends },
            _ if self.clips.is_empty() => TitlebarPage::Empty,
            _ => TitlebarPage::Library(&mut self.filter),
        };
        // It lies over the pictures instead of taking space from them.
        let bar = egui::Area::new(egui::Id::new("metal_titlebar")).fixed_pos(ctx.screen_rect().min)
            // A click on the bar itself would keep the window from being resized at its top.
            .sense(egui::Sense::hover());
        let recorder = Recorder {
            status: &self.status,
            online: self.daemon_online,
            clip_hotkey: &self.config.clip_hotkey,
            source: &self.config.capture_source,
            targets: &self.settings_ui.targets,
        };
        let titlebar = |ui: &mut egui::Ui| {
            ui.set_width(ctx.screen_rect().width());
            show_titlebar(ui, ctx, recorder, page)
        };
        let action = if full { TitlebarAction::None } else { bar.show(ctx, titlebar).inner };
        self.apply_titlebar_action(ctx, action);
        self.take_dropped(ctx);

        let picture = self.saved_picture.as_ref().map(|(path, _)| path.as_path());
        let strip = (!full).then(|| show_jobs_strip(ctx, &jobs, self.notice.as_deref(), picture));
        if let Some(action) = strip.flatten() {
            self.apply_job_action(action);
        }

        let blocker = install_blocker(self.status.state, self.jobs.busy());
        match show_elevation_bar(
            ctx,
            &self.status,
            self.daemon_online && !full,
            &self.config.clip_hotkey,
            self.dismissed_elevated_target.as_deref(),
            self.settings_ui.restarting_as_admin,
            blocker,
            self.settings_ui.elevation_error.as_deref(),
        ) {
            ElevationBarAction::RestartAsAdmin => self.begin_elevated_restart(),
            ElevationBarAction::Dismiss => {
                self.dismissed_elevated_target = self.status.elevated_target.clone();
                self.settings_ui.elevation_error = None;
            }
            ElevationBarAction::None => {}
        }

        // The page about updates has the same button.
        let has_button = self.route == ActiveRoute::Settings
            && self.settings_ui.active_section == SettingsSection::Updates;
        let update = if full || has_button { UpdateBarAction::None } else { show_update_bar(ctx, &self.updates, blocker) };
        match update {
            UpdateBarAction::Install => self.updates.begin_install(),
            UpdateBarAction::Later => self.updates.dismissed = true,
            UpdateBarAction::None => {}
        }

        let mut margins = None;
        if self.route == ActiveRoute::Settings {
            let margin = if ctx.screen_rect().width() < 1000.0 { 20 } else { 32 };
            egui::SidePanel::left("settings_rail")
                .resizable(false)
                .show_separator_line(false)
                .exact_width(rail_width(ctx.screen_rect().size()))
                .frame(egui::Frame::new().fill(BG_CANVAS).inner_margin(egui::Margin {
                    left: margin,
                    right: 8,
                    top: TITLEBAR_H as i8 + 16,
                    bottom: 16,
                }))
                .show(ctx, |ui| {
                    let corner = show_settings_rail(ui, &mut self.settings_ui);
                    let width = ui.available_width() + 8.0;
                    self.show_status_at(ui, corner - egui::vec2(12.0, 0.0), width, false);
                });
            margins = Some(egui::Margin { left: 28, right: 24, top: TITLEBAR_H as i8 + 20, bottom: 0 });
        }
        if self.route != ActiveRoute::Library {
            self.big_picture.clear();
            self.hover.stop();
        }

        let mut other_clip = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CANVAS).inner_margin(margins.unwrap_or_default()))
            .show(ctx, |ui| match self.route.clone() {
                ActiveRoute::Library if self.hidden => {}
                ActiveRoute::Library => {
                    if self.clips.is_empty() {
                        // Videos put into the folder in the meantime.
                        let focused = ctx.input(|i| i.focused);
                        if focused && !std::mem::replace(&mut self.was_focused, focused) {
                            self.reload_library();
                        }
                        self.was_focused = focused;
                        let (action, corner) = show_empty_state(ui, &self.config.clip_hotkey);
                        match action {
                            EmptyStateAction::PickSource => {
                                self.route = ActiveRoute::Settings;
                                self.ipc.send_async(IpcRequest::ListTargets);
                            }
                            EmptyStateAction::Import => self.pick_videos(),
                            EmptyStateAction::None => {}
                        }
                        let corner = corner + egui::vec2(12.0, 17.0);
                        self.show_status_at(ui, corner, ui.max_rect().width() * 0.6, true);
                    } else {
                        self.filter.selection.covered = self.filter.selection.is_dragging_clips()
                            && (self.jobs.desktop.over_another_window)();
                        let uncovered = self.uncovered().map(str::to_owned);
                        let drive = self.drive.connected.then_some(&self.drive);
                        let visible = shown_clips(&self.clips, &self.filter, &self.drive);
                        let folder = self.config.clips_dir.file_name().and_then(|s| s.to_str());
                        let totals = LibraryTotals {
                            clips: &self.clips,
                            folder: folder.unwrap_or("Metal TV"),
                            used_bytes: self.used_bytes,
                            capped_bytes: self.capped_bytes,
                            protected_bytes: self.protected_bytes,
                            cap_gb: self.config.storage_cap_gb,
                        };
                        let pictures = Pictures {
                            thumbs: &mut self.thumbs,
                            big: &mut self.big_picture,
                            hover: &mut self.hover,
                            uncovered,
                        };
                        let action =
                            show_library(ui, &visible, &totals, &mut self.filter, pictures, drive);
                        let (clips, open) = (&self.clips, self.viewer.as_ref());
                        self.hover.follow(ctx, |id, size| {
                            play_clip(ctx, clips.iter().find(|c| c.id == id)?, clips, open, size)
                        });
                        self.apply_library_action(action);
                    }
                }
                ActiveRoute::Viewer(id) => {
                    if let Some(clip) = self.clips.iter().find(|c| c.id == id).cloned() {
                        let exporting = jobs.iter().any(|j| j.clip_id == id && j.is_active());
                        if self.viewer.is_none() {
                            self.open_clip_viewer(&clip.id);
                        }
                        if let Some(vs) = self.viewer.as_mut() {
                            vs.follow_window(ui.max_rect(), ctx.pixels_per_point(), full);
                        }
                        let ready = self.player.as_ref();
                        if !ready.is_some_and(|p| p.is_same_clip(&clip.file_path)) {
                            self.open_player(&clip);
                        }
                        if let Some(vs) = self.viewer.as_mut() {
                            vs.follow_length(&clip);
                        }
                        // A drag is saved once, when the button is released.
                        let dragging = ctx.input(|i| i.pointer.any_down());
                        if !dragging {
                            self.save_edit(&clip);
                        }
                        let (Some(vs), Some(player)) = (self.viewer.as_mut(), self.player.as_mut())
                        else {
                            return;
                        };
                        self.mixer.set_tracks(&vs.tracks);

                        // The player follows the edit: whatever changed it, show the result.
                        let changed = !vs.matches(&player.timeline(), &clip);
                        if changed {
                            player.set_timeline(vs.timeline(&clip, &self.clips));
                        }
                        let wanted = (vs.range(), vs.looping, vs.speed);
                        if vs.playing && vs.drag.is_none() {
                            if changed || player.playing() != Some(wanted) {
                                player.play_from(vs.playhead_secs, wanted.0, wanted.1, wanted.2);
                            }
                        } else if changed {
                            player.show(vs.playhead_secs);
                        }
                        if let Some(at) = player.poll(ctx) {
                            vs.playhead_secs = at;
                        }
                        if player.finished() {
                            player.stop_playback();
                            vs.playing = false;
                            // At 2x the last picture is further from the end, and Play would only
                            // finish that bit instead of starting over.
                            vs.playhead_secs = vs.playhead_secs.max(vs.range().1 - 1.0 / 30.0);
                        }
                        let loading = player.thumbs.poll(ctx) || player.waveforms.is_scanning();
                        if vs.playing || player.video_texture.is_none() {
                            ctx.request_repaint_after(std::time::Duration::from_millis(16));
                        } else if loading || exporting {
                            ctx.request_repaint_after(std::time::Duration::from_millis(100));
                        }

                        let (act, about) = show_viewer(
                            ui,
                            ctx,
                            &clip,
                            vs,
                            self.status.encoder,
                            exporting,
                            &self.mixer,
                            player,
                            &mut self.thumbs,
                            &mut self.blur_presets,
                            &self.full_screen,
                            ends,
                        );
                        if matches!(act, ViewerAction::TogglePlay | ViewerAction::Seek(_)) {
                            self.full_screen.wake(ctx);
                        }
                        let bookmarks = vs.moments.edit.take();
                        match act {
                            // Playing starts at the top of the next frame.
                            ViewerAction::TogglePlay if !vs.playing => player.stop_playback(),
                            ViewerAction::Seek(at) if vs.playing && vs.drag.is_none() => {
                                player.play_from(at, vs.range(), vs.looping, vs.speed);
                            }
                            ViewerAction::Seek(at) => player.show(at),
                            ViewerAction::AddClip => self.show_add_clip = true,
                            ViewerAction::SavePresets => {
                                let path = blur_presets_path(&self.config_path);
                                if let Err(e) = save_blur_presets(&path, &self.blur_presets) {
                                    vs.status_message = Some(format!("Preset not saved: {e}"));
                                }
                            }
                            ViewerAction::SaveAnimation(format) => {
                                self.queue_export(Then::CopyFile, Some(format));
                            }
                            ViewerAction::SaveTrim => self.export_current_clip(Then::Keep),
                            ViewerAction::OpenPrepShare => self.open_share(),
                            ViewerAction::OtherClip(by) => other_clip = Some(by),
                            ViewerAction::FullScreen => {
                                self.full_screen.set(ctx, !self.full_screen.is_on());
                            }
                            ViewerAction::SavePicture => self.save_picture(ctx),
                            ViewerAction::TogglePlay | ViewerAction::None => {}
                        }
                        if !dragging {
                            self.save_edit(&clip);
                        }
                        match about {
                            Some(DetailsAction::Edit(edit)) => {
                                let favorite = edit == ClipEdit::Favorite(true);
                                if self.edit_clip(&clip.id, edit) && favorite {
                                    self.play(Sound::Favorite);
                                }
                            }
                            Some(DetailsAction::Delete) => self.pending_delete = Some(clip.id.clone()),
                            None => {}
                        }
                        if let Some(edit) = bookmarks {
                            self.edit_clip(&clip.id, edit);
                        }
                    } else {
                        self.player = None;
                        self.route = ActiveRoute::Library;
                    }
                }
                ActiveRoute::Settings => {
                    // The usual two seconds between updates is too slow for a level meter.
                    if self.daemon_online
                        && self.config.noise_gate
                        && self.settings_ui.active_section == SettingsSection::AudioTracks
                    {
                        let now = ctx.input(|i| i.time);
                        if now - self.settings_ui.level_asked_at >= 0.1 {
                            self.settings_ui.level_asked_at = now;
                            self.ipc.send_async(IpcRequest::GetStatus);
                        }
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    if self.config.share.service != self.share_service {
                        // What was typed was meant for the other service.
                        self.settings_ui.secret_draft = Secret::default();
                        self.refresh_share();
                    }
                    let scene = self.clips.iter().find_map(|c| c.thumbnail_path.as_ref());
                    let scene = scene.filter(|_| {
                        self.config.webcam_enabled
                            && self.settings_ui.active_section == SettingsSection::CaptureVideo
                    });
                    let scene = scene.and_then(|path| get_or_load_thumbnail(ctx, &mut self.thumbs, path).cloned());
                    self.settings_ui.unsaved = self.has_unsaved_settings();
                    let count = count_clips(self.clips.len() as u32);
                    self.settings_ui.usage = format!("{count}, {}", format_bytes(self.used_bytes));
                    match show_settings(
                        ui,
                        &mut self.config,
                        &mut self.settings_ui,
                        &self.status,
                        self.daemon_online,
                        &self.updates,
                        blocker,
                        &self.drive,
                        scene.as_ref(),
                        &mut self.game_art,
                    ) {
                        SettingsAction::SaveAndSync if key_problem(&self.config).is_some() => {
                            self.settings_ui.feedback_message =
                                key_problem(&self.config).map(|p| format!("Not saved: {p}"));
                        }
                        SettingsAction::CheckForUpdates => self.updates.check_now(),
                        SettingsAction::InstallUpdate => self.updates.begin_install(),
                        SettingsAction::RestartAsAdmin => self.begin_elevated_restart(),
                        SettingsAction::TrySound(sound) => {
                            let all = SoundSettings { off: Vec::new(), ..self.config.sounds.clone() };
                            (self.jobs.desktop.play)(&all, sound);
                        }
                        SettingsAction::ShowShortcuts => self.show_shortcuts = true,
                        SettingsAction::SaveAndSync => {
                            let folder = self.settings_ui.folder_draft.take();
                            if let Some(folder) = folder.filter(|f| !f.trim().is_empty()) {
                                self.config.clips_dir = PathBuf::from(folder.trim());
                            }
                            let mut save_res = self
                                .config
                                .save_atomic(&self.config_path)
                                .map_err(|e| e.to_string());
                            if save_res.is_ok() {
                                self.saved_config = self.config.clone();
                            }
                            // Tests and QA runs have a config of their own and leave Windows alone.
                            if save_res.is_ok() && self.config_path == default_config_path() {
                                save_res = set_launch_on_startup(self.config.launch_on_startup);
                            }
                            self.reload_library();
                            let secret = std::mem::take(&mut self.settings_ui.secret_draft);
                            self.settings_are_settled();
                            let secret = Secret(secret.0.trim().to_owned());
                            let service = self.config.share.service;
                            let secret_res = if secret.0.is_empty() || service == ShareService::Off {
                                Ok(())
                            } else {
                                self.secrets.save(service, &secret)
                            };
                            // After the secret, because the recorder may post to Discord right away.
                            self.ipc.send_async(IpcRequest::UpdateConfig {
                                config: Box::new(self.config.clone()),
                            });
                            self.refresh_share();
                            let saved = save_res.is_ok() && secret_res.is_ok();
                            self.play(if saved { Sound::SettingsSaved } else { Sound::Failed });
                            let problem = self.share_problem.as_ref();
                            self.settings_ui.feedback_message = Some(match (save_res, secret_res) {
                                (Err(e), _) => format!("Failed to save settings: {e}"),
                                (_, Err(e)) => e,
                                _ => match problem.filter(|_| service != ShareService::Off) {
                                    Some(problem) => format!("Saved. Sharing isn't ready: {problem}"),
                                    None => "Settings saved and synced.".to_string(),
                                },
                            });
                        }
                        SettingsAction::Discard => {
                            self.config = self.saved_config.clone();
                            self.settings_ui.secret_draft = Secret::default();
                            self.settings_ui.folder_draft = None;
                            self.settings_ui.feedback_message = None;
                            self.settings_are_settled();
                            self.refresh_share();
                        }
                        SettingsAction::RemoveShareSecret => {
                            let removed = self.secrets.delete(self.config.share.service);
                            self.refresh_share();
                            self.settings_ui.feedback_message =
                                Some(removed.err().unwrap_or_else(|| "Removed.".into()));
                        }
                        SettingsAction::ConnectDrive => self.drive.connect(&self.secrets, ctx),
                        SettingsAction::CancelDrive => self.drive.cancel(),
                        SettingsAction::DisconnectDrive => {
                            self.drive.disconnect(&self.secrets, &self.ipc);
                        }
                        SettingsAction::DriveVideosOnly(on) => {
                            self.change_setting(|c| c.drive_videos_only = on);
                        }
                        SettingsAction::DriveFavoritesOnly(on) => {
                            self.change_setting(|c| c.drive_favorites_only = on);
                        }
                        SettingsAction::OpenStorageModal => {
                            self.show_storage_modal = true;
                        }
                        SettingsAction::BrowseFolder => {
                            self.start_folder_picker();
                        }
                        SettingsAction::RefreshTargets => {
                            self.settings_ui.feedback_message = None;
                            self.ipc.refresh_targets();
                        }
                        SettingsAction::ToggleMicTest => match self.mic_test.phase() {
                            MicTestPhase::Idle => {
                                self.mic_test.start_recording(self.config.mic_device_id.clone());
                            }
                            MicTestPhase::Recording => {
                                self.mic_test.stop_recording_and_play();
                            }
                            MicTestPhase::Playing | MicTestPhase::Teaching => {
                                self.mic_test.stop_playback();
                            }
                        },
                        SettingsAction::TeachVoice => {
                            self.mic_test.start_teaching(self.config.mic_device_id.clone());
                        }
                        SettingsAction::StopTeaching => self.mic_test.reset(),
                        SettingsAction::ForgetVoice => {
                            self.mic_test.reset();
                            let forgotten = std::fs::remove_file(print_path(&self.config_path));
                            if let Err(e) = forgotten {
                                self.settings_ui.feedback_message =
                                    Some(format!("Couldn't forget your voice: {e}"));
                            }
                            self.settings_ui.voice_taught = print_path(&self.config_path).exists();
                        }
                        SettingsAction::ReplayMicTest => {
                            self.mic_test.start_playback();
                        }
                        SettingsAction::None => {}
                    }
                    self.sync_mic_test(ctx);
                }
            });
        // Not before the clip that's left is saved.
        if let Some(by) = other_clip {
            self.open_other_clip(ctx, by);
        }
        if !matches!(self.route, ActiveRoute::Viewer(_)) {
            self.full_screen.set(ctx, false);
        }

        if self.show_add_clip {
            let open = open_clip.as_ref().zip(self.viewer.as_mut());
            if let Some((clip, vs)) = open {
                match show_add_clip_modal(ctx, &clip.game, &self.clips, &mut self.thumbs) {
                    AddClipAction::Add(id) => {
                        self.show_add_clip = false;
                        if let Some(added) = self.clips.iter().find(|c| c.id == id) {
                            vs.add_clip(clip, added);
                        }
                    }
                    AddClipAction::Close => self.show_add_clip = false,
                    AddClipAction::None => {}
                }
            } else {
                self.show_add_clip = false;
            }
        }

        if self.show_prep_share {
            let open = self.viewer.as_ref().map(|vs| vs.clip_id.clone());
            let open = self.clips.iter().find(|c| Some(&c.id) == open.as_ref()).cloned();
            let shareable = open.as_ref().and_then(|clip| self.shareable_file(clip));
            if let Some(vs) = self.viewer.as_mut() {
                if let Some(clip) = open {
                    let trimmed = vs.trimmed_duration();
                    let picture =
                        self.player.as_ref().and_then(|p| clip_picture(ctx, &clip, p, &mut self.thumbs));
                    let act = show_prep_share_modal(
                        ctx,
                        &clip,
                        picture.as_ref(),
                        trimmed,
                        self.status.encoder,
                        &mut self.share_platform,
                        &mut vs.target,
                        &mut vs.frame,
                        vs.edit.crop,
                        shareable.as_deref(),
                        &self.config.share,
                        self.share_problem.as_deref(),
                        jobs.iter().rev().find(|j| j.clip_id == clip.id),
                        self.share_status.as_deref(),
                    );
                    match act {
                        PrepShareAction::Close => self.show_prep_share = false,
                        PrepShareAction::CompressAndCopy => self.export_current_clip(Then::CopyFile),
                        PrepShareAction::Upload => self.share_current_clip(),
                        PrepShareAction::Job(action) => self.apply_job_action(action),
                        PrepShareAction::RevealInExplorer => {
                            if let Some(file) = &shareable {
                                let _ = (self.jobs.desktop.show_file)(file);
                            }
                        }
                        PrepShareAction::OpenWebUploader => {
                            if let Err(e) = open_url(self.share_platform.uploader_url()) {
                                self.share_status = Some(e);
                            }
                        }
                        PrepShareAction::None => {}
                    }
                }
            }
        }

        if let Some(renaming) = self.renaming.as_mut() {
            let action = show_rename_modal(ctx, renaming);
            if action != RenameModalAction::None {
                let done = self.renaming.take();
                if let (RenameModalAction::Confirm, Some(done)) = (action, done) {
                    let title = done.title.trim();
                    if self.clips.iter().any(|c| c.id == done.clip_id && c.title != title) {
                        self.edit_clip(&done.clip_id, ClipEdit::Title(title.to_owned()));
                    }
                }
            }
        }

        if let Some(adding) = self.adding_to_album.as_mut() {
            let picked = self.clips.iter().filter(|c| adding.clip_ids.contains(&c.id));
            let picked: Vec<ClipMetadata> = picked.cloned().collect();
            let action = match picked.is_empty() {
                false => show_album_modal(ctx, &picked, &self.clips, adding),
                true => AlbumAction::Cancel,
            };
            if action != AlbumAction::None {
                self.adding_to_album = None;
                if let AlbumAction::Add(name) = action {
                    self.add_to_album(&picked, name);
                }
            }
        }

        // Whatever took the user out of the notes box, or away from the clip, keeps the note.
        if let Some(vs) = self.viewer.as_mut() {
            let open = matches!(self.route, ActiveRoute::Viewer(_));
            if open && ctx.memory(|m| m.has_focus(note_id(&vs.clip_id))) {
                vs.note_failed = false;
            } else if !vs.note_failed {
                self.keep_note();
            }
        }

        if !matches!(self.route, ActiveRoute::Viewer(_)) {
            self.keep_edit();
        }
        // It reads the edit that was just saved.
        self.keep_thumbnail(ctx);

        if self.pending_delete.is_some() || self.ask_delete_selected {
            let one = self.clips.iter().find(|c| Some(&c.id) == self.pending_delete.as_ref()).cloned();
            let clips = if self.pending_delete.is_some() { Vec::from_iter(one) } else { self.selected_clips() };
            let on_drive = clips.iter().filter(|c| self.drive.has_copy(&c.id)).count();
            let action = match clips.is_empty() {
                false => show_delete_modal(ctx, &clips, on_drive),
                true => DeleteModalAction::Cancel,
            };
            if action != DeleteModalAction::None {
                self.pending_delete = None;
                self.ask_delete_selected = false;
            }
            if action == DeleteModalAction::Confirm {
                self.delete_clips(clips);
            }
        }
        self.show_message(ctx);

        if self.show_storage_modal {
            let dir_str = self.config.clips_dir.to_string_lossy().into_owned();
            match show_storage_modal(
                ctx,
                &dir_str,
                self.used_bytes,
                self.capped_bytes,
                self.protected_bytes,
                self.clips.len(),
                &mut self.config.storage_cap_gb,
            ) {
                StorageModalAction::Close => {
                    self.show_storage_modal = false;
                    // The recorder has to hear of it too: it's the one that deletes clips.
                    let cap = self.config.storage_cap_gb;
                    if cap != self.saved_config.storage_cap_gb {
                        self.change_setting(|c| c.storage_cap_gb = cap);
                    }
                }
                StorageModalAction::EnforceCapNow => {
                    if let Some(gb) = self.config.storage_cap_gb {
                        let cap = u64::from(gb) * 1024 * 1024 * 1024;
                        // Read again, because a clip may have been saved a moment ago.
                        match CloudState::load(&state_path(&self.config_path)) {
                            Ok(cloud) => {
                                let keep = |c: &ClipMetadata| cloud.keeps(c) || self.jobs.needs(&c.file_path);
                                let _ = self.store.enforce_storage_cap_except(cap, &keep);
                            }
                            Err(e) => {
                                self.notice = Some(format!(
                                    "Nothing was deleted, because it isn't clear which clips still have to upload: {e}"
                                ));
                            }
                        }
                        self.reload_library();
                    }
                }
                StorageModalAction::OpenFolder => {
                    let _ = reveal_in_explorer(&self.config.clips_dir);
                }
                StorageModalAction::None => {}
            }
        }

        if self.show_shortcuts && show_shortcuts(ctx, &self.config) {
            self.show_shortcuts = false;
        }

        if !full {
            handle_window_resize(ctx);
        }
    }

    /// Keeps the live microphone test aligned with the active page, toggle, and chosen input.
    fn sync_mic_test(&mut self, ctx: &egui::Context) {
        let on_audio_tracks = self.route == ActiveRoute::Settings
            && self.settings_ui.active_section == SettingsSection::AudioTracks
            && self.config.mic_enabled;
        let selected_id = self
            .config
            .mic_device_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if !on_audio_tracks {
            if self.mic_test.has_state() {
                self.mic_test.reset();
            }
        } else if self.mic_test.phase() == MicTestPhase::Recording {
            if self.mic_test.device_id() != selected_id {
                self.mic_test.start_recording(selected_id.map(str::to_string));
            }
        } else if self.mic_test.has_state() && self.mic_test.device_id() != selected_id {
            // Drop any playback, recording, or error from a previously selected microphone.
            self.mic_test.reset();
        }

        self.settings_ui.mic_test = self.mic_test.poll_snapshot();
        // The recorder notices the new file by itself.
        if let Some(voice) = self.mic_test.take_learned() {
            if let Err(e) = voice.save(&print_path(&self.config_path)) {
                self.settings_ui.feedback_message = Some(format!("Couldn't save your voice: {e}"));
            }
            self.settings_ui.voice_taught = print_path(&self.config_path).exists();
        }
        if self.settings_ui.mic_test.is_busy() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }
}

impl eframe::App for MetalApp {
    /// The letters are kept in a texture that's as wide as this and has rows as high as the
    /// largest title. The usual 16384 would waste tens of megabytes on that.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        raw_input.max_texture_side = raw_input.max_texture_side.map(|side| side.min(4096));
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.hidden = is_hidden(frame);
        self.render_ui(ctx);
        // `keep_running_while_hidden` takes over in the tray.
        if self.hidden {
            self.mic_test.reset();
            self.big_picture.clear();
            self.hover.stop();
            self.thumbs.clear();
            return;
        }
        // Without input egui stops repainting, and new clips or status changes wouldn't show.
        let wait = match (self.reload_rx.is_some() || self.videos_rx.is_some() || self.drive.is_adding(), self.jobs.busy()) {
            (true, _) => 50,
            (_, true) => 150,
            _ => 1000,
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(wait));
    }

    /// Closing the window, in any way, closes the recorder too.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.mic_test.reset();
        self.keep_note();
        self.keep_edit_for_good();
        if self.ipc.is_enabled() && recorder_running() {
            shut_down_recorder(DaemonIpcClient::default(), Duration::from_secs(2));
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some(window) = self.window.as_mut() {
            window.keep(storage, self.full_screen.is_on());
        }
    }
}
