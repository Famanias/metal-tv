//! Saves one moment of a clip as a picture, where the screenshots are.

use crate::playback::Timeline;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use metal_core::library::SCREENSHOTS_DIR;
use metal_core::sanitize::{build_clip_filename, resolve_unique_path};
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ffmpeg::job_object::JobObject;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Saves what `timeline` shows at `at` seconds, as large as the video itself.
pub fn save_frame(mut timeline: Timeline, at: f64, library: &Path, game: &str) -> Result<PathBuf, String> {
    timeline.room = (16_384, 16_384);
    let paths = discover_ffmpeg().map_err(|e| e.to_string())?;
    let job = JobObject::new().map_err(|e| e.to_string())?;
    let picture = timeline.still(&paths, &job, at).ok_or("this moment of the video can't be read")?;
    let [w, h] = picture.image.size;
    let rgb: Vec<u8> = picture.image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&rgb, w as u32, h as u32, ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    write_new(&library.join(SCREENSHOTS_DIR), game, &png).map_err(|e| e.to_string())
}

/// Writes a file named like a screenshot. One that's there already is never replaced.
fn write_new(dir: &Path, game: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let name = build_clip_filename(game, chrono::Local::now());
    loop {
        let path = resolve_unique_path(dir, name.trim_end_matches(".mp4"), "png");
        // The recorder may have taken a screenshot of this name just now.
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            file => file?,
        };
        if let Err(e) = file.write_all(bytes) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        return Ok(path);
    }
}
