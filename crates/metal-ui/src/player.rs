use crate::audio_player::{Frame, TrackMixer, MAX_TRACKS};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::preview::{
    decode_single_frame_rgba, extract_filmstrip_rgba, spawn_audio_preview, spawn_video_preview,
};
use metal_ffmpeg::probe::probe_media;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PREVIEW_W: u32 = 854;
pub const PREVIEW_H: u32 = 480;
pub const FILMSTRIP_COUNT: usize = 9;
pub const FILMSTRIP_W: u32 = 128;
pub const FILMSTRIP_H: u32 = 72;

#[derive(Clone)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub timestamp_secs: f64,
    pub generation: u64,
}

/// Real FFmpeg-backed video + multi-track audio clip player with instant seek and filmstrip extraction.
/// All child FFmpeg processes run inside Win32 `JobObject`s so stopping or dropping guarantees 0 orphans.
pub struct ClipPlayer {
    pub clip_path: PathBuf,
    pub duration_secs: f64,
    pub fps: u32,
    /// Audio streams to play, in mixer order.
    streams: Vec<u32>,
    paths: Option<FfmpegPaths>,
    mixer: Arc<TrackMixer>,
    _audio_stream: Option<cpal::Stream>,
    stop_stream: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    latest_frame: Arc<Mutex<Option<DecodedFrame>>>,
    filmstrip_rgba: Arc<Mutex<Vec<Vec<u8>>>>,
    last_uploaded_gen: u64,
    pub video_texture: Option<egui::TextureHandle>,
    pub filmstrip_textures: Vec<egui::TextureHandle>,
    pub is_playing: bool,
}

impl ClipPlayer {
    pub fn open(
        clip_path: PathBuf,
        duration_secs: f64,
        fps: u32,
        mut streams: Vec<u32>,
        mixer: Arc<TrackMixer>,
    ) -> Self {
        streams.truncate(MAX_TRACKS);
        let paths = discover_ffmpeg().ok();
        let resolved_duration = if duration_secs > 0.1 {
            duration_secs
        } else if let Some(ref p) = paths {
            probe_media(p, &clip_path)
                .map(|m| m.duration_secs)
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let audio_stream = Self::try_open_cpal_output(Arc::clone(&mixer));

        let mut player = Self {
            clip_path: clip_path.clone(),
            duration_secs: resolved_duration.max(0.2),
            fps: fps.clamp(15, 60),
            streams,
            paths: paths.clone(),
            mixer,
            _audio_stream: audio_stream,
            stop_stream: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            latest_frame: Arc::new(Mutex::new(None)),
            filmstrip_rgba: Arc::new(Mutex::new(Vec::new())),
            last_uploaded_gen: 0,
            video_texture: None,
            filmstrip_textures: Vec::new(),
            is_playing: false,
        };

        // Spawn background filmstrip extraction
        if let Some(p) = paths {
            let strip_arc = Arc::clone(&player.filmstrip_rgba);
            let media = clip_path;
            let dur = player.duration_secs;
            std::thread::spawn(move || {
                if let Ok(job) = JobObject::new() {
                    let frames = extract_filmstrip_rgba(
                        &p,
                        &job,
                        &media,
                        dur,
                        FILMSTRIP_COUNT,
                        FILMSTRIP_W,
                        FILMSTRIP_H,
                    );
                    if let Ok(mut guard) = strip_arc.lock() {
                        *guard = frames;
                    }
                }
            });
        }

        // Start playing immediately from 0.0
        player.play_from(0.0, 0.0, player.duration_secs, true);
        player
    }

    fn try_open_cpal_output(mixer: Arc<TrackMixer>) -> Option<cpal::Stream> {
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: cpal::SampleRate(48_000),
            buffer_size: cpal::BufferSize::Default,
        };
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    mixer.render_stereo(data);
                },
                |_err| {},
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(stream)
    }

    pub fn stop_playback(&mut self) {
        self.stop_stream.store(true, Ordering::SeqCst);
        self.is_playing = false;
    }

    pub fn play_from(&mut self, start_secs: f64, trim_start: f64, trim_end: f64, looping: bool) {
        self.stop_stream.store(true, Ordering::SeqCst);
        let Some(paths) = self.paths.clone() else {
            return;
        };

        let stop = Arc::new(AtomicBool::new(false));
        self.stop_stream = Arc::clone(&stop);
        self.is_playing = true;

        let media = self.clip_path.clone();
        let fps = self.fps.min(30); // 30fps preview is smooth and lightweight
        let streams = self.streams.clone();
        let latest = Arc::clone(&self.latest_frame);
        let gen = Arc::clone(&self.generation);
        let mixer = Arc::clone(&self.mixer);

        // Video streaming thread
        let stop_v = Arc::clone(&stop);
        let paths_v = paths.clone();
        let media_v = media.clone();
        std::thread::spawn(move || {
            let mut cur_start = start_secs.clamp(trim_start, trim_end);
            let frame_bytes = (PREVIEW_W * PREVIEW_H * 4) as usize;
            let frame_dur = Duration::from_secs_f64(1.0 / f64::from(fps));

            loop {
                if stop_v.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(job) = JobObject::new() else { break };
                let Ok(mut child) = spawn_video_preview(
                    &paths_v,
                    &job,
                    &media_v,
                    cur_start,
                    PREVIEW_W,
                    PREVIEW_H,
                    fps,
                ) else {
                    break;
                };
                let Some(mut stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                };

                let stream_start = Instant::now();
                let mut frame_idx = 0u64;
                let mut buf = vec![0u8; frame_bytes];

                while !stop_v.load(Ordering::Relaxed) {
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let ts = cur_start + (frame_idx as f64) / f64::from(fps);
                    if ts > trim_end {
                        break;
                    }
                    let g = gen.fetch_add(1, Ordering::Relaxed) + 1;
                    if let Ok(mut guard) = latest.lock() {
                        *guard = Some(DecodedFrame {
                            width: PREVIEW_W,
                            height: PREVIEW_H,
                            rgba: buf.clone(),
                            timestamp_secs: ts,
                            generation: g,
                        });
                    }
                    frame_idx += 1;
                    let target_elapsed = frame_dur.mul_f64(frame_idx as f64);
                    if let Some(rem) = target_elapsed.checked_sub(stream_start.elapsed()) {
                        std::thread::sleep(rem);
                    }
                }

                let _ = child.kill();
                let _ = child.wait();

                if !looping || stop_v.load(Ordering::Relaxed) {
                    break;
                }
                cur_start = trim_start;
            }
        });

        if streams.is_empty() {
            return;
        }
        // Audio streaming thread (f32le, two channels per track -> TrackMixer)
        let stop_a = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut cur_start = start_secs.clamp(trim_start, trim_end);
            let frame_bytes = streams.len() * 2 * 4;
            let mut chunk = vec![0u8; 1024 * frame_bytes];

            loop {
                if stop_a.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(job) = JobObject::new() else { break };
                let Ok(mut child) = spawn_audio_preview(&paths, &job, &media, cur_start, &streams)
                else {
                    break;
                };
                let Some(mut stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                };

                while !stop_a.load(Ordering::Relaxed) {
                    // Pace audio feeder so ring buffer stays around ~200ms
                    while mixer.buffered_frames() > 16_000 && !stop_a.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    if stop_a.load(Ordering::Relaxed) {
                        break;
                    }
                    if stdout.read_exact(&mut chunk).is_err() {
                        break;
                    }
                    let frames: Vec<Frame> = chunk
                        .chunks_exact(frame_bytes)
                        .map(|bytes| {
                            let mut frame = Frame::default();
                            for (sample, b) in frame.iter_mut().zip(bytes.chunks_exact(4)) {
                                *sample = f32::from_le_bytes(b.try_into().unwrap());
                            }
                            frame
                        })
                        .collect();
                    mixer.push(&frames);
                }

                let _ = child.kill();
                let _ = child.wait();

                if !looping || stop_a.load(Ordering::Relaxed) {
                    break;
                }
                cur_start = trim_start;
            }
        });
    }

    /// Seeks immediately to `target_secs`. If playing, restarts the stream there;
    /// if paused, decodes the exact single frame on a background thread.
    pub fn seek(&mut self, target_secs: f64, trim_start: f64, trim_end: f64, looping: bool) {
        let clamped = target_secs.clamp(0.0, self.duration_secs);
        if self.is_playing {
            self.play_from(clamped, trim_start, trim_end, looping);
            return;
        }
        self.stop_stream.store(true, Ordering::SeqCst);
        let Some(paths) = self.paths.clone() else {
            return;
        };
        let media = self.clip_path.clone();
        let latest = Arc::clone(&self.latest_frame);
        let gen = Arc::clone(&self.generation);

        std::thread::spawn(move || {
            if let Ok(job) = JobObject::new() {
                if let Some(rgba) =
                    decode_single_frame_rgba(&paths, &job, &media, clamped, PREVIEW_W, PREVIEW_H)
                {
                    let g = gen.fetch_add(1, Ordering::Relaxed) + 1;
                    if let Ok(mut guard) = latest.lock() {
                        *guard = Some(DecodedFrame {
                            width: PREVIEW_W,
                            height: PREVIEW_H,
                            rgba,
                            timestamp_secs: clamped,
                            generation: g,
                        });
                    }
                }
            }
        });
    }

    /// Uploads any newly decoded video frame & filmstrip thumbnails to `egui` textures.
    /// Returns the latest decoded frame timestamp if a new frame was uploaded.
    pub fn poll_textures(&mut self, ctx: &egui::Context) -> Option<f64> {
        // Upload filmstrip once extracted
        if self.filmstrip_textures.is_empty() {
            let ready: Vec<Vec<u8>> = self
                .filmstrip_rgba
                .lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default();
            for (idx, rgba) in ready.into_iter().enumerate() {
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [FILMSTRIP_W as usize, FILMSTRIP_H as usize],
                    &rgba,
                );
                let tex = ctx.load_texture(
                    format!("filmstrip_{idx}"),
                    img,
                    egui::TextureOptions::LINEAR,
                );
                self.filmstrip_textures.push(tex);
            }
        }

        // Upload latest video frame if generation advanced
        let frame_opt = self.latest_frame.lock().ok().and_then(|g| g.clone());
        if let Some(frame) = frame_opt {
            if frame.generation > self.last_uploaded_gen {
                self.last_uploaded_gen = frame.generation;
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [frame.width as usize, frame.height as usize],
                    &frame.rgba,
                );
                match &mut self.video_texture {
                    Some(tex) => tex.set(img, egui::TextureOptions::LINEAR),
                    None => {
                        self.video_texture = Some(ctx.load_texture(
                            "clip_live_video",
                            img,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                return Some(frame.timestamp_secs);
            }
        }
        None
    }

    pub fn is_same_clip(&self, path: &Path) -> bool {
        self.clip_path == path
    }
}

impl Drop for ClipPlayer {
    fn drop(&mut self) {
        self.stop_stream.store(true, Ordering::SeqCst);
    }
}
