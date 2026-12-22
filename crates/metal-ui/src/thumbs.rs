//! Small frames for the timeline, decoded in the background as they come into view.

use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::preview::decode_thumb_rgba;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

const SIZE: (u32, u32) = (128, 72);
/// Moments are rounded to this, so small moves of the timeline reuse frames.
const STEP_SECS: f64 = 0.5;
/// About 9 MB of pictures.
const MAX_KEPT: usize = 250;

type Key = (PathBuf, u64);

pub struct Thumbs {
    ask: Sender<Key>,
    done: Receiver<(Key, Option<Vec<u8>>)>,
    /// `None` while waiting, or when the frame couldn't be decoded.
    kept: HashMap<Key, Option<egui::TextureHandle>>,
    waiting: usize,
}

impl Thumbs {
    pub fn new(paths: Option<FfmpegPaths>) -> Self {
        let (ask, asked) = channel::<Key>();
        let (tx, done) = channel();
        std::thread::spawn(move || {
            let Some((paths, job)) = paths.zip(JobObject::new().ok()) else {
                return;
            };
            let mut todo: Vec<Key> = Vec::new();
            loop {
                if todo.is_empty() {
                    let Ok(key) = asked.recv() else { break };
                    todo.push(key);
                }
                todo.extend(asked.try_iter());
                // Newest first: that's what's on screen now.
                let key = todo.pop().unwrap();
                let secs = key.1 as f64 * STEP_SECS;
                let frame = decode_thumb_rgba(&paths, &job, &key.0, secs, SIZE);
                if tx.send((key, frame)).is_err() {
                    break;
                }
            }
        });
        Self {
            ask,
            done,
            kept: HashMap::new(),
            waiting: 0,
        }
    }

    /// Takes in finished frames. Returns whether more are on the way.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        while let Ok((key, frame)) = self.done.try_recv() {
            self.waiting = self.waiting.saturating_sub(1);
            let texture = frame.map(|rgba| {
                let size = [SIZE.0 as usize, SIZE.1 as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                ctx.load_texture("timeline_thumb", image, egui::TextureOptions::LINEAR)
            });
            self.kept.insert(key, texture);
        }
        if self.kept.len() > MAX_KEPT && self.waiting == 0 {
            self.kept.clear();
        }
        self.waiting > 0
    }

    pub fn get(&mut self, source: &Path, secs: f64) -> Option<&egui::TextureHandle> {
        let key = (source.to_path_buf(), (secs.max(0.0) / STEP_SECS) as u64);
        if !self.kept.contains_key(&key) && self.ask.send(key.clone()).is_ok() {
            self.kept.insert(key.clone(), None);
            self.waiting += 1;
        }
        self.kept.get(&key)?.as_ref()
    }
}
