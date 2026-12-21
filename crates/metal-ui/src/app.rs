use crate::ipc_client::DaemonIpcClient;
use crate::theme::{apply_theme, BG_CANVAS};
use crate::views::empty_state::{show_empty_state, EmptyStateAction};
use crate::views::library::{
    filter_clips, show_library_grid, show_library_toolbar, LibraryAction, LibraryFilterState,
};
use crate::views::storage_modal::{show_storage_modal, StorageModalAction};
use crate::views::titlebar::{show_titlebar, TitlebarAction};
use metal_core::config::{default_config_path, AppConfig};
use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::library::FsLibraryStore;
use metal_core::models::{CaptureStatus, ClipMetadata};
use metal_core::traits::LibraryStore;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveRoute {
    Library,
    Viewer(String),
    Settings,
}

pub struct MetalApp {
    pub config: AppConfig,
    pub config_path: PathBuf,
    pub store: FsLibraryStore,
    pub ipc: DaemonIpcClient,
    pub daemon_online: bool,
    pub status: CaptureStatus,
    pub clips: Vec<ClipMetadata>,
    pub used_bytes: u64,
    pub route: ActiveRoute,
    pub filter: LibraryFilterState,
    pub show_storage_modal: bool,
    pub show_prep_share: bool,
    pub last_poll: Instant,
}

impl MetalApp {
    pub fn new(clips_dir_override: Option<PathBuf>) -> Self {
        let config_path = default_config_path();
        let mut config = AppConfig::load_or_default(&config_path).unwrap_or_default();
        if let Some(dir) = clips_dir_override {
            config.clips_dir = dir;
        }
        let store = FsLibraryStore::new(config.clips_dir.clone());
        let clips = store.list_clips().unwrap_or_default();
        let used_bytes = clips.iter().map(|c| c.size_bytes).sum();

        Self {
            config,
            config_path,
            store,
            ipc: DaemonIpcClient::default(),
            daemon_online: false,
            status: CaptureStatus::default(),
            clips,
            used_bytes,
            route: ActiveRoute::Library,
            filter: LibraryFilterState::default(),
            show_storage_modal: false,
            show_prep_share: false,
            last_poll: Instant::now() - Duration::from_secs(10),
        }
    }

    pub fn refresh_library(&mut self) {
        self.store = FsLibraryStore::new(self.config.clips_dir.clone());
        self.clips = self.store.list_clips().unwrap_or_default();
        self.used_bytes = self.clips.iter().map(|c| c.size_bytes).sum();
    }

    fn poll_daemon(&mut self) {
        if self.last_poll.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_poll = Instant::now();
        match self.ipc.send(&IpcRequest::GetStatus) {
            Ok(IpcResponse::Status { status }) => {
                self.daemon_online = true;
                self.status = status;
            }
            _ => {
                self.daemon_online = false;
            }
        }
    }
}

impl eframe::App for MetalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        apply_theme(ctx);
        self.poll_daemon();

        let (back_label, page_sub) = match &self.route {
            ActiveRoute::Library => (None, None),
            ActiveRoute::Viewer(_) => (Some("Library"), Some("Clip Viewer")),
            ActiveRoute::Settings => (Some("Library"), Some("Settings")),
        };

        egui::TopBottomPanel::top("metal_titlebar")
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                match show_titlebar(
                    ui,
                    ctx,
                    &self.status,
                    self.daemon_online,
                    back_label,
                    page_sub,
                ) {
                    TitlebarAction::BackToLibrary => self.route = ActiveRoute::Library,
                    TitlebarAction::OpenSettings => self.route = ActiveRoute::Settings,
                    TitlebarAction::Minimize => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    TitlebarAction::ToggleMaximize => {
                        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                    TitlebarAction::Close => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    TitlebarAction::None => {}
                }
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CANVAS).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| match self.route.clone() {
                ActiveRoute::Library => {
                    let dir_label = self
                        .config
                        .clips_dir
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Metal TV")
                        .to_string();
                    if let LibraryAction::OpenStorageModal = show_library_toolbar(
                        ui,
                        &self.clips,
                        &mut self.filter,
                        &dir_label,
                        self.used_bytes,
                        self.config.storage_cap_gb,
                    ) {
                        self.show_storage_modal = true;
                    }
                    ui.add_space(12.0);

                    if self.clips.is_empty() {
                        match show_empty_state(
                            ui,
                            self.config.buffer_seconds,
                            &self.config.clip_hotkey,
                        ) {
                            EmptyStateAction::PickSource | EmptyStateAction::OpenSettings => {
                                self.route = ActiveRoute::Settings;
                            }
                            EmptyStateAction::None => {}
                        }
                    } else {
                        let visible = filter_clips(&self.clips, &self.filter);
                        if let LibraryAction::OpenClip(id) =
                            show_library_grid(ui, &visible, &mut self.filter)
                        {
                            self.route = ActiveRoute::Viewer(id);
                        }
                    }
                }
                ActiveRoute::Viewer(id) => {
                    ui.label(format!("Viewer for clip {id}"));
                }
                ActiveRoute::Settings => {
                    ui.label("Settings");
                }
            });

        if self.show_storage_modal {
            let dir_str = self.config.clips_dir.to_string_lossy().into_owned();
            match show_storage_modal(
                ctx,
                &dir_str,
                self.used_bytes,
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
                        self.refresh_library();
                    }
                }
                StorageModalAction::OpenFolder => {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(&self.config.clips_dir)
                        .spawn();
                }
                StorageModalAction::None => {}
            }
        }
    }
}
