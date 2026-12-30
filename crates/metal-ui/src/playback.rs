//! Plays a list of clip parts as one video. The sound is the clock: the picture shown is always
//! the one that belongs to the sound being heard. FFmpeg for the next part is started ahead of
//! time and waits with its first frame ready, so a cut doesn't have to wait for it.

use crate::audio_player::{Frame, TrackMixer, SAMPLE_RATE};
use egui::ColorImage;
use metal_core::edit::{locate, total_duration, BlurBox, FrameShape, Segment};
use metal_core::models::AudioTrack;
use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::preview::{
    decode_single_frame_rgba, spawn_audio_preview, spawn_small_preview, spawn_video_preview,
};
use metal_ffmpeg::render::{cropped_size, fit, Picture, Size};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Sizes to decode for. In steps, so that resizing the window doesn't start over all the time.
const ROOMS: [Size; 4] = [(854, 480), (1280, 720), (1920, 1080), (2560, 1440)];
/// How far ahead of a cut the next part is opened.
const OPEN_AHEAD_SECS: f64 = 3.0;
/// Each open part holds a decoder, so very short parts don't all open at once.
const MAX_AHEAD: usize = 4;
/// Sound kept ready, about a third of a second.
const SOUND_AHEAD: usize = 16_000;
/// Pictures kept ready, at least an eighth of a second. A full HD one takes 8 MB.
const PICTURES_AHEAD: usize = 8;

/// What the player needs to know about one video.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Source {
    pub title: String,
    pub size: Size,
    pub fps: u32,
    /// Its tracks, each with its position in the mixer.
    pub tracks: Vec<(usize, AudioTrack)>,
    /// Everything to hide in it.
    pub boxes: Vec<BlurBox>,
}

/// Parts to play one after another, and how they look.
#[derive(Debug, Clone, Default)]
pub struct Timeline {
    pub segments: Vec<Segment>,
    pub frame: FrameShape,
    /// Boxes drawn for this edit. Each source lists the ones that apply to it.
    pub blur: Vec<BlurBox>,
    pub sources: HashMap<PathBuf, Source>,
    /// Pictures are made to fit in here, see [`room_for`].
    pub room: Size,
}

/// The room to decode for, so that a picture isn't enlarged in an area of this many pixels.
pub fn room_for(width: f32, height: f32) -> Size {
    let enough = |room: &Size| room.0 as f32 >= width && room.1 as f32 >= height;
    ROOMS.into_iter().find(enough).unwrap_or(ROOMS[ROOMS.len() - 1])
}

impl Timeline {
    pub fn total(&self) -> f64 {
        total_duration(&self.segments)
    }

    /// Preview size, shaped like the export: the first part decides.
    pub fn canvas(&self) -> Size {
        let room = if self.room == (0, 0) { ROOMS[0] } else { self.room };
        let first = self.segments.first().and_then(|s| self.sources.get(&s.source));
        match (self.frame, first) {
            // Never larger than the video itself: that costs more and shows nothing more.
            (FrameShape::Original, Some(source)) => {
                let (w, h) = source.size;
                fit(source.size, (room.0.min(w), room.1.min(h)))
            }
            (FrameShape::Cropped(crop), Some(source)) => {
                let (w, h) = cropped_size(crop, source.size);
                fit((w, h), (room.0.min(w), room.1.min(h)))
            }
            (FrameShape::Original | FrameShape::Cropped(_), None) => room,
            (FrameShape::Vertical, _) => fit((1080, 1920), room),
        }
    }

    /// Pictures per second: as many as the smoothest video has, within reason.
    pub fn fps(&self) -> u32 {
        self.sources.values().map(|s| s.fps).max().unwrap_or(0).clamp(30, 60)
    }

    fn picture(&self, source: &PathBuf) -> Option<Picture<'_>> {
        let source = self.sources.get(source)?;
        Some(Picture {
            src: source.size,
            boxes: &source.boxes,
            frame: self.frame,
            out: self.canvas(),
            fps: self.fps(),
        })
    }

    /// Decodes the picture at `at` seconds.
    pub fn still(&self, paths: &FfmpegPaths, job: &JobObject, at: f64) -> Option<Picked> {
        let at = at.clamp(0.0, (self.total() - 1.0 / 30.0).max(0.0));
        let (i, from) = locate(&self.segments, at)?;
        let segment = &self.segments[i];
        let picture = self.picture(&segment.source)?;
        let secs = segment.start + at - from;
        let rgba = decode_single_frame_rgba(paths, job, &segment.source, secs, &picture)?;
        Some(Picked {
            image: opaque(picture.out, &rgba),
            at,
            due: 0.0,
        })
    }
}

/// A decoded picture.
pub struct Picked {
    pub image: ColorImage,
    /// Its moment on the timeline.
    pub at: f64,
    /// When to show it, in seconds since playback started.
    pub due: f64,
}

/// Video has no transparency, so nothing needs to be multiplied.
fn opaque(size: Size, rgba: &[u8]) -> ColorImage {
    ColorImage::from_rgba_premultiplied([size.0 as usize, size.1 as usize], rgba)
}

/// An uninterrupted stretch of one source.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    source: PathBuf,
    start: f64,
    secs: f64,
    /// Where it sits on the timeline.
    at: f64,
}

/// The pieces between a moment and the end of the range, then the range again if it loops.
struct Pieces {
    timeline: Arc<Timeline>,
    at: f64,
    range: (f64, f64),
    looping: bool,
}

impl Iterator for Pieces {
    type Item = Piece;

    fn next(&mut self) -> Option<Piece> {
        const SLIVER: f64 = 0.001;
        if self.range.1 - self.at < SLIVER {
            if !self.looping || self.range.1 - self.range.0 < SLIVER {
                return None;
            }
            self.at = self.range.0;
        }
        // A hair past a cut belongs to the part after it.
        let (i, from) = locate(&self.timeline.segments, self.at + SLIVER)?;
        let segment = &self.timeline.segments[i];
        let into = (self.at - from).max(0.0);
        let secs = (segment.duration() - into).min(self.range.1 - self.at);
        let at = self.at;
        self.at += secs.max(SLIVER);
        Some(Piece {
            source: segment.source.clone(),
            start: segment.start + into,
            secs,
            at,
        })
    }
}

/// A piece whose FFmpeg is running. Dropping it ends the process.
struct Open {
    piece: Piece,
    /// When it starts, in seconds since playback started.
    due: f64,
    /// How long it plays. Not the same as the length of the piece at another speed.
    plays: f64,
    opening: JoinHandle<Running>,
}

/// FFmpeg's output, and the job that ends it when dropped.
type Running = (Option<Output>, Option<JobObject>);
type Output = Box<dyn Read + Send>;

type Spawn = Arc<dyn Fn(&JobObject, &Piece) -> Option<Output> + Send + Sync>;

/// Hands out pieces in order, each opened ahead of when it's needed.
struct Feed {
    pieces: Pieces,
    speed: f64,
    spawn: Spawn,
    ahead: VecDeque<Open>,
    planned: f64,
}

impl Feed {
    fn new(pieces: Pieces, speed: f64, spawn: Spawn) -> Self {
        Self {
            pieces,
            speed,
            spawn,
            ahead: VecDeque::new(),
            planned: 0.0,
        }
    }

    /// Opens whatever starts soon after `now`.
    fn look_ahead(&mut self, now: f64) {
        while self.ahead.len() < MAX_AHEAD && self.planned - now < OPEN_AHEAD_SECS {
            let Some(piece) = self.pieces.next() else {
                return;
            };
            // Windows can take half a second to start a program just after another one ended,
            // which is more than what's kept ready. So it isn't waited for here.
            let (spawn, part) = (Arc::clone(&self.spawn), piece.clone());
            let opening = std::thread::spawn(move || {
                let job = JobObject::new().ok();
                (job.as_ref().and_then(|j| spawn(j, &part)), job)
            });
            let due = self.planned;
            let plays = piece.secs / self.speed;
            self.planned += plays;
            self.ahead.push_back(Open {
                piece,
                due,
                plays,
                opening,
            });
        }
    }

    fn next(&mut self) -> Option<Open> {
        self.look_ahead(self.ahead.front().map_or(self.planned, |o| o.due));
        self.ahead.pop_front()
    }
}

/// Starts the clock once both the sound and the picture have something ready.
struct Gate {
    mixer: Arc<TrackMixer>,
    run: u64,
    ready: AtomicU8,
}

impl Gate {
    fn ready(&self) {
        if self.ready.fetch_add(1, Ordering::AcqRel) == 1 {
            self.mixer.release(self.run);
        }
    }
}

/// One run of playback. Dropping it stops everything it started.
pub struct Playback {
    pub range: (f64, f64),
    pub looping: bool,
    pub speed: f64,
    mixer: Arc<TrackMixer>,
    pictures: Receiver<Picked>,
    next: Option<Picked>,
    /// Length of the whole run, when it doesn't loop.
    ends_after: Option<f64>,
}

impl Playback {
    pub fn start(
        paths: &FfmpegPaths,
        timeline: &Arc<Timeline>,
        mixer: &Arc<TrackMixer>,
        at: f64,
        range: (f64, f64),
        looping: bool,
        speed: f64,
    ) -> Self {
        let at = if at < range.0 || at > range.1 - 0.05 { range.0 } else { at };
        let pieces = || Pieces {
            timeline: Arc::clone(timeline),
            at,
            range,
            looping,
        };
        let run = mixer.restart();
        let gate = Arc::new(Gate {
            mixer: Arc::clone(mixer),
            run,
            ready: AtomicU8::new(0),
        });

        let (tx, pictures) = sync_channel(PICTURES_AHEAD);
        let (shown, ffmpeg) = (Arc::clone(timeline), paths.clone());
        let spawn: Spawn = Arc::new(move |job, piece| {
            let picture = shown.picture(&piece.source)?;
            let (_, frames) =
                spawn_video_preview(&ffmpeg, job, &piece.source, piece.start, speed, &picture).ok()?;
            Some(Box::new(frames))
        });
        let feed = Feed::new(pieces(), speed, spawn);
        let (size, fps, opened) = (timeline.canvas(), timeline.fps(), Arc::clone(&gate));
        std::thread::spawn(move || feed_pictures(feed, size, fps, &tx, &opened));

        let (heard, ffmpeg) = (Arc::clone(timeline), paths.clone());
        let spawn: Spawn = Arc::new(move |job, piece| {
            let source = heard.sources.get(&piece.source).filter(|s| !s.tracks.is_empty())?;
            let streams: Vec<u32> = source.tracks.iter().map(|(_, t)| t.stream).collect();
            let child =
                spawn_audio_preview(&ffmpeg, job, &piece.source, piece.start, speed, &streams);
            Some(Box::new(child.ok()?.stdout?))
        });
        let (feed, heard) = (Feed::new(pieces(), speed, spawn), Arc::clone(timeline));
        std::thread::spawn(move || feed_sound(feed, &heard, &gate));

        Self {
            range,
            looping,
            speed,
            mixer: Arc::clone(mixer),
            pictures,
            next: None,
            ends_after: (!looping).then_some((range.1 - at) / speed),
        }
    }

    /// The newest picture that's due, if there's one that hasn't been shown.
    pub fn poll(&mut self) -> Option<Picked> {
        let now = self.mixer.clock();
        let mut due = None;
        loop {
            if self.next.is_none() {
                self.next = self.pictures.try_recv().ok();
            }
            match self.next.take() {
                Some(picture) if picture.due <= now => due = Some(picture),
                later => {
                    self.next = later;
                    return due;
                }
            }
        }
    }

    /// Whether it has played to the end.
    pub fn finished(&mut self) -> bool {
        self.ends_after.is_some_and(|secs| self.mixer.clock() >= secs - 0.02)
            && self.next.is_none()
            && matches!(self.pictures.try_recv(), Err(TryRecvError::Disconnected))
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        // Ends the sound thread; the picture thread ends when its channel closes.
        self.mixer.restart();
    }
}

fn feed_pictures(mut feed: Feed, size: Size, fps: u32, tx: &SyncSender<Picked>, gate: &Gate) {
    let mut waiting = Some(gate);
    let mut buf = vec![0u8; (size.0 * size.1 * 4) as usize];
    let whole = (feed.pieces.range.1 - feed.pieces.range.0) / feed.speed;
    // How long there has been nothing to show.
    let mut empty = 0.0;
    while let Some(Open { piece, due, plays, opening }) = feed.next() {
        let (mut out, _job) = opening.join().unwrap_or_default();
        let frames = (plays * f64::from(fps) - 0.01).ceil() as u32;
        empty += plays;
        for k in 0..frames {
            if !out.as_mut().is_some_and(|o| o.read_exact(&mut buf).is_ok()) {
                break;
            }
            let into = f64::from(k) / f64::from(fps);
            let picture = Picked {
                image: opaque(size, &buf),
                at: piece.at + into * feed.speed,
                due: due + into,
            };
            if tx.send(picture).is_err() {
                return;
            }
            empty = 0.0;
            if let Some(gate) = waiting.take() {
                gate.ready();
            }
            feed.look_ahead(due + into);
        }
        // Nothing to show here, such as a missing file. The sound still sets the pace.
        if let Some(gate) = waiting.take() {
            gate.ready();
        }
        // Nor anywhere else in a loop, which would start FFmpeg over and over for ever.
        if empty >= whole - 0.001 {
            return;
        }
    }
}

fn feed_sound(mut feed: Feed, timeline: &Timeline, gate: &Gate) {
    const CHUNK: usize = 1024;
    let mut waiting = Some(gate);
    while let Some(Open { piece, due, plays, opening }) = feed.next() {
        let (mut out, _job) = opening.join().unwrap_or_default();
        let slots: Vec<usize> = timeline
            .sources
            .get(&piece.source)
            .map(|s| s.tracks.iter().map(|(slot, _)| *slot).collect())
            .unwrap_or_default();
        let at = |secs: f64| (secs * f64::from(SAMPLE_RATE)).round() as usize;
        // Counted from the start of the run, so rounding never adds up.
        let mut left = at(due + plays) - at(due);
        let mut bytes = vec![0u8; CHUNK * slots.len().max(1) * 8];
        while left > 0 {
            let count = left.min(CHUNK);
            let wanted = &mut bytes[..count * slots.len() * 8];
            // Sound that ends early, or isn't there, goes on as silence.
            if !out.as_mut().is_some_and(|o| o.read_exact(wanted).is_ok()) {
                out = None;
                wanted.fill(0);
            }
            let mut frames = vec![Frame::default(); count];
            if !slots.is_empty() {
                for (frame, raw) in frames.iter_mut().zip(wanted.chunks_exact(slots.len() * 8)) {
                    for (slot, lr) in slots.iter().zip(raw.chunks_exact(8)) {
                        frame[slot * 2] = f32::from_le_bytes([lr[0], lr[1], lr[2], lr[3]]);
                        frame[slot * 2 + 1] = f32::from_le_bytes([lr[4], lr[5], lr[6], lr[7]]);
                    }
                }
            }
            left -= count;
            let Some(mut buffered) = gate.mixer.push(gate.run, &frames) else {
                return;
            };
            if buffered > SOUND_AHEAD / 4 {
                if let Some(gate) = waiting.take() {
                    gate.ready();
                }
            }
            feed.look_ahead(due + plays - left as f64 / f64::from(SAMPLE_RATE));
            while buffered > SOUND_AHEAD {
                std::thread::sleep(Duration::from_millis(10));
                match gate.mixer.push(gate.run, &[]) {
                    Some(n) => buffered = n,
                    None => return,
                }
            }
        }
    }
    if let Some(gate) = waiting {
        gate.ready();
    }
}

/// Enough to see what happens in a clip.
const SMALL_FPS: u32 = 30;

/// Plays a range over and over, small and without sound, in one low-priority FFmpeg at a time.
/// Dropping it ends that at once.
pub struct SilentLoop {
    pictures: Receiver<ColorImage>,
    job: Arc<JobObject>,
}

impl SilentLoop {
    /// Calls `arrived` whenever there's a picture to show, and once it has ended.
    pub fn start(
        paths: FfmpegPaths,
        timeline: Timeline,
        range: (f64, f64),
        arrived: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let job = Arc::new(JobObject::in_background().ok()?);
        let (tx, pictures) = sync_channel(1);
        let decodes_in = Arc::clone(&job);
        std::thread::spawn(move || {
            feed_silently(&paths, &decodes_in, Arc::new(timeline), range, &tx, &arrived);
            drop(tx);
            arrived();
        });
        Some(Self { pictures, job })
    }

    /// The next picture if it's due. `Disconnected` once there won't be any more.
    pub fn poll(&self) -> Result<ColorImage, TryRecvError> {
        self.pictures.try_recv()
    }
}

impl Drop for SilentLoop {
    fn drop(&mut self) {
        self.job.stop();
    }
}

fn feed_silently(
    paths: &FfmpegPaths,
    job: &JobObject,
    timeline: Arc<Timeline>,
    range: (f64, f64),
    tx: &SyncSender<ColorImage>,
    arrived: &impl Fn(),
) {
    let size = timeline.canvas();
    let mut buf = vec![0u8; (size.0 * size.1 * 4) as usize];
    let mut due = Instant::now();
    let pieces = Pieces { timeline: Arc::clone(&timeline), at: range.0, range, looping: true };
    for piece in pieces {
        let Some(picture) = timeline.picture(&piece.source) else { return };
        let picture = Picture { fps: SMALL_FPS, ..picture };
        let spawned = spawn_small_preview(paths, job, &piece.source, piece.start, &picture);
        let Ok((mut child, mut frames)) = spawned else { return };
        let count = (piece.secs * f64::from(SMALL_FPS) - 0.01).ceil().max(1.0) as u32;
        let mut shown = 0;
        while shown < count && frames.read_exact(&mut buf).is_ok() {
            // Goes on from here after waiting for FFmpeg, instead of rushing to catch up.
            due = due.max(Instant::now());
            std::thread::sleep(due - Instant::now());
            if tx.send(opaque(size, &buf)).is_err() {
                return;
            }
            arrived();
            due += Duration::from_secs(1) / SMALL_FPS;
            shown += 1;
        }
        let _ = child.kill();
        let _ = child.wait();
        // Trying a broken video over and over would keep the PC busy for nothing.
        if shown == 0 {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_is_as_sharp_as_the_screen_shows_it_and_never_enlarged() {
        assert_eq!(room_for(600.0, 400.0), (854, 480));
        assert_eq!(room_for(1421.0, 799.0), (1920, 1080));
        assert_eq!(room_for(3800.0, 2000.0), (2560, 1440));
        let shown = |size, fps, frame, room| {
            let source = Source { size, fps, ..Source::default() };
            let timeline = Timeline {
                segments: vec![Segment::new("a", 0.0, 1.0)],
                sources: [("a".into(), source)].into(),
                frame,
                room,
                ..Timeline::default()
            };
            (timeline.canvas(), timeline.fps())
        };
        let (whole, tall) = (FrameShape::Original, FrameShape::Vertical);
        assert_eq!(shown((1920, 1032), 60, whole, (1920, 1080)), ((1920, 1032), 60));
        assert_eq!(shown((1920, 1032), 60, whole, (2560, 1440)), ((1920, 1032), 60));
        assert_eq!(shown((2560, 1440), 144, whole, (1280, 720)), ((1280, 720), 60));
        assert_eq!(shown((1920, 1080), 60, whole, (420, 236)), ((420, 236), 60), "a card in the library");
        assert_eq!(shown((1920, 1080), 24, tall, (1920, 1080)), ((608, 1080), 30));
    }

    #[test]
    fn a_loop_without_any_pictures_ends_instead_of_starting_ffmpeg_for_ever() {
        let timeline = Arc::new(Timeline { segments: vec![Segment::new("a", 0.0, 0.2)], ..Timeline::default() });
        let pieces = Pieces { timeline, at: 0.1, range: (0.0, 0.2), looping: true };
        let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = Arc::clone(&started);
        let spawn: Spawn = Arc::new(move |_, _| {
            count.fetch_add(1, Ordering::SeqCst);
            Some(Box::new(std::io::empty()))
        });
        let (tx, pictures) = sync_channel(PICTURES_AHEAD);
        let gate = Gate { mixer: TrackMixer::new(), run: 0, ready: AtomicU8::new(0) };
        let feed = Feed::new(pieces, 1.0, spawn);
        let feeding = std::thread::spawn(move || feed_pictures(feed, (4, 4), 30, &tx, &gate));
        let ended = pictures.recv_timeout(Duration::from_secs(10));
        assert_eq!(ended.err(), Some(std::sync::mpsc::RecvTimeoutError::Disconnected));
        feeding.join().unwrap();
        assert!(started.load(Ordering::SeqCst) < 10);
    }

    #[test]
    fn pieces_follow_the_cuts_and_loop_inside_the_range() {
        let timeline = Arc::new(Timeline {
            segments: vec![Segment::new("a", 10.0, 12.0), Segment::new("b", 0.0, 3.0)],
            ..Timeline::default()
        });
        let pieces = Pieces {
            timeline: Arc::clone(&timeline),
            at: 1.5,
            range: (1.0, 4.0),
            looping: true,
        };
        let got: Vec<_> = pieces.take(4).map(|p| (p.source, p.start, p.secs, p.at)).collect();
        assert_eq!(
            got,
            [
                ("a".into(), 11.5, 0.5, 1.5),
                ("b".into(), 0.0, 2.0, 2.0),
                ("a".into(), 11.0, 1.0, 1.0),
                ("b".into(), 0.0, 2.0, 2.0),
            ]
        );
        let once = Pieces { timeline, at: 4.0, range: (0.0, 5.0), looping: false };
        assert_eq!(once.count(), 1);
    }
}
