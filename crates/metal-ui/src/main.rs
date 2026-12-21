#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use metal_core::brand::APP_NAME;
use metal_ui::app::MetalApp;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let mut clips_dir: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--clips-dir" {
            clips_dir = args.next().map(PathBuf::from);
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([920.0, 600.0])
            .with_decorations(false)
            .with_transparent(false),
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(MetalApp::new(clips_dir)))
        }),
    )
}
