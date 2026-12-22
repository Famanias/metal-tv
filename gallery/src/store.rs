//! Clips on disk: `<id>.mp4` plus `<id>.json`. The list is also kept in memory.

use crate::mp4;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    #[serde(skip)]
    pub id: String,
    #[serde(skip)]
    pub size: u64,
    pub name: String,
    /// Seconds since 1970.
    pub created: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Default)]
struct Inner {
    /// Oldest first.
    clips: Vec<Clip>,
    /// Bytes promised to uploads that are still running.
    reserved: u64,
}

pub struct Store {
    dir: PathBuf,
    max_total: u64,
    inner: Mutex<Inner>,
}

/// 128 random bits as hex, so links can't be guessed.
pub fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the system random generator works");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unix_time(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Store {
    pub fn open(dir: &Path, max_total: u64) -> io::Result<Arc<Self>> {
        fs::create_dir_all(dir)?;
        let mut clips = Vec::new();
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let ext = path.extension().and_then(|e| e.to_str());
            let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            if ext == Some("part") {
                // Left by a crash or power cut during an upload.
                fs::remove_file(&path)?;
            } else if ext == Some("mp4") {
                let meta = fs::metadata(&path)?;
                // A clip whose details are lost is still listed, so it can be watched and deleted.
                let mut clip = fs::read(path.with_extension("json"))
                    .ok()
                    .and_then(|json| serde_json::from_slice(&json).ok())
                    .unwrap_or_else(|| Clip {
                        name: "Clip".into(),
                        created: meta.modified().map_or(0, unix_time),
                        ..Clip::default()
                    });
                clip.id = id.to_string();
                clip.size = meta.len();
                clips.push(clip);
            }
        }
        clips.sort_by_key(|c| c.created);
        Ok(Arc::new(Self {
            dir: dir.to_path_buf(),
            max_total,
            inner: Mutex::new(Inner { clips, reserved: 0 }),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn video_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.mp4"))
    }

    pub fn get(&self, id: &str) -> Option<Clip> {
        self.lock().clips.iter().find(|c| c.id == id).cloned()
    }

    /// One page of clips, newest first, and the total number of clips.
    pub fn page(&self, skip: usize, count: usize) -> (Vec<Clip>, usize) {
        let inner = self.lock();
        let page = inner.clips.iter().rev().skip(skip).take(count).cloned().collect();
        (page, inner.clips.len())
    }

    /// Sets space aside for an upload, or returns `None` when it wouldn't fit.
    pub fn reserve(self: &Arc<Self>, size: u64) -> Option<Upload> {
        let mut inner = self.lock();
        let used = inner.clips.iter().map(|c| c.size).sum::<u64>() + inner.reserved;
        if used.checked_add(size)? > self.max_total {
            return None;
        }
        inner.reserved += size;
        Some(Upload { store: self.clone(), id: random_hex::<16>(), size, done: false })
    }

    pub fn delete(&self, id: &str) -> io::Result<bool> {
        let mut inner = self.lock();
        let Some(at) = inner.clips.iter().position(|c| c.id == id) else {
            return Ok(false);
        };
        let video = self.video_path(id);
        match fs::remove_file(&video) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let _ = fs::remove_file(video.with_extension("json"));
        inner.clips.remove(at);
        Ok(true)
    }
}

/// An upload in progress. Dropping it before `finish` succeeds removes everything it wrote.
pub struct Upload {
    store: Arc<Store>,
    id: String,
    size: u64,
    done: bool,
}

impl Upload {
    pub fn part_path(&self) -> PathBuf {
        self.store.video_path(&self.id).with_extension("part")
    }

    /// Checks the received file and publishes it. Returns the clip id.
    pub fn finish(mut self, name: String) -> io::Result<String> {
        let part = self.part_path();
        let video = self.store.video_path(&self.id);
        let (width, height) = mp4::video_size(&mut fs::File::open(&part)?)?;
        let created = unix_time(SystemTime::now());
        let clip = Clip { id: self.id.clone(), size: self.size, name, created, width, height };
        fs::write(video.with_extension("json"), serde_json::to_vec(&clip)?)?;
        // The rename is what makes the clip exist, so it comes last.
        fs::rename(&part, &video)?;
        let mut inner = self.store.lock();
        inner.reserved -= self.size;
        inner.clips.push(clip);
        drop(inner);
        self.done = true;
        Ok(self.id.clone())
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        if !self.done {
            let part = self.part_path();
            let _ = fs::remove_file(&part);
            let _ = fs::remove_file(part.with_extension("json"));
            self.store.lock().reserved -= self.size;
        }
    }
}
