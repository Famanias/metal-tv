use crate::capture_timing::{timed, CaptureTiming};
use crate::frame_counts::{FrameCounts, FrameTally};
use crate::pipe_feeder::{DropOldestQueue, OutboundNamedPipe};
use crate::ring_buffer::{FragmentRingBuffer, RingError};
use crate::screenshot::Frame;
use metal_core::models::{EncoderKind, ResolutionPreset, SessionEvent, TrackKind};
use metal_core::traits::{AudioBackend, CaptureBackend, Patch};
use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::fmp4::{video_frame_count, Fmp4Event, Fmp4Parser};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::pipeline::{build_capture_args, CaptureOutputMode, CapturePipelineConfig};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RecorderError {
    #[error("Pipe error: {0}")]
    Pipe(#[from] crate::pipe_feeder::PipeError),
    #[error("Job error: {0}")]
    Job(#[from] metal_ffmpeg::job_object::JobError),
    #[error("Ring buffer error: {0}")]
    Ring(#[from] RingError),
}

/// How long a finished recording gets to drain its pipes and close its file.
const FINISH_TIMEOUT: Duration = Duration::from_secs(10);
/// A replay save waits for the fragment holding the moment it was requested. Fragments last a
/// second and reach us a little after they end.
const FRAGMENT_LATENCY: Duration = Duration::from_millis(300);
const FRAGMENT_WAIT: Duration = Duration::from_secs(2);

/// Losslessly rewrites a fragmented MP4 as a normal one: timestamps from zero, seek index first.
/// `src` may be `pipe:0`.
pub(crate) fn remux_command(ffmpeg: &Path, src: &Path, dest: &Path) -> Command {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(src)
        .args(["-map", "0", "-c", "copy", "-avoid_negative_ts", "make_zero"])
        .args(["-movflags", "+faststart", "-f", "mp4"])
        .arg(dest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn remux(ffmpeg: &Path, src: &Path, dest: &Path) -> std::io::Result<u64> {
    let tmp = dest.with_extension("remux.tmp");
    let ok = JobObject::new().ok().and_then(|job| {
        let mut child = job.spawn_hidden(&mut remux_command(ffmpeg, src, &tmp)).ok()?;
        child.wait().ok()?.success().then_some(())
    });
    if ok.is_none() {
        let _ = std::fs::remove_file(&tmp);
        return Err(std::io::Error::other("ffmpeg could not remux the capture"));
    }
    std::fs::rename(&tmp, dest)?;
    Ok(std::fs::metadata(dest)?.len())
}

/// Turns a recording's working file into the finished MP4 and removes the working file.
pub fn finalize_recording(ffmpeg: &Path, raw: &Path, dest: &Path) -> std::io::Result<u64> {
    if std::fs::metadata(raw)?.len() == 0 {
        let _ = std::fs::remove_file(raw);
        let _ = std::fs::remove_file(crate::events::events_path(raw));
        return Err(std::io::Error::other("nothing was recorded"));
    }
    let size = remux(ffmpeg, raw, dest)?;
    let _ = std::fs::remove_file(raw);
    Ok(size)
}

/// Working-file name for a recording in progress. Not `.mp4`, so the library ignores it.
pub fn recording_work_path(dest: &Path) -> PathBuf {
    dest.with_extension("recording")
}

/// Working files left behind by a crash or shutdown during a recording.
pub fn find_unfinished_recordings(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "recording") {
                found.push(path);
            }
        }
    }
    found
}

/// A replay that was written to a file.
pub struct SavedReplay {
    pub size_bytes: u64,
    /// The marks, with how long before the end of the clip each was made.
    pub marks: Vec<(Duration, SessionEvent)>,
    pub frames: FrameCounts,
}

/// Access to a session's replay buffer that doesn't borrow the session, so saving can happen
/// without holding up the rest of the daemon.
#[derive(Clone)]
pub struct ReplayHandle {
    ring: Arc<Mutex<FragmentRingBuffer>>,
    ended: Arc<AtomicBool>,
    ffmpeg_path: PathBuf,
}

impl ReplayHandle {
    /// Saves the buffer up to the moment of this call.
    pub fn flush_clip(&self, dest: &Path) -> Result<SavedReplay, RingError> {
        let requested = Instant::now();
        while requested.elapsed() < FRAGMENT_WAIT && !self.ended.load(Ordering::Relaxed) {
            let newest = self.ring.lock().unwrap().last_arrival();
            if newest.is_some_and(|at| at >= requested + FRAGMENT_LATENCY) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        let raw = dest.with_extension("fmp4.tmp");
        // From a clone: a long replay takes seconds to write, and new video has to get in meanwhile.
        let ring = self.ring.lock().unwrap().clone();
        ring.flush_to_file(&raw)?;
        let (marks, frames) = (ring.marks(), ring.frame_counts());
        drop(ring);
        let size_bytes = match remux(&self.ffmpeg_path, &raw, dest) {
            Ok(size) => {
                let _ = std::fs::remove_file(&raw);
                size
            }
            Err(e) => {
                // Still playable, just without a seek index.
                tracing::warn!("{e}; keeping the fragmented clip");
                std::fs::rename(&raw, dest)?;
                std::fs::metadata(dest)?.len()
            }
        };
        Ok(SavedReplay { size_bytes, marks, frames })
    }
}

/// The newest frame, together with what the webcam covers in it.
type Latest = Arc<Mutex<Option<(Arc<Vec<u8>>, Option<Arc<Patch>>)>>>;

pub struct CaptureSession {
    stop: Arc<AtomicBool>,
    /// Set when the video source is gone (its window closed).
    ended: Arc<AtomicBool>,
    ring: Arc<Mutex<FragmentRingBuffer>>,
    ffmpeg_path: PathBuf,
    pipe_names: Vec<String>,
    last_log: Arc<Mutex<String>>,
    epoch: Arc<OnceLock<Instant>>,
    size: (u32, u32),
    latest: Latest,
    tally: Arc<Mutex<FrameTally>>,
    _job: JobObject,
    child: Mutex<Option<Child>>,
    handles: Vec<JoinHandle<()>>,
}

/// Frames that are used again once nobody needs them. A new one for each frame would ask Windows
/// for megabytes 60 times a second, and the recorder ends when that's refused once.
#[derive(Default)]
struct FramePool(Vec<Arc<Vec<u8>>>);

impl FramePool {
    /// An empty frame with room for `bytes`, or `None` if there's no memory for it now.
    fn take(&mut self, bytes: usize) -> Option<Vec<u8>> {
        let free = self.0.iter().position(|f| Arc::strong_count(f) == 1);
        let mut frame = free
            .and_then(|i| Arc::try_unwrap(self.0.swap_remove(i)).ok())
            .unwrap_or_default();
        frame.clear();
        frame.try_reserve_exact(bytes).ok()?;
        Some(frame)
    }

    fn keep(&mut self, frame: Vec<u8>) -> Arc<Vec<u8>> {
        // After a hiccup, more frames can be waiting than are normally needed.
        while self.0.len() > 2 {
            let Some(i) = self.0.iter().position(|f| Arc::strong_count(f) == 1) else {
                break;
            };
            self.0.swap_remove(i);
        }
        let frame = Arc::new(frame);
        self.0.push(Arc::clone(&frame));
        frame
    }
}

impl CaptureSession {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        paths: &FfmpegPaths,
        mut video: Box<dyn CaptureBackend>,
        audio: Vec<(TrackKind, Box<dyn AudioBackend>)>,
        encoder: EncoderKind,
        resolution: ResolutionPreset,
        video_bitrate_kbps: u32,
        buffer_seconds: u32,
        output_mode: CaptureOutputMode,
    ) -> Result<Self, RecorderError> {
        let uid = uuid::Uuid::new_v4().simple();
        let v_pipe_name = format!(r"\\.\pipe\metal-tv-v-{uid}");
        let audio_names: Vec<String> = (0..audio.len())
            .map(|i| format!(r"\\.\pipe\metal-tv-a{i}-{uid}"))
            .collect();

        // 1 MiB video pipe buffer, 64 KiB audio pipe buffers
        let v_pipe = OutboundNamedPipe::create(&v_pipe_name, 1024 * 1024)?;
        let audio_pipes = audio_names
            .iter()
            .map(|name| OutboundNamedPipe::create(name, 64 * 1024))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pipe_names = audio_names.clone();
        pipe_names.push(v_pipe_name.clone());

        let is_ring = matches!(output_mode, CaptureOutputMode::FragmentedStdout);
        let pipe_cfg = CapturePipelineConfig {
            width: video.width(),
            height: video.height(),
            fps: video.fps(),
            video_bitrate_kbps,
            resolution,
            encoder,
            video_pipe: v_pipe_name,
            sample_rate: audio.first().map_or(48_000, |(_, a)| a.sample_rate()),
            audio: audio.iter().map(|(k, _)| *k).zip(audio_names).collect(),
            output_mode,
        };
        let args = build_capture_args(&pipe_cfg);

        let job = JobObject::new()?;
        let mut cmd = Command::new(&paths.ffmpeg);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(if is_ring {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::piped());

        let mut child = job.spawn_hidden(&mut cmd)?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let stop = Arc::new(AtomicBool::new(false));
        let ring = Arc::new(Mutex::new(FragmentRingBuffer::new(buffer_seconds)));
        let ended = Arc::new(AtomicBool::new(false));
        let last_log = Arc::new(Mutex::new(String::new()));
        // Time zero for every track: the moment FFmpeg starts reading video.
        let epoch: Arc<OnceLock<Instant>> = Arc::new(OnceLock::new());
        let size = (pipe_cfg.width, pipe_cfg.height);
        let latest = Latest::default();
        let tally = Arc::new(Mutex::new(FrameTally::new(is_ring)));
        let mut handles = Vec::new();

        let log = Arc::clone(&last_log);
        if let Some(stderr) = stderr {
            handles.push(std::thread::spawn(move || {
                use std::io::{BufRead, BufReader};
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        tracing::warn!(target: "metal_ffmpeg", "{line}");
                        *log.lock().unwrap() = line;
                    }
                }
            }));
        }

        // Video capture -> drop-oldest queue (cap 4) -> video pipe thread
        // Frames are numbered, so that thread can tell which were dropped or repeated.
        let v_queue: Arc<DropOldestQueue<(u64, Arc<Vec<u8>>)>> = DropOldestQueue::new(4);
        let stop_vcap = Arc::clone(&stop);
        let ended_vcap = Arc::clone(&ended);
        let epoch_vcap = Arc::clone(&epoch);
        let vq_prod = Arc::clone(&v_queue);
        let latest_vcap = Arc::clone(&latest);
        handles.push(std::thread::spawn(move || {
            while epoch_vcap.get().is_none() && !stop_vcap.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(2));
            }
            // FFmpeg times video by counting frames, so a dropped frame must be made up for
            // with a repeat or the picture runs ahead of the sound.
            let mut owed = 0u32;
            let mut number = 0u64;
            let bytes = video.width() as usize * video.height() as usize * 4;
            let mut pool = FramePool::default();
            while !stop_vcap.load(Ordering::Relaxed) {
                // Windows can be out of memory for a moment. The next frames make up for the wait.
                let Some(mut frame) = pool.take(bytes) else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                if !video.next_bgra_frame(&mut frame) {
                    ended_vcap.store(true, Ordering::SeqCst);
                    break;
                }
                let frame = pool.keep(frame);
                let covered = video.take_covered().map(Arc::new);
                *latest_vcap.lock().unwrap() = Some((Arc::clone(&frame), covered));
                if vq_prod.push((number, Arc::clone(&frame))) {
                    owed += 1;
                } else if owed > 0 && vq_prod.try_push((number, frame)) {
                    owed -= 1;
                }
                number += 1;
            }
            vq_prod.close();
        }));

        let stop_vpipe = Arc::clone(&stop);
        let epoch_vpipe = Arc::clone(&epoch);
        let tally_vpipe = Arc::clone(&tally);
        let mut timing = CaptureTiming::if_enabled(size.0, size.1, pipe_cfg.fps);
        handles.push(std::thread::spawn(move || {
            if v_pipe.wait_for_client().is_ok() {
                let _ = epoch_vpipe.set(Instant::now());
                while !stop_vpipe.load(Ordering::Relaxed) {
                    let Some((number, frame)) = v_queue.pop() else {
                        break;
                    };
                    tally_vpipe.lock().unwrap().write(number);
                    // Includes waiting for FFmpeg to read: the pipe holds less than a frame.
                    let written = timed(&mut timing, "pipe to FFmpeg", frame.len(), || {
                        v_pipe.write_all(&frame)
                    });
                    if written.is_err() {
                        break;
                    }
                }
                drop(timing);
                if let Some((number, _)) = v_queue.try_pop() {
                    tally_vpipe.lock().unwrap().end_before(number);
                }
                v_pipe.finish();
            }
        }));

        for ((_, source), pipe) in audio.into_iter().zip(audio_pipes) {
            handles.push(spawn_audio_feeder(pipe, source, &stop, &ended, &epoch));
        }

        // fMP4 stdout reader -> FragmentRingBuffer
        if let Some(mut stdout) = stdout {
            let ring_ref = Arc::clone(&ring);
            let stop_r = Arc::clone(&stop);
            let tally_r = Arc::clone(&tally);
            handles.push(std::thread::spawn(move || {
                let mut parser = Fmp4Parser::new();
                let mut buf = [0u8; 32 * 1024];
                while !stop_r.load(Ordering::Relaxed) {
                    match stdout.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            for ev in parser.push(&buf[..n]) {
                                match ev {
                                    Fmp4Event::InitSegment(b) => {
                                        ring_ref.lock().unwrap().set_init_segment(b);
                                    }
                                    Fmp4Event::Fragment(b) => {
                                        let frames = video_frame_count(&b);
                                        let counts = tally_r.lock().unwrap().next_fragment(frames);
                                        ring_ref.lock().unwrap().push_counted_fragment_at(
                                            Instant::now(),
                                            b,
                                            counts,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }));
        }

        Ok(Self {
            stop,
            ended,
            ring,
            ffmpeg_path: paths.ffmpeg.clone(),
            pipe_names,
            last_log,
            epoch,
            size,
            latest,
            tally,
            _job: job,
            child: Mutex::new(Some(child)),
            handles,
        })
    }

    pub fn fragment_count(&self) -> usize {
        self.ring.lock().unwrap().fragment_count()
    }

    /// Time since the first moment in the video.
    pub fn elapsed(&self) -> Duration {
        self.epoch.get().map_or(Duration::ZERO, Instant::elapsed)
    }

    /// The newest captured picture, as a screenshot shows it.
    pub fn latest_frame(&self) -> Option<Frame> {
        let (mut bgra, covered) = self.latest.lock().unwrap().clone()?;
        let (width, height) = self.size;
        if let Some(covered) = covered {
            let picture = Arc::make_mut(&mut bgra);
            covered.restore(picture, width);
        }
        Some(Frame { width, height, bgra })
    }

    pub fn replay_handle(&self) -> ReplayHandle {
        ReplayHandle {
            ring: Arc::clone(&self.ring),
            ended: Arc::clone(&self.ended),
            ffmpeg_path: self.ffmpeg_path.clone(),
        }
    }

    pub fn flush_clip(&self, dest: &Path) -> Result<u64, RingError> {
        self.replay_handle().flush_clip(dest).map(|saved| saved.size_bytes)
    }

    /// Marks this moment for the next clip.
    pub fn mark(&self, event: SessionEvent) {
        self.ring.lock().unwrap().add_mark(Instant::now(), event);
    }

    /// The captured window was closed.
    pub fn source_closed(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    /// FFmpeg exited by itself. Returns the last thing it logged.
    pub fn encoder_failure(&self) -> Option<String> {
        let mut guard = self.child.lock().unwrap();
        let exited = matches!(guard.as_mut()?.try_wait(), Ok(Some(_)));
        exited.then(|| self.last_log.lock().unwrap().clone())
    }

    /// Ends the capture and lets FFmpeg write out everything it was given. Returns what happened to
    /// the frames of the whole capture.
    pub fn finish(mut self) -> FrameCounts {
        self.stop.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + FINISH_TIMEOUT;
        while Instant::now() < deadline {
            let done = match self.child.lock().unwrap().as_mut() {
                Some(child) => !matches!(child.try_wait(), Ok(None)),
                None => true,
            };
            if done {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.shut_down();
        let total = self.tally.lock().unwrap().total();
        total
    }

    /// Ends the capture immediately, discarding whatever is still being encoded.
    pub fn stop(mut self) {
        self.shut_down();
    }

    fn shut_down(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        // A pipe FFmpeg never opened still has a thread waiting on it; connect to let it go.
        for name in &self.pipe_names {
            let _ = std::fs::File::open(name);
        }
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

fn spawn_audio_feeder(
    pipe: OutboundNamedPipe,
    mut source: Box<dyn AudioBackend>,
    stop: &Arc<AtomicBool>,
    ended: &Arc<AtomicBool>,
    epoch: &Arc<OnceLock<Instant>>,
) -> JoinHandle<()> {
    let (stop, ended, epoch) = (Arc::clone(stop), Arc::clone(ended), Arc::clone(epoch));
    let running = move || !stop.load(Ordering::Relaxed) && !ended.load(Ordering::Relaxed);
    std::thread::spawn(move || {
        if pipe.wait_for_client().is_err() {
            return;
        }
        let write = |samples: &[f32]| {
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    samples.as_ptr().cast::<u8>(),
                    std::mem::size_of_val(samples),
                )
            };
            pipe.write_all(bytes).is_ok()
        };
        while epoch.get().is_none() && running() {
            std::thread::sleep(Duration::from_millis(2));
        }
        // FFmpeg opens its inputs one after another. Fill the gap since video started, so the
        // tracks line up.
        let late = epoch.get().map_or(Duration::ZERO, Instant::elapsed);
        let frames = (late.as_secs_f64() * f64::from(source.sample_rate())) as usize;
        let mut ok = write(&vec![0.0; frames * source.channels() as usize]);

        let mut samples = Vec::new();
        while ok && running() {
            if source.read_samples_f32(&mut samples) == 0 {
                break;
            }
            ok = write(&samples);
        }
        pipe.finish();
    })
}

impl Drop for CaptureSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_used_again_and_missing_memory_is_no_crash() {
        let mut pool = FramePool::default();
        let first = pool.take(4000).unwrap();
        let place = first.as_ptr();
        let first = pool.keep(first);
        let second = pool.take(4000).unwrap();
        assert_ne!(second.as_ptr(), place, "still in use");
        drop(first);
        let third = pool.take(4000).unwrap();
        assert_eq!(third.as_ptr(), place);
        assert!(pool.take(isize::MAX as usize).is_none());
    }
}
