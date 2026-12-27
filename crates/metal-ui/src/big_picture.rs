//! The large picture at the top of the library. Only one is ever kept.

use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use metal_core::models::ClipMetadata;
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::thumbnail::large_picture;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// The clip's thumbnail is part of it: a new one means that something else is hidden, or that
/// another moment was chosen.
#[derive(Clone, PartialEq)]
struct Key {
    video: PathBuf,
    thumbnail: TextureId,
    size: (u32, u32),
}

#[derive(Default)]
pub struct BigPicture {
    shown: Option<(Key, TextureHandle)>,
    /// The one being made.
    making: Option<(Key, Receiver<ColorImage>)>,
    failed: Option<Key>,
}

/// The size to make it in for a window this many pixels wide. In steps, so that resizing the
/// window doesn't make a new one all the time.
fn size_for(pixels: f32) -> (u32, u32) {
    let w = [960, 1280, 1920].into_iter().find(|w| *w as f32 >= pixels).unwrap_or(1920);
    (w, w * 9 / 16)
}

impl BigPicture {
    /// The large picture of `clip` once there is one, for a space of `width` points. Until then
    /// its thumbnail has to do.
    pub fn get(
        &mut self,
        ctx: &Context,
        clip: &ClipMetadata,
        thumbnail: TextureId,
        seek: f64,
        width: f32,
    ) -> Option<&TextureHandle> {
        let size = size_for(width * ctx.pixels_per_point());
        let key = Key { video: clip.file_path.clone(), thumbnail, size };
        if let Some((made_for, made)) = &self.making {
            match made.try_recv() {
                _ if *made_for != key => self.making = None,
                Ok(picture) => {
                    let texture = ctx.load_texture("big_picture", picture, TextureOptions::LINEAR);
                    self.shown = Some((key.clone(), texture));
                    self.making = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.failed = Some(key.clone());
                    self.making = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        // While only the size is new, the one there is stays.
        let same = |k: &Key| k.video == key.video && k.thumbnail == key.thumbnail;
        self.shown.take_if(|(k, _)| !same(k));
        let current = self.shown.as_ref().is_some_and(|(k, _)| *k == key);
        if !current && self.making.is_none() && self.failed.as_ref() != Some(&key) {
            self.make(ctx, key, seek);
        }
        self.shown.as_ref().map(|(_, texture)| texture)
    }

    fn make(&mut self, ctx: &Context, key: Key, seek: f64) {
        let (tx, rx) = channel();
        let (video, size, ctx) = (key.video.clone(), key.size, ctx.clone());
        self.making = Some((key, rx));
        std::thread::spawn(move || {
            let make = || {
                let job = JobObject::new().ok()?;
                let jpeg = large_picture(&discover_ffmpeg().ok()?, &job, &video, seek, size).ok()?;
                let picture = image::load_from_memory(&jpeg).ok()?.into_rgba8();
                let size = [picture.width() as usize, picture.height() as usize];
                Some(ColorImage::from_rgba_unmultiplied(size, &picture))
            };
            if let Some(picture) = make() {
                let _ = tx.send(picture);
            }
            drop(tx);
            ctx.request_repaint();
        });
    }

    /// Lets go of it while the library isn't on screen.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_follows_the_window_in_steps_and_has_a_limit() {
        assert_eq!(size_for(800.0), (960, 540));
        assert_eq!(size_for(1280.0), (1280, 720));
        assert_eq!(size_for(1281.0), (1920, 1080));
        assert_eq!(size_for(3840.0), (1920, 1080));
    }
}
