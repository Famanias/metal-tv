#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use metal_core::config::ToastCorner;
use metal_toast::hud::run_hud;
use metal_toast::render::{render_toast, save_toast_png, ToastContent};
use metal_toast::window::show_toast_window;
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let mut content = ToastContent::default();
    let mut corner = ToastCorner::TopRight;
    let mut duration_ms = 2600u64;
    let mut dump_png: Option<PathBuf> = None;
    let mut hud_pipe: Option<String> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--title" => {
                if let Some(v) = args.next() {
                    content.title = v;
                }
            }
            "--subtitle" => {
                if let Some(v) = args.next() {
                    content.subtitle = v;
                }
            }
            "--hotkey" => {
                if let Some(v) = args.next() {
                    content.hotkey = v;
                }
            }
            "--failed" => content.failed = true,
            "--corner" => {
                if let Some(v) = args.next() {
                    corner = match v.as_str() {
                        "top_left" | "top-left" => ToastCorner::TopLeft,
                        "bottom_left" | "bottom-left" => ToastCorner::BottomLeft,
                        "bottom_right" | "bottom-right" => ToastCorner::BottomRight,
                        _ => ToastCorner::TopRight,
                    };
                }
            }
            "--duration-ms" => {
                if let Some(v) = args.next() {
                    if let Ok(ms) = v.parse::<u64>() {
                        duration_ms = ms;
                    }
                }
            }
            // Stays open, showing the status of the recorder on this pipe.
            "--hud" => hud_pipe = args.next(),
            "--dump-png" => {
                if let Some(v) = args.next() {
                    dump_png = Some(PathBuf::from(v));
                }
            }
            _ => {}
        }
    }

    if let Some(pipe) = hud_pipe {
        run_hud(pipe, corner);
        return;
    }

    let pixmap = render_toast(&content);
    if let Some(path) = dump_png {
        if let Err(err) = save_toast_png(&pixmap, &path) {
            eprintln!("Failed to save toast PNG: {err}");
            std::process::exit(1);
        }
        return;
    }

    show_toast_window(&pixmap, corner, duration_ms);
}
