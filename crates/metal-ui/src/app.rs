use crate::audio_player::TrackMixer;
use crate::ipc_client::BackgroundDaemonClient;
use crate::player::ClipPlayer;
use crate::theme::{
    format_bytes, format_duration, BG_CANVAS, BG_TITLEBAR,
};
use crate::tray::{TrayCommand, TrayHandle};
use crate::views::add_clip_modal::{show_add_clip_modal, AddClipAction};
use crate::views::delete_modal::{show_delete_modal, DeleteModalAction};
use crate::views::empty_state::{show_empty_state, EmptyStateAction};
use crate::views::library::{
    filter_clips, show_library_grid, show_library_toolbar, LibraryAction, LibraryFilterState,
};
use crate::views::prep_share::{show_prep_share_modal, PrepShareAction, SharePlatform};
use crate::views::settings::{
    show_settings, show_settings_rail, SettingsAction, SettingsUiState, RAIL_W,
};
use crate::views::storage_modal::{show_storage_modal, StorageModalAction};
use crate::views::titlebar::{show_titlebar, TitlebarAction, TitlebarPage};
use crate::views::viewer::{show_viewer, ViewerAction, ViewerState};
use crate::win_shell::{
    copy_file_to_clipboard_hdrop, open_url, pick_folder_dialog, reveal_in_explorer,
};
use metal_core::config::{default_config_path, AppConfig};
use metal_core::edit::{
    blur_presets_path, load_blur_presets, original_is_shareable, save_blur_presets, BlurPreset,
    EditList,
};
use metal_core::ipc::IpcRequest;
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, CaptureStatus, ClipMetadata, ExportRequest, TrackKind};
use metal_core::sanitize::resolve_unique_path;
use metal_core::traits::LibraryStore;
use metal_ffmpeg::animation::{render_edit_animation, AnimationFormat};
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ffmpeg::export::run_export;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::probe::probe_media;
use metal_ffmpeg::thumbnail::generate_thumbnail;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveRoute {
    Library,
    Viewer(String),
    Settings,
}

pub type FolderPickerHook = Box<dyn Fn(Option<&std::path::Path>) -> Result<Option<PathBuf>, String>>;

/// What a finished export reports back.
pub struct ExportDone {
    /// Asked for from Prep & Share, which then shows the message.
    pub from_share: bool,
    pub message: String,
    /// The new video and the edit it was made from, unless it failed.
    pub video: Option<(PathBuf, EditList)>,
}

pub struct MetalApp {
    pub config: AppConfig,
    pub config_path: PathBuf,
    pub store: FsLibraryStore,
    pub ipc: BackgroundDaemonClient,
    pub daemon_online: bool,
    pub status: CaptureStatus,
    pub clips: Vec<ClipMetadata>,
    pub used_bytes: u64,
    /// The part of `used_bytes` the storage limit applies to: clips Metal TV made.
    pub capped_bytes: u64,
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
    /// Clip waiting on the delete confirmation.
    pub pending_delete: Option<String>,
    /// The daemon's `library_version` this list of clips reflects.
    pub library_version: u64,
    pub thumbs: HashMap<PathBuf, egui::TextureHandle>,
    pub player: Option<ClipPlayer>,
    pub enrich_rx: Option<std::sync::mpsc::Receiver<ClipMetadata>>,
    pub export_rx: Option<std::sync::mpsc::Receiver<ExportDone>>,
    pub folder_picker_rx: Option<std::sync::mpsc::Receiver<Result<Option<PathBuf>, String>>>,
    pub folder_picker_hook: Option<FolderPickerHook>,
    pub mixer: Arc<TrackMixer>,
    pub tray: TrayHandle,
}

impl MetalApp {
    pub fn new(clips_dir_override: Option<PathBuf>) -> Self {
        let isolated = clips_dir_override.is_some();
        let config_path = clips_dir_override
            .as_ref()
            .map(|dir| dir.join("config.toml"))
            .unwrap_or_else(default_config_path);
        let (mut config, unreadable) = AppConfig::load_or_recover(&config_path);
        if let Some(dir) = clips_dir_override {
            config.clips_dir = dir;
        }
        let store = FsLibraryStore::new(config.clips_dir.clone());
        let tray = if isolated {
            TrayHandle::disabled()
        } else {
            TrayHandle::try_create(&config.clip_hotkey, &config.record_hotkey)
        };

        let mut app = Self {
            config,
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
            pending_delete: None,
            library_version: 0,
            thumbs: HashMap::new(),
            player: None,
            enrich_rx: None,
            export_rx: None,
            folder_picker_rx: None,
            folder_picker_hook: None,
            mixer: TrackMixer::new(),
            tray,
        };
        if let Some(backup) = unreadable {
            app.settings_ui.feedback_message = Some(format!(
                "Your settings couldn't be read, so defaults are in use. The old file is at {}",
                backup.display()
            ));
            app.route = ActiveRoute::Settings;
        }
        match load_blur_presets(&blur_presets_path(&app.config_path)) {
            Ok(presets) => app.blur_presets = presets,
            Err(_) => {
                // The next save would replace it, so keep the unreadable one.
                let path = blur_presets_path(&app.config_path);
                let _ = std::fs::rename(&path, path.with_extension("unreadable.json"));
            }
        }
        app.refresh_library();
        app
    }

    /// Probes real duration/dimensions and generates thumbnails in background for any clip
    /// missing a `.meta.json` duration or `.thumb.jpg`, saving sidecars so next launch is instant.
    pub fn start_library_enrichment(&mut self) {
        let clips = self.clips.clone();
        let root = self.config.clips_dir.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.enrich_rx = Some(rx);

        std::thread::spawn(move || {
            let pending: Vec<ClipMetadata> = clips
                .into_iter()
                .filter(|c| {
                    c.duration_secs <= 0.0
                        || c.thumbnail_path.as_ref().is_none_or(|p| !p.exists())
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
                    let seek = (clip.duration_secs * 0.1).clamp(0.5, 3.0).min(clip.duration_secs * 0.5);
                    if generate_thumbnail(&paths, &job, &clip.file_path, &thumb_path, seek).is_ok() {
                        clip.thumbnail_path = Some(thumb_path);
                        changed = true;
                    }
                } else if thumb_path.exists() && clip.thumbnail_path.is_none() {
                    clip.thumbnail_path = Some(thumb_path);
                    changed = true;
                }
                if changed {
                    let _ = store.save_sidecar(&clip);
                    if tx.send(clip).is_err() {
                        // A newer reload has taken over.
                        break;
                    }
                }
            }
        });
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
        self.clips = clips;
        self.count_storage();
        self.start_library_enrichment();
    }

    fn count_storage(&mut self) {
        self.used_bytes = self.clips.iter().map(|c| c.size_bytes).sum();
        let ours = self.clips.iter().filter(|c| c.made_by_us);
        self.capped_bytes = ours.map(|c| c.size_bytes).sum();
    }

    pub fn open_clip_viewer(&mut self, clip_id: &str) {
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
                            let _ = self.store.save_sidecar(&self.clips[idx]);
                        }
                    }
                }
            }
            let clip = self.clips[idx].clone();
            let mut viewer = ViewerState::for_clip(&clip);
            match EditList::load(&clip.file_path) {
                Ok(edit) => {
                    // Joined clips can have tracks this one doesn't.
                    let joined = edit.segments.iter().map(|s| &s.source);
                    let joined: Vec<&PathBuf> = joined.collect();
                    let others = self.clips.iter().filter(|c| joined.contains(&&c.file_path));
                    others.for_each(|other| viewer.hear(other));
                    viewer.edit = edit.clone();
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
            self.viewer = Some(viewer);
            self.open_player(&clip);
            self.route = ActiveRoute::Viewer(clip.id);
        }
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

    /// Keeps the open clip's cuts and blur beside it as they change.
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
        if let Err(e) = edit.save(&clip.file_path) {
            vs.status_message = Some(format!("Your edit couldn't be saved: {e}"));
        }
        // Not tried again until the next change.
        vs.saved_edit = Some(edit);
    }

    /// A file of the open clip that may leave this PC: its own, or an export if parts are hidden.
    pub fn shareable_file(&self, clip: &ClipMetadata) -> Option<PathBuf> {
        let vs = self.viewer.as_ref()?;
        if vs.edit.blur.is_empty() && original_is_shareable(&clip.file_path) {
            return Some(clip.file_path.clone());
        }
        vs.exported.clone().filter(|p| p.exists())
    }

    fn start_export(&mut self, message: &str) -> std::sync::mpsc::Sender<ExportDone> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.export_rx = Some(rx);
        self.share_status = Some(message.into());
        if let Some(vs) = self.viewer.as_mut() {
            vs.status_message = Some(message.into());
        }
        tx
    }

    /// Saves a GIF or WebP of the edit and puts it on the clipboard.
    fn export_animation(&mut self, format: AnimationFormat) {
        let Some(v) = self.viewer.clone() else { return };
        let Some(clip) = self.clips.iter().find(|c| c.id == v.clip_id).cloned() else {
            return;
        };
        let dir = self.config.clips_dir.join(FsLibraryStore::EXPORTS_DIR);
        let out = resolve_unique_path(&dir, &clip.title, format.extension());
        let tx = self.start_export("Making the animation...");
        std::thread::spawn(move || {
            let segments = v.output_segments(&clip.file_path);
            let made = match (discover_ffmpeg(), JobObject::new()) {
                (Ok(paths), Ok(job)) => {
                    render_edit_animation(&paths, &job, &segments, &v.edit.blur, v.frame, &out, format)
                        .map_err(|e| e.to_string())
                }
                _ => Err("ffmpeg.exe not found".to_string()),
            };
            let message = match made.map(|()| copy_file_to_clipboard_hdrop(&out)) {
                Ok(Ok(())) => format!("Copied, and saved to {}", out.display()),
                Ok(Err(e)) => format!("Saved to {} (clipboard error: {e})", out.display()),
                Err(e) => format!("Export failed: {e}"),
            };
            let _ = tx.send(ExportDone { from_share: false, message, video: None });
        });
    }

    pub fn export_current_clip(&mut self, copy_to_clipboard: bool) {
        let Some(v) = self.viewer.clone() else { return };
        let Some(clip) = self.clips.iter().find(|c| c.id == v.clip_id).cloned() else {
            return;
        };
        let exports_dir = self.config.clips_dir.join(FsLibraryStore::EXPORTS_DIR);
        let _ = std::fs::create_dir_all(&exports_dir);
        let out_path = resolve_unique_path(&exports_dir, &format!("{}_export", clip.title), "mp4");

        let req = ExportRequest {
            segments: v.output_segments(&clip.file_path),
            output_path: out_path.clone(),
            target: v.target,
            tracks: v.tracks.clone(),
            frame: v.frame,
            blur: v.edit.blur.clone(),
            encoder: self.status.encoder,
        };
        let store = FsLibraryStore::new(self.config.clips_dir.clone());
        let exported = ClipMetadata {
            id: uuid::Uuid::new_v4().to_string(),
            title: format!("{} (export)", clip.title),
            created_at: chrono::Utc::now(),
            duration_secs: v.trimmed_duration(),
            // Its moments are at other times in the new file.
            events: Vec::new(),
            file_path: out_path.clone(),
            thumbnail_path: None,
            // Exports mix every track into one.
            tracks: vec![AudioTrack::new(TrackKind::Mix, 0)],
            is_full_recording: false,
            made_by_us: true,
            ..clip.clone()
        };

        let tx = self.start_export("Exporting clip in background...");

        // Run FFmpeg export on a background thread so the UI thread never freezes
        std::thread::spawn(move || {
            let mut video = None;
            let message = match (discover_ffmpeg(), JobObject::new()) {
                (Ok(paths), Ok(job)) => match run_export(&paths, &job, &req, |_| true) {
                    Ok(()) => {
                        let _ = store.save_sidecar(&exported);
                        video = Some((out_path.clone(), v.edit.clone()));
                        if copy_to_clipboard {
                            match copy_file_to_clipboard_hdrop(&out_path) {
                                Ok(()) => format!(
                                    "Exported & copied to clipboard: {}",
                                    out_path.display()
                                ),
                                Err(e) => format!("Exported (clipboard error: {e})"),
                            }
                        } else {
                            format!("Saved trim to {}", out_path.display())
                        }
                    }
                    Err(e) => format!("Export failed: {e}"),
                },
                (Err(_), _) => "ffmpeg.exe not found".to_string(),
                (_, Err(_)) => "Failed to create Win32 JobObject".to_string(),
            };
            let _ = tx.send(ExportDone { from_share: copy_to_clipboard, message, video });
        });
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
                self.config.clips_dir = path.clone();
                let save_res = self.config.save_atomic(&self.config_path);
                self.ipc.send_async(IpcRequest::UpdateConfig {
                    config: Box::new(self.config.clone()),
                });
                self.reload_library();
                self.settings_ui.feedback_message = Some(match save_res {
                    Ok(()) => format!("Storage folder updated: {}", path.display()),
                    Err(e) => format!("Updated folder (save warning: {e})"),
                });
            }
            Ok(None) => {
                self.settings_ui.feedback_message = None;
            }
            Err(e) => {
                self.settings_ui.feedback_message = Some(format!("Folder picker error: {e}"));
            }
        }
    }

    fn poll_daemon(&mut self) {
        let (online, status) = self.ipc.snapshot();
        self.daemon_online = online;
        self.status = status;
        if online && self.status.library_version != self.library_version {
            self.library_version = self.status.library_version;
            self.reload_library();
        }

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
                    *existing = updated.clone();
                    // If this clip is currently open in Viewer with an old 0s duration, update trim_end
                    if let Some(vs) = self.viewer.as_mut() {
                        if vs.clip_id == existing.id && vs.trim_end_secs < 1.0 && existing.duration_secs > 1.0 {
                            vs.trim_end_secs = existing.duration_secs;
                        }
                    }
                }
            }
        }

        if let Some(rx) = &self.export_rx {
            if let Ok(done) = rx.try_recv() {
                if let Some(vs) = self.viewer.as_mut() {
                    // Only if nothing was changed, or another clip opened, since it started.
                    if let Some((path, _)) = done.video.filter(|(_, edit)| *edit == vs.edit) {
                        vs.exported = Some(path);
                    }
                    if !done.from_share {
                        vs.status_message = Some(done.message.clone());
                    }
                }
                if done.from_share {
                    self.share_status = Some(done.message);
                }
                self.export_rx = None;
                self.reload_library();
            }
        }
    }

    pub fn render_ui(&mut self, ctx: &egui::Context) {
        self.poll_daemon();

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
                TrayCommand::Quit => {
                    self.player = None;
                    self.tray.remove();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        let open_clip = match &self.route {
            ActiveRoute::Viewer(id) => self.clips.iter().find(|c| c.id == *id).cloned(),
            _ => None,
        };
        let clip_meta = open_clip.as_ref().map(|c| {
            format!(
                "{}p{} • {} • {}",
                c.height,
                c.fps,
                format_bytes(c.size_bytes),
                format_duration(c.duration_secs)
            )
        });
        let page = match (&self.route, &open_clip) {
            (ActiveRoute::Settings, _) => TitlebarPage::Settings,
            (ActiveRoute::Viewer(_), Some(clip)) => TitlebarPage::Clip {
                game: &clip.game,
                meta: clip_meta.as_deref().unwrap_or_default(),
            },
            _ => TitlebarPage::Library,
        };

        egui::TopBottomPanel::top("metal_titlebar")
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                match show_titlebar(
                    ui,
                    ctx,
                    &self.status,
                    self.daemon_online,
                    &self.config.clip_hotkey,
                    page,
                ) {
                    TitlebarAction::BackToLibrary => {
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
                    TitlebarAction::DeleteClip => {
                        self.pending_delete = open_clip.as_ref().map(|c| c.id.clone());
                    }
                    TitlebarAction::Minimize => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    TitlebarAction::ToggleMaximize => {
                        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                    TitlebarAction::Close => {
                        if self.tray.is_active() {
                            // Close-to-tray: hide window while keeping daemon & F8 active
                            self.player = None;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    TitlebarAction::None => {}
                }
            });

        let band = egui::Frame::new().fill(BG_TITLEBAR);
        match self.route {
            ActiveRoute::Library => {
                let dir_label = self
                    .config
                    .clips_dir
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Metal TV")
                    .to_string();
                egui::TopBottomPanel::top("library_toolbar")
                    .frame(band.inner_margin(egui::Margin::symmetric(16, 11)))
                    .show(ctx, |ui| {
                        if let LibraryAction::OpenStorageModal = show_library_toolbar(
                            ui,
                            &self.clips,
                            &mut self.filter,
                            &dir_label,
                            self.used_bytes,
                            self.capped_bytes,
                            self.config.storage_cap_gb,
                        ) {
                            self.show_storage_modal = true;
                        }
                    });
            }
            ActiveRoute::Settings => {
                egui::SidePanel::left("settings_rail")
                    .resizable(false)
                    .exact_width(RAIL_W)
                    .frame(band.inner_margin(egui::Margin::same(12)))
                    .show(ctx, |ui| show_settings_rail(ui, &mut self.settings_ui));
            }
            ActiveRoute::Viewer(_) => {}
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| match self.route.clone() {
                ActiveRoute::Library => {
                    if self.clips.is_empty() {
                        match show_empty_state(
                            ui,
                            self.config.buffer_seconds,
                            &self.config.clip_hotkey,
                        ) {
                            EmptyStateAction::PickSource | EmptyStateAction::OpenSettings => {
                                self.route = ActiveRoute::Settings;
                                self.ipc.send_async(IpcRequest::ListTargets);
                            }
                            EmptyStateAction::None => {}
                        }
                    } else {
                        let visible = filter_clips(&self.clips, &self.filter);
                        if let LibraryAction::OpenClip(id) =
                            show_library_grid(ui, &visible, &mut self.filter, &mut self.thumbs)
                        {
                            self.open_clip_viewer(&id);
                        }
                    }
                }
                ActiveRoute::Viewer(id) => {
                    if let Some(clip) = self.clips.iter().find(|c| c.id == id).cloned() {
                        if self.viewer.is_none() {
                            self.open_clip_viewer(&clip.id);
                        }
                        let ready = self.player.as_ref();
                        if !ready.is_some_and(|p| p.is_same_clip(&clip.file_path)) {
                            self.open_player(&clip);
                        }
                        self.save_edit(&clip);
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
                        let wanted = (vs.range(), vs.looping);
                        if vs.playing && vs.drag.is_none() {
                            if changed || player.playing() != Some(wanted) {
                                player.play_from(vs.playhead_secs, wanted.0, wanted.1);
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
                        }
                        let loading = player.thumbs.poll(ctx) || player.waveforms.is_scanning();
                        if vs.playing || player.video_texture.is_none() {
                            ctx.request_repaint_after(std::time::Duration::from_millis(16));
                        } else if loading || self.export_rx.is_some() {
                            ctx.request_repaint_after(std::time::Duration::from_millis(100));
                        }

                        let act = show_viewer(
                            ui,
                            ctx,
                            &clip,
                            vs,
                            self.status.encoder,
                            self.export_rx.is_some(),
                            &self.mixer,
                            player,
                            &mut self.thumbs,
                            &mut self.blur_presets,
                        );
                        match act {
                            // Playing starts at the top of the next frame.
                            ViewerAction::TogglePlay if !vs.playing => player.stop_playback(),
                            ViewerAction::Seek(at) if vs.playing && vs.drag.is_none() => {
                                player.play_from(at, vs.range(), vs.looping);
                            }
                            ViewerAction::Seek(at) => player.show(at),
                            ViewerAction::AddClip => self.show_add_clip = true,
                            ViewerAction::SavePresets => {
                                let path = blur_presets_path(&self.config_path);
                                if let Err(e) = save_blur_presets(&path, &self.blur_presets) {
                                    vs.status_message = Some(format!("Preset not saved: {e}"));
                                }
                            }
                            ViewerAction::SaveAnimation(format) => self.export_animation(format),
                            ViewerAction::SaveTrim => self.export_current_clip(false),
                            ViewerAction::OpenPrepShare => {
                                self.show_prep_share = true;
                                self.share_status = None;
                            }
                            ViewerAction::TogglePlay | ViewerAction::None => {}
                        }
                        self.save_edit(&clip);
                    } else {
                        self.player = None;
                        self.route = ActiveRoute::Library;
                    }
                }
                ActiveRoute::Settings => {
                    match show_settings(
                        ui,
                        &mut self.config,
                        &mut self.settings_ui,
                        &self.status,
                        self.daemon_online,
                    ) {
                        SettingsAction::SaveAndSync => {
                            let save_res = self.config.save_atomic(&self.config_path);
                            self.ipc.send_async(IpcRequest::UpdateConfig {
                                config: Box::new(self.config.clone()),
                            });
                            self.reload_library();
                            self.settings_ui.feedback_message = Some(match save_res {
                                Ok(()) => "Settings saved and synced.".to_string(),
                                Err(e) => format!("Failed to save settings: {e}"),
                            });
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
                        SettingsAction::None => {}
                    }
                }
            });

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
                    let act = show_prep_share_modal(
                        ctx,
                        &clip,
                        trimmed,
                        self.status.encoder,
                        self.export_rx.is_some(),
                        &mut self.share_platform,
                        &mut vs.target,
                        &mut vs.frame,
                        shareable.as_deref(),
                        self.share_status.as_deref(),
                    );
                    match act {
                        PrepShareAction::Close => self.show_prep_share = false,
                        PrepShareAction::CompressAndCopy => self.export_current_clip(true),
                        PrepShareAction::RevealInExplorer => {
                            if let Some(file) = &shareable {
                                let _ = reveal_in_explorer(file);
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

        if let Some(id) = self.pending_delete.clone() {
            match self.clips.iter().find(|c| c.id == id).cloned() {
                Some(clip) => match show_delete_modal(ctx, &clip) {
                    DeleteModalAction::Confirm => {
                        self.pending_delete = None;
                        // Release the file before removing it.
                        self.player = None;
                        let result = self.store.delete_clip(&clip);
                        match (result, self.viewer.as_mut()) {
                            (Err(e), Some(vs)) => {
                                vs.status_message = Some(format!("Couldn't delete clip: {e}"));
                            }
                            _ => {
                                self.clips.retain(|c| c.id != clip.id);
                                self.count_storage();
                                self.reload_library();
                                self.show_prep_share = false;
                                self.route = ActiveRoute::Library;
                            }
                        }
                    }
                    DeleteModalAction::Cancel => self.pending_delete = None,
                    DeleteModalAction::None => {}
                },
                None => self.pending_delete = None,
            }
        }

        if self.show_storage_modal {
            let dir_str = self.config.clips_dir.to_string_lossy().into_owned();
            match show_storage_modal(
                ctx,
                &dir_str,
                self.used_bytes,
                self.capped_bytes,
                self.clips.len(),
                &mut self.config.storage_cap_gb,
            ) {
                StorageModalAction::Close => {
                    self.show_storage_modal = false;
                    let _ = self.config.save_atomic(&self.config_path);
                }
                StorageModalAction::EnforceCapNow => {
                    if let Some(gb) = self.config.storage_cap_gb {
                        let _ = self
                            .store
                            .enforce_storage_cap(u64::from(gb) * 1024 * 1024 * 1024);
                        self.reload_library();
                    }
                }
                StorageModalAction::OpenFolder => {
                    let _ = reveal_in_explorer(&self.config.clips_dir);
                }
                StorageModalAction::None => {}
            }
        }
    }
}

impl eframe::App for MetalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render_ui(ctx);
        // Without input egui stops repainting, and new clips or status changes wouldn't show.
        let wait = if self.reload_rx.is_some() { 50 } else { 1000 };
        ctx.request_repaint_after(std::time::Duration::from_millis(wait));
    }
}
