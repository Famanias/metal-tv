//! Small frames for the timeline, decoded in the background as they come into view.

use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::preview::decode_thumb_rgba;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};

const SIZE: (u32, u32) = (128, 72);
/// Moments are rounded to this, so small moves of the timeline reuse frames.
const STEP_SECS: f64 = 0.5;
/// About 9 MB of pictures.
const MAX_KEPT: usize = 250;
/// Most of the time goes into starting FFmpeg, so a few at once fill the timeline sooner.
const WORKERS: usize = 3;

type Key = (PathBuf, u64);

#[derive(Default)]
struct Queue {
    /// Frames on screen that are still missing, replaced every time the timeline is drawn.
    wanted: VecDeque<Key>,
    busy: HashSet<Key>,
    closed: bool,
}

pub struct Thumbs {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    done: Receiver<(Key, Option<Vec<u8>>)>,
    /// `None` when the frame couldn't be decoded.
    kept: HashMap<Key, Option<egui::TextureHandle>>,
    missing: VecDeque<Key>,
}

impl Thumbs {
    /// The frames are decoded in `job`, so stopping that lets go of the videos.
    pub fn new(paths: Option<FfmpegPaths>, job: Option<Arc<JobObject>>) -> Self {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let (tx, done) = channel();
        for (paths, job) in std::iter::repeat_n(paths.zip(job), WORKERS).flatten() {
            let (queue, tx) = (Arc::clone(&queue), tx.clone());
            std::thread::spawn(move || {
                let (lock, more) = &*queue;
                loop {
                    let idle = |q: &mut Queue| q.wanted.is_empty() && !q.closed;
                    let mut q = more.wait_while(lock.lock().unwrap(), idle).unwrap();
                    let Some(key) = q.wanted.pop_front().filter(|_| !q.closed) else {
                        return;
                    };
                    q.busy.insert(key.clone());
                    drop(q);
                    let secs = key.1 as f64 * STEP_SECS;
                    let frame = decode_thumb_rgba(&paths, &job, &key.0, secs, SIZE);
                    if tx.send((key, frame)).is_err() {
                        return;
                    }
                }
            });
        }
        Self {
            queue,
            done,
            kept: HashMap::new(),
            missing: VecDeque::new(),
        }
    }

    /// Takes in finished frames and asks for the ones still missing. Call once per frame.
    /// Returns whether any are on the way.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        if self.kept.len() > MAX_KEPT {
            self.kept.clear();
        }
        let (lock, more) = &*self.queue;
        let mut queue = lock.lock().unwrap();
        while let Ok((key, frame)) = self.done.try_recv() {
            let texture = frame.map(|rgba| {
                let size = [SIZE.0 as usize, SIZE.1 as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                ctx.load_texture("timeline_thumb", image, egui::TextureOptions::LINEAR)
            });
            queue.busy.remove(&key);
            self.kept.insert(key, texture);
        }
        queue.wanted = std::mem::take(&mut self.missing);
        let Queue { wanted, busy, .. } = &mut *queue;
        wanted.retain(|key| !busy.contains(key) && !self.kept.contains_key(key));
        more.notify_all();
        !wanted.is_empty() || !busy.is_empty()
    }

    pub fn get(&mut self, source: &Path, secs: f64) -> Option<&egui::TextureHandle> {
        let key = (source.to_path_buf(), (secs.max(0.0) / STEP_SECS) as u64);
        if !self.kept.contains_key(&key) {
            self.missing.push_back(key);
            return None;
        }
        self.kept.get(&key)?.as_ref()
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        let (lock, more) = &*self.queue;
        lock.lock().unwrap().closed = true;
        more.notify_all();
    }
}
