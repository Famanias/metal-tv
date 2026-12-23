//! Waveforms of the clips on the timeline, scanned in the background and saved beside each clip.

use metal_core::library::FsLibraryStore;
use metal_core::models::AudioTrack;
use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::waveform::{scan_waveform, Waveform};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub struct Waveforms {
    ffmpeg: Option<(FfmpegPaths, Arc<JobObject>)>,
    known: HashMap<PathBuf, Arc<Mutex<Waveform>>>,
    scanning: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Waveforms {
    /// The sound is read in `job`, so stopping that lets go of the videos.
    pub fn new(paths: Option<FfmpegPaths>, job: Option<Arc<JobObject>>) -> Self {
        Self {
            ffmpeg: paths.zip(job),
            known: HashMap::new(),
            scanning: Arc::default(),
            stop: Arc::default(),
        }
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::Relaxed) > 0
    }

    /// Whatever is known of a clip's waveform so far. The first call starts the scan.
    pub fn get(&mut self, source: &Path, tracks: &[AudioTrack]) -> Arc<Mutex<Waveform>> {
        if let Some(known) = self.known.get(source) {
            return Arc::clone(known);
        }
        let wave = Arc::new(Mutex::new(Waveform::empty(tracks)));
        self.known.insert(source.to_path_buf(), Arc::clone(&wave));
        if let Some((paths, job)) = self.ffmpeg.clone() {
            let (source, tracks) = (source.to_path_buf(), tracks.to_vec());
            let (wave, stop) = (Arc::clone(&wave), Arc::clone(&self.stop));
            let scanning = Arc::clone(&self.scanning);
            scanning.fetch_add(1, Ordering::Relaxed);
            std::thread::spawn(move || {
                load_or_scan(&paths, &job, &source, &tracks, &wave, &stop);
                scanning.fetch_sub(1, Ordering::Relaxed);
            });
        }
        wave
    }
}

impl Drop for Waveforms {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn load_or_scan(
    paths: &FfmpegPaths,
    job: &JobObject,
    source: &Path,
    tracks: &[AudioTrack],
    wave: &Mutex<Waveform>,
    stop: &AtomicBool,
) {
    let cache = FsLibraryStore::waveform_path_for(source);
    let Ok(bytes) = std::fs::metadata(source).map(|m| m.len()) else {
        return;
    };
    if let Some(saved) = Waveform::load(&cache, bytes, tracks) {
        *wave.lock().unwrap() = saved;
        return;
    }
    let result = scan_waveform(paths, job, source, tracks, |peaks| {
        wave.lock().unwrap().peaks.extend_from_slice(peaks);
        !stop.load(Ordering::Relaxed)
    });
    if result.is_ok() && !stop.load(Ordering::Relaxed) {
        // Only a cache: without it the clip is scanned again next time.
        let _ = wave.lock().unwrap().save(&cache, bytes);
    }
}
