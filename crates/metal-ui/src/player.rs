use crate::audio_player::{TrackMixer, SAMPLE_RATE};
use crate::playback::{Picked, Playback, Timeline};
use crate::thumbs::Thumbs;
use crate::waveforms::Waveforms;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use metal_core::models::AudioTrack;
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::waveform::Waveform;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::CoIncrementMTAUsage;

/// A still picture to decode: which request it is, what's on the timeline, and the moment.
type StillRequest = (u64, Arc<Timeline>, f64);

/// Plays the open clip or edit, and decodes what the timeline shows of it.
/// All child FFmpeg processes run inside Win32 `JobObject`s so stopping or dropping guarantees 0 orphans.
pub struct ClipPlayer {
    pub clip_path: PathBuf,
    pub thumbs: Thumbs,
    pub waveforms: Waveforms,
    pub video_texture: Option<egui::TextureHandle>,
    timeline: Arc<Timeline>,
    paths: Option<FfmpegPaths>,
    /// Runs what decodes stills, timeline frames and waveforms.
    job: Option<Arc<JobObject>>,
    mixer: Arc<TrackMixer>,
    _output: Output,
    playback: Option<Playback>,
    ask_still: Sender<StillRequest>,
    stills: Receiver<(u64, Picked)>,
    /// Number of the newest still asked for. Older ones that arrive late aren't shown.
    still: u64,
}

/// Where the sound goes.
enum Output {
    Device { _stream: cpal::Stream },
    /// Without a sound device, a thread plays to nowhere in real time so the clock still runs.
    Silent { _stop: Sender<()> },
}

impl Output {
    fn open(mixer: &Arc<TrackMixer>) -> Self {
        mixer.device_lost.store(false, Ordering::Relaxed);
        let quiet = mixer.quiet.load(Ordering::Relaxed);
        if let Some(stream) = (!quiet).then(|| Self::open_device(mixer)).flatten() {
            return Self::Device { _stream: stream };
        }
        let (stop, stopped) = channel::<()>();
        let mixer = Arc::clone(mixer);
        std::thread::spawn(move || {
            let (start, mut done) = (Instant::now(), 0u64);
            let wait = Duration::from_millis(10);
            while stopped.recv_timeout(wait) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                let due = (start.elapsed().as_secs_f64() * f64::from(SAMPLE_RATE)) as u64;
                // After the PC slept this would be hours of sound.
                let frames = (due - done).min(u64::from(SAMPLE_RATE) / 10);
                mixer.render_stereo(&mut vec![0.0; frames as usize * 2]);
                done = due;
            }
        });
        Self::Silent { _stop: stop }
    }

    fn default_device() -> Option<cpal::Device> {
        // cpal shares one COM object between threads, but only keeps COM on for the thread that made
        // it. Once that thread ends, the next use crashes. This keeps COM on until the app closes.
        static COM: Once = Once::new();
        COM.call_once(|| {
            let _ = unsafe { CoIncrementMTAUsage() };
        });
        cpal::default_host().default_output_device()
    }

    fn open_device(mixer: &Arc<TrackMixer>) -> Option<cpal::Stream> {
        let device = Self::default_device()?;
        // Windows only takes sound the way the device is set up, which isn't always 48 kHz stereo.
        let config = device.default_output_config().ok()?.config();
        let mut fit = FitDevice::new(config.sample_rate.0, config.channels);
        let (play, lost) = (Arc::clone(mixer), Arc::clone(mixer));
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| fit.fill(data, |sound| play.render_stereo(sound)),
                move |_err| lost.device_lost.store(true, Ordering::Relaxed),
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(stream)
    }
}

/// Turns the mixer's 48 kHz stereo into what a sound device wants.
pub struct FitDevice {
    channels: usize,
    /// Frames of the mixer for each one of the device.
    step: f64,
    /// Where the device is between `last` and `next`.
    pos: f64,
    last: [f32; 2],
    next: [f32; 2],
    sound: Vec<f32>,
}

impl FitDevice {
    pub fn new(rate: u32, channels: u16) -> Self {
        Self {
            channels: usize::from(channels.max(1)),
            step: f64::from(SAMPLE_RATE) / f64::from(rate.max(1)),
            pos: 1.0,
            last: [0.0; 2],
            next: [0.0; 2],
            sound: Vec::new(),
        }
    }

    /// Fills `data`, asking `render` once for exactly as much stereo sound as that takes.
    pub fn fill(&mut self, data: &mut [f32], render: impl FnOnce(&mut [f32])) {
        let frames = data.len() / self.channels;
        if frames == 0 {
            return;
        }
        let needed = (self.pos + (frames - 1) as f64 * self.step) as usize;
        self.sound.clear();
        self.sound.resize(needed * 2, 0.0);
        render(&mut self.sound);
        let from = self.pos;
        let mut used = 0;
        for (i, out) in data.chunks_exact_mut(self.channels).enumerate() {
            let at = from + i as f64 * self.step;
            while used < at as usize {
                self.last = self.next;
                self.next = [self.sound[used * 2], self.sound[used * 2 + 1]];
                used += 1;
            }
            let part = at.fract() as f32;
            let [left, right] =
                std::array::from_fn(|ch| self.last[ch] + (self.next[ch] - self.last[ch]) * part);
            out.fill(0.0);
            match out {
                [one] => *one = (left + right) / 2.0,
                [l, r, ..] => (*l, *r) = (left, right),
                [] => {}
            }
        }
        self.pos = from + frames as f64 * self.step - used as f64;
    }
}

impl ClipPlayer {
    pub fn open(clip_path: PathBuf, timeline: Timeline, mixer: Arc<TrackMixer>) -> Self {
        let paths = discover_ffmpeg().ok();
        let (ask_still, asked) = channel::<StillRequest>();
        let (tx, stills) = channel();
        let job = JobObject::new().ok().map(Arc::new);
        let ffmpeg = paths.clone().zip(job.clone());
        std::thread::spawn(move || {
            let Some((paths, job)) = ffmpeg else {
                return;
            };
            while let Ok(first) = asked.recv() {
                // While scrubbing only the latest position matters.
                let (id, timeline, at) = asked.try_iter().last().unwrap_or(first);
                if let Some(picture) = timeline.still(&paths, &job, at) {
                    if tx.send((id, picture)).is_err() {
                        break;
                    }
                }
            }
        });
        Self {
            clip_path,
            thumbs: Thumbs::new(paths.clone(), job.clone()),
            waveforms: Waveforms::new(paths.clone(), job.clone()),
            video_texture: None,
            timeline: Arc::new(timeline),
            paths,
            job,
            _output: Output::open(&mixer),
            mixer,
            playback: None,
            ask_still,
            stills,
            still: 0,
        }
    }

    pub fn timeline(&self) -> Arc<Timeline> {
        Arc::clone(&self.timeline)
    }

    /// What's known so far of the waveform of one of the timeline's videos.
    pub fn waveform(&mut self, source: &Path) -> Arc<Mutex<Waveform>> {
        let tracks: Vec<AudioTrack> = match self.timeline.sources.get(source) {
            Some(known) => known.tracks.iter().map(|(_, track)| *track).collect(),
            None => Vec::new(),
        };
        self.waveforms.get(source, &tracks)
    }

    /// Changes what's on the timeline. Follow with `play_from` or `show`.
    pub fn set_timeline(&mut self, timeline: Timeline) {
        self.timeline = Arc::new(timeline);
    }

    pub fn play_from(&mut self, at: f64, range: (f64, f64), looping: bool, speed: f64) {
        self.stop_playback();
        self.still += 1;
        if let Some(paths) = &self.paths {
            let (timeline, mixer) = (&self.timeline, &self.mixer);
            self.playback = Some(Playback::start(paths, timeline, mixer, at, range, looping, speed));
        }
    }

    pub fn stop_playback(&mut self) {
        self.playback = None;
    }

    /// Stops and shows the exact frame at `at`.
    pub fn show(&mut self, at: f64) {
        self.stop_playback();
        self.still += 1;
        let _ = self.ask_still.send((self.still, Arc::clone(&self.timeline), at));
    }

    /// The range, looping and speed of what's playing now.
    pub fn playing(&self) -> Option<((f64, f64), bool, f64)> {
        self.playback.as_ref().map(|p| (p.range, p.looping, p.speed))
    }

    /// Whether playback has reached the end and stopped there.
    pub fn finished(&mut self) -> bool {
        self.playback.as_mut().is_some_and(Playback::finished)
    }

    /// Puts the picture that's due on screen. Returns its moment if it's from playback.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<f64> {
        if self.mixer.device_lost.load(Ordering::Relaxed) {
            self._output = Output::open(&self.mixer);
        }
        let current = self.still;
        let still = self.stills.try_iter().filter(|(id, _)| *id == current).last();
        let played = self.playback.as_mut().and_then(Playback::poll);
        let at = played.as_ref().map(|p| p.at);
        if let Some(picture) = played.or(still.map(|(_, picture)| picture)) {
            let image = picture.image;
            match &mut self.video_texture {
                Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
                None => {
                    let name = "clip_live_video";
                    let tex = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                    self.video_texture = Some(tex);
                }
            }
        }
        at
    }

    pub fn is_same_clip(&self, path: &Path) -> bool {
        self.clip_path == path
    }
}

/// Lets go of the videos straight away: Windows doesn't rename or delete a file that's open.
impl Drop for ClipPlayer {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_device_is_found_again_after_the_first_thread_ended() {
        for _ in 0..3 {
            std::thread::spawn(|| drop(Output::default_device())).join().unwrap();
        }
    }

    #[test]
    fn sound_fits_devices_of_every_rate_and_number_of_channels() {
        for (rate, channels) in [(48_000, 2), (44_100, 2), (96_000, 8), (192_000, 1), (16_000, 2)] {
            let mut fit = FitDevice::new(rate, channels);
            let wide = usize::from(channels);
            // A 100 Hz tone, left only, for a second in blocks of an awkward size.
            let (mut asked, mut heard) = (0usize, Vec::new());
            for _ in 0..rate / 441 {
                let mut block = vec![9.0; 441 * wide];
                fit.fill(&mut block, |sound| {
                    for lr in sound.chunks_exact_mut(2) {
                        let at = asked as f32 / SAMPLE_RATE as f32;
                        lr.copy_from_slice(&[(at * 100.0 * std::f32::consts::TAU).sin(), 0.0]);
                        asked += 1;
                    }
                });
                heard.extend(block);
            }
            let frames = heard.len() / wide;
            let secs = frames as f64 / f64::from(rate);
            assert!((asked as f64 / f64::from(SAMPLE_RATE) - secs).abs() < 0.001, "{rate}: keeps time");
            let loud = if channels == 1 { 0.5 } else { 1.0 };
            for (i, frame) in heard.chunks_exact(wide).enumerate().skip(10) {
                // It plays one frame of the mixer late.
                let at = i as f64 / f64::from(rate) - 1.0 / f64::from(SAMPLE_RATE);
                let tone = (at * 100.0 * std::f64::consts::TAU).sin() as f32 * loud;
                assert!((frame[0] - tone).abs() < 0.01, "{rate} Hz, frame {i}: {} not {tone}", frame[0]);
                assert!(frame[1..].iter().all(|s| *s == 0.0));
            }
        }
    }
}
