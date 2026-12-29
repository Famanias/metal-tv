use crate::capture_timing::{timed, CaptureTiming};
use crate::frame_counts::{FrameCounts, FrameTally};
use crate::pipe_feeder::{DropOldestQueue, OutboundNamedPipe};
use crate::ring_buffer::{FragmentRingBuffer, RingError};
use crate::screenshot::Frame;
use metal_core::models::{EncoderKind, ResolutionPreset, SessionEvent, TrackKind};
use metal_core::sight::{Glimpse, Sign};
use metal_core::traits::{AudioBackend, CaptureBackend, Patch};
use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::fmp4::{fragment_start, video_frame_count, Fmp4Event, Fmp4Parser};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::pipeline::{build_capture_args, CapturePipelineConfig};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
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
/// How far a recording's disk can fall behind, in fragments, before the recording is given up.
const FILE_QUEUE: usize = 30;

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
        self.flush_part(dest, None)
    }

    /// Saves what the buffer has between two moments, or all of it up to now.
    pub fn flush_part(
        &self,
        dest: &Path,
        part: Option<(Instant, Instant)>,
    ) -> Result<SavedReplay, RingError> {
        let now = Instant::now();
        let requested = part.map_or(now, |(_, to)| to.min(now));
        while now.elapsed() < FRAGMENT_WAIT && !self.ended.load(Ordering::Relaxed) {
            let newest = self.ring.lock().unwrap().last_arrival();
            if newest.is_some_and(|at| at >= requested + FRAGMENT_LATENCY) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        let raw = dest.with_extension("fmp4.tmp");
        // From a clone: a long replay takes seconds to write, and new video has to get in meanwhile.
        let mut ring = self.ring.lock().unwrap().clone();
        if let Some((from, to)) = part {
            // Video arrives a little after it was on screen.
            ring.cut(from + FRAGMENT_LATENCY, to + FRAGMENT_LATENCY);
        }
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

/// The session's side of a recording being written.
struct FileFeed {
    /// `None` once the file is closed, or can't keep up or be written.
    tx: Option<SyncSender<Arc<Vec<u8>>>>,
    /// The frames sent so far.
    frames: FrameCounts,
}

/// A recording being written from a session's fragments. It has its own thread, so a slow or full
/// disk doesn't hold up the replay that shares the session.
pub struct RecordingFile {
    feed: Arc<Mutex<FileFeed>>,
    writer: JoinHandle<std::io::Result<()>>,
    start: Duration,
}

impl RecordingFile {
    /// Where the file starts, counted from the start of its session.
    pub fn start(&self) -> Duration {
        self.start
    }

    /// Nothing more is being written, though the recording wasn't closed.
    pub fn failed(&self) -> bool {
        self.feed.lock().unwrap().tx.is_none()
    }

    /// Writes out what's waiting and closes the file. Returns what happened to its frames, and
    /// whether all of them were written.
    pub fn close(self) -> (FrameCounts, std::io::Result<()>) {
        let (tx, frames) = {
            let mut feed = self.feed.lock().unwrap();
            (feed.tx.take(), feed.frames)
        };
        let gave_up = tx.is_none();
        drop(tx);
        let written = self
            .writer
            .join()
            .unwrap_or_else(|_| Err(std::io::Error::other("the recording's writer crashed")));
        let slow = || Err(std::io::Error::other("the disk is too slow for the recording"));
        (frames, written.and_then(|()| if gave_up { slow() } else { Ok(()) }))
    }
}

/// Where a session's fragments go.
#[derive(Default)]
struct Outputs {
    init: Option<Arc<Vec<u8>>>,
    ring: Option<Arc<Mutex<FragmentRingBuffer>>>,
    files: Vec<Weak<Mutex<FileFeed>>>,
    last_arrival: Option<Instant>,
    /// When the fragment after the newest one starts. Each lasts a second.
    next_start: Duration,
}

impl Outputs {
    fn accept(&mut self, event: Fmp4Event, tally: &Mutex<FrameTally>) {
        let (bytes, frames) = match event {
            Fmp4Event::InitSegment(bytes) => {
                if let Some(ring) = &self.ring {
                    ring.lock().unwrap().set_init_segment(bytes.clone());
                }
                (Arc::clone(self.init.insert(Arc::new(bytes))), FrameCounts::default())
            }
            Fmp4Event::Fragment(bytes) => {
                let now = Instant::now();
                self.last_arrival = Some(now);
                let frames = tally.lock().unwrap().next_fragment(video_frame_count(&bytes));
                if let Some(at) = self.init.as_ref().and_then(|init| fragment_start(init, &bytes)) {
                    self.next_start = at + Duration::from_secs(1);
                }
                let bytes = Arc::new(bytes);
                if let Some(ring) = &self.ring {
                    let bytes = Arc::clone(&bytes);
                    ring.lock().unwrap().push_counted_fragment_at(now, bytes, frames);
                }
                (bytes, frames)
            }
        };
        self.files.retain(|file| {
            let Some(file) = file.upgrade() else {
                return false;
            };
            let mut feed = file.lock().unwrap();
            let sent = feed.tx.as_ref().is_some_and(|tx| tx.try_send(Arc::clone(&bytes)).is_ok());
            if sent {
                feed.frames += frames;
            } else {
                feed.tx = None;
            }
            sent
        });
    }
}

/// The newest frame, together with what the webcam covers in it.
type Latest = Arc<Mutex<Option<(Arc<Vec<u8>>, Option<Arc<Patch>>)>>>;
type VideoQueue = Arc<DropOldestQueue<(u64, Arc<Vec<u8>>)>>;

/// How far FFmpeg can fall behind with packing finished video before it's given up. It can't be
/// thinned out like pictures: each frame needs the ones before it.
const ENCODED_QUEUE_SECS: usize = 10;
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(1);

/// A video source that hands out finished H.264, whose frames stay where they are.
pub trait EncodedVideo: Send {
    /// Size of the source, and of a screenshot.
    fn size(&self) -> (u32, u32);
    fn fps(&self) -> u32;
    /// Waits for the next frame's moment and encodes it. Returns whether that moment was missed, or
    /// `None` once the source is gone.
    fn next_frame(&mut self) -> Result<Option<bool>, String>;
    /// The next finished frame, in the order they were encoded.
    fn take_encoded(&mut self) -> Option<Vec<u8>>;
    /// Finishes the frames that are still being encoded.
    fn finish(&mut self);
    /// The newest picture as BGRA, as a screenshot shows it.
    fn screenshot(&mut self) -> Option<Vec<u8>>;
    /// The part of the picture that shows kills. It may be from the call before this one, so that
    /// the video never waits for it.
    fn glimpse(&mut self, _sign: Sign) -> Option<Glimpse> {
        None
    }
}

/// What the thread of an `EncodedVideo` is asked for.
enum Ask {
    Screenshot(SyncSender<Option<Vec<u8>>>),
    Glimpse(Sign, SyncSender<Option<Glimpse>>),
}

enum Video {
    Pictures(Box<dyn CaptureBackend>),
    Encoded(Box<dyn EncodedVideo>),
}

/// Where screenshots come from.
#[derive(Clone)]
enum Pictures {
    Latest(Latest),
    /// Asks the capture's thread for one.
    OnRequest(Sender<Ask>),
}

/// Looks at what a session captures, without keeping the session going.
#[derive(Clone)]
pub struct Eyes {
    pictures: Pictures,
    size: (u32, u32),
}

impl Eyes {
    /// `None` if there's no picture now, or the session ended.
    pub fn look(&self, sign: Sign) -> Option<Glimpse> {
        match &self.pictures {
            Pictures::Latest(latest) => {
                let (mut bgra, covered) = latest.lock().unwrap().clone()?;
                if let Some(covered) = covered {
                    let picture = Arc::make_mut(&mut bgra);
                    covered.restore(picture, self.size.0);
                }
                Some(Glimpse::cut(&bgra, (self.size.0 as usize, self.size.1 as usize), sign))
            }
            Pictures::OnRequest(ask) => {
                let (tx, rx) = sync_channel(1);
                ask.send(Ask::Glimpse(sign, tx)).ok()?;
                rx.recv_timeout(SCREENSHOT_TIMEOUT).ok()?
            }
        }
    }
}

pub struct CaptureSession {
    stop: Arc<AtomicBool>,
    /// Set when the video source is gone (its window closed).
    ended: Arc<AtomicBool>,
    outputs: Arc<Mutex<Outputs>>,
    ffmpeg_path: PathBuf,
    pipe_names: Vec<String>,
    last_log: Arc<Mutex<String>>,
    epoch: Arc<OnceLock<Instant>>,
    size: (u32, u32),
    pictures: Pictures,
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

/// What the thread that captures video shares with the rest of its session.
struct Running {
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    epoch: Arc<OnceLock<Instant>>,
    queue: VideoQueue,
}

impl Running {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Waits until FFmpeg reads video.
    fn wait_for_start(&self) {
        while self.epoch.get().is_none() && !self.stopped() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn capture(self, mut video: Box<dyn CaptureBackend>, latest: &Latest) {
        self.wait_for_start();
        // FFmpeg times video by counting frames, so a dropped frame must be made up for
        // with a repeat or the picture runs ahead of the sound.
        let mut owed = 0u32;
        let mut number = 0u64;
        let bytes = video.width() as usize * video.height() as usize * 4;
        let mut pool = FramePool::default();
        while !self.stopped() {
            // Windows can be out of memory for a moment. The next frames make up for the wait.
            let Some(mut frame) = pool.take(bytes) else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            if !video.next_bgra_frame(&mut frame) {
                self.ended.store(true, Ordering::SeqCst);
                break;
            }
            let frame = pool.keep(frame);
            let covered = video.take_covered().map(Arc::new);
            *latest.lock().unwrap() = Some((Arc::clone(&frame), covered));
            if self.queue.push((number, Arc::clone(&frame))) {
                owed += 1;
            } else if owed > 0 && self.queue.try_push((number, frame)) {
                owed -= 1;
            }
            number += 1;
        }
        self.queue.close();
    }

    fn capture_encoded(
        self,
        mut video: Box<dyn EncodedVideo>,
        asked: &Receiver<Ask>,
        log: &Mutex<String>,
    ) {
        self.wait_for_start();
        // A late frame shows the picture of its own time instead of the one it stands for, so it
        // counts as a repeat, and the one it stands for as dropped.
        let (mut moment, mut on_time) = (0u64, 0u64);
        // Numbers of the frames in the encoder.
        let mut numbers = VecDeque::new();
        let send = |video: &mut dyn EncodedVideo, numbers: &mut VecDeque<u64>| {
            while let Some(frame) = video.take_encoded() {
                let number = numbers.pop_front().unwrap_or(0);
                if self.queue.push((number, Arc::new(frame))) {
                    return Err("FFmpeg is too slow to pack the video".to_string());
                }
            }
            Ok(())
        };
        while !self.stopped() {
            for ask in asked.try_iter() {
                match ask {
                    Ask::Screenshot(reply) => drop(reply.try_send(video.screenshot())),
                    Ask::Glimpse(sign, reply) => drop(reply.try_send(video.glimpse(sign))),
                }
            }
            let done = match video.next_frame() {
                Ok(Some(late)) => {
                    if !late {
                        on_time = moment;
                    }
                    moment += 1;
                    numbers.push_back(on_time);
                    send(&mut *video, &mut numbers).map(|()| false)
                }
                Ok(None) => Ok(true),
                Err(e) => Err(e),
            };
            match done {
                Ok(false) => continue,
                Ok(true) => {}
                Err(e) => {
                    tracing::error!("{e}");
                    *log.lock().unwrap() = e;
                }
            }
            self.ended.store(true, Ordering::SeqCst);
            break;
        }
        video.finish();
        let _ = send(&mut *video, &mut numbers);
        self.queue.close();
    }
}

impl CaptureSession {
    /// Starts capturing. What's captured goes nowhere until `start_replay` or `record_to`.
    pub fn start(
        paths: &FfmpegPaths,
        video: Box<dyn CaptureBackend>,
        audio: Vec<(TrackKind, Box<dyn AudioBackend>)>,
        encoder: EncoderKind,
        resolution: ResolutionPreset,
        video_bitrate_kbps: u32,
    ) -> Result<Self, RecorderError> {
        Self::launch(paths, Video::Pictures(video), audio, encoder, resolution, video_bitrate_kbps)
    }

    /// Like `start`, for video that's encoded already.
    pub fn start_encoded(
        paths: &FfmpegPaths,
        video: Box<dyn EncodedVideo>,
        audio: Vec<(TrackKind, Box<dyn AudioBackend>)>,
    ) -> Result<Self, RecorderError> {
        // FFmpeg isn't told the last three.
        let (encoder, resolution) = (EncoderKind::Nvenc, ResolutionPreset::Native);
        Self::launch(paths, Video::Encoded(video), audio, encoder, resolution, 0)
    }

    fn launch(
        paths: &FfmpegPaths,
        video: Video,
        audio: Vec<(TrackKind, Box<dyn AudioBackend>)>,
        encoder: EncoderKind,
        resolution: ResolutionPreset,
        video_bitrate_kbps: u32,
    ) -> Result<Self, RecorderError> {
        let (size, fps) = match &video {
            Video::Pictures(v) => ((v.width(), v.height()), v.fps()),
            Video::Encoded(v) => (v.size(), v.fps()),
        };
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

        let pipe_cfg = CapturePipelineConfig {
            width: size.0,
            height: size.1,
            fps,
            video_bitrate_kbps,
            resolution,
            encoder,
            encoded: matches!(video, Video::Encoded(_)),
            video_pipe: v_pipe_name,
            sample_rate: audio.first().map_or(48_000, |(_, a)| a.sample_rate()),
            audio: audio.iter().map(|(k, _)| *k).zip(audio_names).collect(),
        };
        let args = build_capture_args(&pipe_cfg);

        let job = JobObject::new()?;
        let mut cmd = Command::new(&paths.ffmpeg);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = job.spawn_hidden(&mut cmd)?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let stop = Arc::new(AtomicBool::new(false));
        let outputs = Arc::<Mutex<Outputs>>::default();
        let ended = Arc::new(AtomicBool::new(false));
        let last_log = Arc::new(Mutex::new(String::new()));
        // Time zero for every track: the moment FFmpeg starts reading video.
        let epoch: Arc<OnceLock<Instant>> = Arc::new(OnceLock::new());
        let tally = Arc::<Mutex<FrameTally>>::default();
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

        // Video capture -> queue -> video pipe thread
        // Frames are numbered, so that thread can tell which were dropped or repeated.
        let v_queue: VideoQueue = DropOldestQueue::new(match video {
            Video::Pictures(_) => 4,
            Video::Encoded(_) => ENCODED_QUEUE_SECS * fps as usize,
        });
        let running = Running {
            stop: Arc::clone(&stop),
            ended: Arc::clone(&ended),
            epoch: Arc::clone(&epoch),
            queue: Arc::clone(&v_queue),
        };
        let pictures = match video {
            Video::Pictures(video) => {
                let latest = Latest::default();
                let newest = Arc::clone(&latest);
                handles.push(std::thread::spawn(move || running.capture(video, &newest)));
                Pictures::Latest(latest)
            }
            Video::Encoded(video) => {
                let (ask, asked) = channel();
                let log = Arc::clone(&last_log);
                handles.push(std::thread::spawn(move || running.capture_encoded(video, &asked, &log)));
                Pictures::OnRequest(ask)
            }
        };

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

        // fMP4 stdout reader -> replay and recordings. Reads to the end, which holds the last
        // moments of a recording.
        if let Some(mut stdout) = stdout {
            let outputs = Arc::clone(&outputs);
            let tally = Arc::clone(&tally);
            handles.push(std::thread::spawn(move || {
                let mut parser = Fmp4Parser::new();
                let mut buf = [0u8; 32 * 1024];
                loop {
                    match stdout.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            for ev in parser.push(&buf[..n]) {
                                outputs.lock().unwrap().accept(ev, &tally);
                            }
                        }
                    }
                }
            }));
        }

        Ok(Self {
            stop,
            ended,
            outputs,
            ffmpeg_path: paths.ffmpeg.clone(),
            pipe_names,
            last_log,
            epoch,
            size,
            pictures,
            _job: job,
            child: Mutex::new(Some(child)),
            handles,
        })
    }

    /// Starts an empty replay buffer of `buffer_seconds`, in place of any there was.
    pub fn start_replay(&self, buffer_seconds: u32) {
        let mut outputs = self.outputs.lock().unwrap();
        let mut ring = FragmentRingBuffer::new(buffer_seconds);
        if let Some(init) = &outputs.init {
            ring.set_init_segment(init.to_vec());
        }
        outputs.ring = Some(Arc::new(Mutex::new(ring)));
    }

    /// Lets go of the replay buffer. A save in progress keeps what it needs.
    pub fn stop_replay(&self) {
        self.outputs.lock().unwrap().ring = None;
    }

    /// Records to `path` as well, beginning with the fragment that's being encoded now.
    pub fn record_to(&self, path: &Path) -> std::io::Result<RecordingFile> {
        let mut file = std::fs::File::create(path)?;
        let (tx, rx) = sync_channel::<Arc<Vec<u8>>>(FILE_QUEUE);
        let writer = std::thread::spawn(move || {
            rx.into_iter().try_for_each(|bytes| file.write_all(&bytes))
        });
        let mut outputs = self.outputs.lock().unwrap();
        if let Some(init) = &outputs.init {
            let _ = tx.try_send(Arc::clone(init));
        }
        let feed = Arc::new(Mutex::new(FileFeed { tx: Some(tx), frames: FrameCounts::default() }));
        outputs.files.push(Arc::downgrade(&feed));
        Ok(RecordingFile { feed, writer, start: outputs.next_start })
    }

    /// Waits until everything up to `moment` has been handed out, while the capture goes on.
    /// Stops waiting early once `enough` says so.
    pub fn wait_for(&self, moment: Instant, enough: impl Fn() -> bool) {
        while moment.elapsed() < FRAGMENT_WAIT && !enough() {
            let newest = self.outputs.lock().unwrap().last_arrival;
            if newest.is_some_and(|at| at >= moment + FRAGMENT_LATENCY) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn ring(&self) -> Option<Arc<Mutex<FragmentRingBuffer>>> {
        self.outputs.lock().unwrap().ring.clone()
    }

    pub fn fragment_count(&self) -> usize {
        self.ring().map_or(0, |ring| ring.lock().unwrap().fragment_count())
    }

    /// Time since the first moment in the video.
    pub fn elapsed(&self) -> Duration {
        self.epoch.get().map_or(Duration::ZERO, Instant::elapsed)
    }

    pub fn eyes(&self) -> Eyes {
        Eyes { pictures: self.pictures.clone(), size: self.size }
    }

    /// The newest captured picture, as a screenshot shows it.
    pub fn latest_frame(&self) -> Option<Frame> {
        let (width, height) = self.size;
        let latest = match &self.pictures {
            Pictures::Latest(latest) => latest,
            Pictures::OnRequest(ask) => {
                let (tx, rx) = sync_channel(1);
                ask.send(Ask::Screenshot(tx)).ok()?;
                let bgra = Arc::new(rx.recv_timeout(SCREENSHOT_TIMEOUT).ok()??);
                return Some(Frame { width, height, bgra });
            }
        };
        let (mut bgra, covered) = latest.lock().unwrap().clone()?;
        if let Some(covered) = covered {
            let picture = Arc::make_mut(&mut bgra);
            covered.restore(picture, width);
        }
        Some(Frame { width, height, bgra })
    }

    /// `None` while there's no replay buffer.
    pub fn replay_handle(&self) -> Option<ReplayHandle> {
        Some(ReplayHandle {
            ring: self.ring()?,
            ended: Arc::clone(&self.ended),
            ffmpeg_path: self.ffmpeg_path.clone(),
        })
    }

    pub fn flush_clip(&self, dest: &Path) -> Result<u64, RingError> {
        let replay = self.replay_handle().ok_or(RingError::EmptyBuffer)?;
        replay.flush_clip(dest).map(|saved| saved.size_bytes)
    }

    /// Marks this moment for the next clip.
    pub fn mark(&self, event: SessionEvent) {
        if let Some(ring) = self.ring() {
            ring.lock().unwrap().add_mark(Instant::now(), event);
        }
    }

    /// The captured window was closed.
    pub fn source_closed(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    /// Process ID of FFmpeg.
    pub fn encoder_pid(&self) -> Option<u32> {
        self.child.lock().unwrap().as_ref().map(Child::id)
    }

    /// FFmpeg exited by itself. Returns the last thing it logged.
    pub fn encoder_failure(&self) -> Option<String> {
        let mut guard = self.child.lock().unwrap();
        let exited = matches!(guard.as_mut()?.try_wait(), Ok(Some(_)));
        exited.then(|| self.last_log.lock().unwrap().clone())
    }

    /// Ends the capture and lets FFmpeg write out everything it was given.
    pub fn finish(mut self) {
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
