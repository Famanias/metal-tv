#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use metal_core::brand::{APP_NAME, ICON_PNG, OLD_APP_NAME};
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::ipc_client::start_recorder;
use metal_ui::jobs::Then;
use metal_ui::qa_seed::{seed_qa_clips, show_qa_drive, show_qa_auto_clips, show_qa_webcam};
use metal_ui::startup::{
    is_already_open, keep_running_while_hidden, show_open_copy, start_hidden, WindowMemory,
    MIN_SIZE, TRAY_FLAG, USUAL_SIZE, WAIT_PID_FLAG,
};
use metal_ui::updates::{remove_startup_entry, UpdateStatus};
use metal_ui::views::full_screen::FullScreen;
use metal_ui::views::rename_modal::Renaming;
use metal_ui::views::library::{DriveFilter, DRIVE_FILTER_MENU};
use metal_ui::views::settings::SettingsSection;
use metal_ui::win_shell::wait_for_process_exit;
use std::path::PathBuf;
use std::time::Duration;
use windows::core::w;

fn main() -> eframe::Result<()> {
    // Must come first: the installer runs this program for a moment when it uninstalls the app.
    // Downloaded updates wait for the user instead of installing at the next start.
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .on_before_uninstall_fast_callback(|_| remove_startup_entry())
        .run();

    let mut clips_dir: Option<PathBuf> = None;
    let mut qa_screen: Option<String> = None;
    let mut in_tray = false;
    let mut wait_pid: Option<u32> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--clips-dir" => clips_dir = args.next().map(PathBuf::from),
            "--qa-screen" => qa_screen = args.next(),
            TRAY_FLAG => in_tray = true,
            WAIT_PID_FLAG => wait_pid = args.next().and_then(|s| s.parse().ok()),
            _ => {}
        }
    }

    if let Some(pid) = wait_pid {
        wait_for_process_exit(pid, Duration::from_secs(10));
    }

    // One copy is enough: opening the app again shows the window that's there.
    let normal = clips_dir.is_none() && qa_screen.is_none();
    if normal && is_already_open(w!("Local\\MetalTvAppOpen")) && (in_tray || show_open_copy()) {
        return Ok(());
    }

    // Test folders and QA screens never touch the recorder.
    if normal {
        std::thread::spawn(start_recorder);
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            // Names the folder with the window's saved size, and is never shown.
            .with_app_id(OLD_APP_NAME)
            .with_icon(eframe::icon_data::from_png_bytes(ICON_PNG).unwrap_or_default())
            .with_inner_size(USUAL_SIZE)
            .with_min_inner_size(MIN_SIZE)
            .with_resizable(true)
            .with_decorations(false)
            .with_transparent(false)
            // A QA capture mustn't take the keyboard from whatever is in use.
            .with_active(!in_tray && qa_screen.is_none()),
        // QA captures need a predictable size and must not read or overwrite the real window state.
        persist_window: qa_screen.is_none(),
        persistence_path: clips_dir.as_ref().map(|dir| dir.join("qa-window.ron")),
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            metal_ui::theme::apply_theme(&cc.egui_ctx);
            let mut app = MetalApp::new(clips_dir);
            app.tray.attach_event_handlers(cc.egui_ctx.clone(), app.jobs.clone());
            app.window = WindowMemory::new(cc);
            keep_running_while_hidden(cc);
            if in_tray {
                start_hidden(cc);
            }

            if let Some(screen) = qa_screen.as_deref() {
                // `drive-waiting` shows a state of the Google Drive card. `library-drive`,
                // `library-list-drive`, `library-filter-drive` and `delete-drive` are those screens while it's connected.
                if let Some(state) = screen.strip_prefix("drive-") {
                    show_qa_drive(&mut app, state, &cc.egui_ctx);
                    app.route = ActiveRoute::Settings;
                    app.settings_ui.active_section = SettingsSection::Share;
                }
                let on_drive = screen.strip_suffix("-drive");
                let screen = on_drive.unwrap_or(screen);
                app.mixer.quiet.store(true, std::sync::atomic::Ordering::Relaxed);
                // These run off the screen while the real mouse is busy elsewhere.
                app.jobs.desktop.over_another_window = || false;
                app.jobs.desktop.drag_files = |_| {};
                match screen {
                    "empty" => {
                        app.clips.clear();
                        app.used_bytes = 0;
                        app.route = ActiveRoute::Library;
                    }
                    "library" => {
                        if app.clips.is_empty() {
                            let _ = seed_qa_clips(&app.config.clips_dir);
                            app.refresh_library();
                        }
                        app.route = ActiveRoute::Library;
                    }
                    "viewer" | "full-screen" => {
                        if app.clips.is_empty() {
                            let _ = seed_qa_clips(&app.config.clips_dir);
                            app.refresh_library();
                        }
                        if let Some(first_id) = app.clips.first().map(|c| c.id.clone()) {
                            app.open_clip_viewer(&first_id);
                        }
                        if screen == "full-screen" {
                            app.full_screen = FullScreen::in_window();
                        }
                    }
                    "viewer-blur" | "viewer-edit" | "add-clip" => {
                        if let Some(clip) = app.clips.first().cloned() {
                            app.open_clip_viewer(&clip.id);
                            app.show_add_clip = screen == "add-clip";
                            if let Some(vs) = app.viewer.as_mut() {
                                vs.playing = false;
                                vs.blur.open = screen == "viewer-blur";
                                if screen != "viewer-blur" {
                                    vs.start_editing(&clip);
                                }
                                // The picture is decoded once the player is told to show it.
                                app.player = None;
                            }
                        }
                    }
                    "prep-share" => {
                        if app.clips.is_empty() {
                            let _ = seed_qa_clips(&app.config.clips_dir);
                            app.refresh_library();
                        }
                        if let Some(first_id) = app.clips.first().map(|c| c.id.clone()) {
                            app.open_clip_viewer(&first_id);
                            app.show_prep_share = true;
                        }
                    }
                    "settings" | "settings-audio" | "settings-hotkeys" | "settings-storage"
                    | "settings-share" | "settings-webcam" | "settings-auto-clips" => {
                        app.route = ActiveRoute::Settings;
                        app.settings_ui.active_section = match screen {
                            "settings-auto-clips" => SettingsSection::AutoClips,
                            "settings-audio" => SettingsSection::AudioTracks,
                            "settings-hotkeys" => SettingsSection::Hotkeys,
                            "settings-storage" => SettingsSection::Storage,
                            "settings-share" => SettingsSection::Share,
                            _ => SettingsSection::CaptureVideo,
                        };
                        if screen == "settings-webcam" {
                            show_qa_webcam(&mut app);
                        }
                        if screen == "settings-auto-clips" {
                            show_qa_auto_clips(&mut app);
                        }
                    }
                    // Two queued exports of the first clip. Seeded clips aren't real videos, so
                    // theirs fail; use a folder with a real one to see progress.
                    "jobs" => {
                        if app.clips.is_empty() {
                            let _ = seed_qa_clips(&app.config.clips_dir);
                            app.refresh_library();
                        }
                        if let Some(first_id) = app.clips.first().map(|c| c.id.clone()) {
                            app.open_clip_viewer(&first_id);
                            app.export_current_clip(Then::Keep);
                            app.export_current_clip(Then::Keep);
                        }
                    }
                    "shortcuts" => app.show_shortcuts = true,
                    "settings-updates" => {
                        app.route = ActiveRoute::Settings;
                        app.settings_ui.active_section = SettingsSection::Updates;
                        app.updates.status = UpdateStatus::Ready(Box::new(velopack::VelopackAsset {
                            Version: "9.9.9".into(),
                            ..Default::default()
                        }));
                    }
                    "library-list" | "library-selected" | "library-selected-list" | "library-filter" | "storage" | "delete" | "rename" | "quit" => {
                        if app.clips.is_empty() {
                            let _ = seed_qa_clips(&app.config.clips_dir);
                            app.refresh_library();
                        }
                        app.filter.grid_mode = !screen.ends_with("-list");
                        if screen == "library-filter" {
                            app.filter.drive = DriveFilter::There;
                            cc.egui_ctx.memory_mut(|m| m.open_popup(egui::Id::new(DRIVE_FILTER_MENU)));
                        }
                        app.show_storage_modal = screen == "storage";
                        if screen == "quit" {
                            app.config.close_quits = true; // Not saved, so there's something to ask.
                            app.ask_quit = true;
                        }
                        if screen.starts_with("library-selected") {
                            let some: Vec<_> = app.clips.iter().skip(1).step_by(2).take(4).collect();
                            app.filter.selection.all(&some);
                        }
                        if let Some(clip) = app.clips.first().filter(|_| screen == "rename") {
                            app.renaming = Some(Renaming::new(clip.id.clone(), clip.title.clone()));
                        }
                        if screen == "delete" {
                            app.pending_delete = app.clips.first().map(|c| c.id.clone());
                        }
                    }
                    _ => {}
                }
                if on_drive.is_some() {
                    show_qa_drive(&mut app, "uploading", &cc.egui_ctx);
                }
            }

            Ok(Box::new(app))
        }),
    )
}
