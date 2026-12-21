#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use metal_core::brand::APP_NAME;
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::ipc_client::daemon_is_reachable;
use metal_ui::qa_seed::seed_qa_clips;
use metal_ui::win_shell::spawn_sibling_daemon;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let mut clips_dir: Option<PathBuf> = None;
    let mut qa_screen: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--clips-dir" => clips_dir = args.next().map(PathBuf::from),
            "--qa-screen" => qa_screen = args.next(),
            _ => {}
        }
    }

    // Auto-start sibling metal-daemon.exe on normal launch so F8 hotkey & replay buffer work immediately.
    if qa_screen.is_none() && !daemon_is_reachable() {
        let _ = spawn_sibling_daemon();
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([1024.0, 640.0])
            .with_decorations(false)
            .with_transparent(false),
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            metal_ui::theme::apply_theme(&cc.egui_ctx);
            let mut app = MetalApp::new(clips_dir);
            app.tray.attach_event_handlers(cc.egui_ctx.clone());

            if let Some(screen) = qa_screen.as_deref() {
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
                    "viewer" => {
                        if app.clips.is_empty() {
                            let _ = seed_qa_clips(&app.config.clips_dir);
                            app.refresh_library();
                        }
                        if let Some(first_id) = app.clips.first().map(|c| c.id.clone()) {
                            app.open_clip_viewer(&first_id);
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
                    "settings" => {
                        app.route = ActiveRoute::Settings;
                    }
                    _ => {}
                }
            }

            Ok(Box::new(app))
        }),
    )
}
