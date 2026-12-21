use crate::pipe_feeder::{DropOldestQueue, OutboundNamedPipe};
use crate::ring_buffer::{FragmentRingBuffer, RingError};
use metal_core::models::{EncoderKind, ResolutionPreset};
use metal_core::traits::{AudioBackend, CaptureBackend};
use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::fmp4::{Fmp4Event, Fmp4Parser};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::pipeline::{build_capture_args, CaptureOutputMode, CapturePipelineConfig};
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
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

pub struct CaptureSession {
    stop: Arc<AtomicBool>,
    ring: Arc<Mutex<FragmentRingBuffer>>,
    ffmpeg_path: std::path::PathBuf,
    _job: JobObject,
    child: Mutex<Option<Child>>,
    handles: Vec<JoinHandle<()>>,
}

impl CaptureSession {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        paths: &FfmpegPaths,
        mut video: Box<dyn CaptureBackend>,
        mut game_audio: Box<dyn AudioBackend>,
        mic_audio: Option<Box<dyn AudioBackend>>,
        encoder: EncoderKind,
        resolution: ResolutionPreset,
        video_bitrate_kbps: u32,
        buffer_seconds: u32,
        output_mode: CaptureOutputMode,
    ) -> Result<Self, RecorderError> {
        let uid = uuid::Uuid::new_v4().simple();
        let v_pipe_name = format!(r"\\.\pipe\metal-tv-v-{uid}");
        let g_pipe_name = format!(r"\\.\pipe\metal-tv-g-{uid}");
        let m_pipe_name = mic_audio
            .as_ref()
            .map(|_| format!(r"\\.\pipe\metal-tv-m-{uid}"));

        // 1 MiB video pipe buffer, 64 KiB audio pipe buffers
        let v_pipe = OutboundNamedPipe::create(&v_pipe_name, 1024 * 1024)?;
        let g_pipe = OutboundNamedPipe::create(&g_pipe_name, 64 * 1024)?;
        let m_pipe = match &m_pipe_name {
            Some(name) => Some(OutboundNamedPipe::create(name, 64 * 1024)?),
            None => None,
        };

        let is_ring = matches!(output_mode, CaptureOutputMode::FragmentedStdout);
        let pipe_cfg = CapturePipelineConfig {
            width: video.width(),
            height: video.height(),
            fps: video.fps(),
            video_bitrate_kbps,
            resolution,
            encoder,
            video_pipe: v_pipe_name,
            game_audio_pipe: g_pipe_name,
            mic_audio_pipe: m_pipe_name,
            sample_rate: game_audio.sample_rate(),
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
        let mut handles = Vec::new();

        if let Some(stderr) = stderr {
            handles.push(std::thread::spawn(move || {
                use std::io::{BufRead, BufReader};
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        tracing::warn!(target: "metal_ffmpeg", "{line}");
                    }
                }
            }));
        }

        // Video capture -> drop-oldest queue (cap 4) -> video pipe thread
        let v_queue: Arc<DropOldestQueue<Vec<u8>>> = DropOldestQueue::new(4);
        let stop_vcap = Arc::clone(&stop);
        let vq_prod = Arc::clone(&v_queue);
        handles.push(std::thread::spawn(move || {
            let mut frame = Vec::new();
            while !stop_vcap.load(Ordering::Relaxed) {
                if !video.next_bgra_frame(&mut frame) {
                    break;
                }
                vq_prod.push(frame.clone());
            }
            vq_prod.close();
        }));

        let stop_vpipe = Arc::clone(&stop);
        handles.push(std::thread::spawn(move || {
            if v_pipe.wait_for_client().is_ok() {
                while !stop_vpipe.load(Ordering::Relaxed) {
                    let Some(frame) = v_queue.pop() else {
                        break;
                    };
                    if v_pipe.write_all(&frame).is_err() {
                        break;
                    }
                }
                v_pipe.finish();
            }
        }));

        // Game audio pipe thread
        let stop_g = Arc::clone(&stop);
        handles.push(std::thread::spawn(move || {
            if g_pipe.wait_for_client().is_ok() {
                let mut samples = Vec::new();
                while !stop_g.load(Ordering::Relaxed) {
                    let n = game_audio.read_samples_f32(&mut samples);
                    if n == 0 {
                        break;
                    }
                    let bytes = unsafe {
                        std::slice::from_raw_parts(
                            samples.as_ptr().cast::<u8>(),
                            std::mem::size_of_val(samples.as_slice()),
                        )
                    };
                    if g_pipe.write_all(bytes).is_err() {
                        break;
                    }
                }
                g_pipe.finish();
            }
        }));

        // Optional mic audio pipe thread
        if let (Some(m_pipe), Some(mut mic)) = (m_pipe, mic_audio) {
            let stop_m = Arc::clone(&stop);
            handles.push(std::thread::spawn(move || {
                if m_pipe.wait_for_client().is_ok() {
                    let mut samples = Vec::new();
                    while !stop_m.load(Ordering::Relaxed) {
                        let n = mic.read_samples_f32(&mut samples);
                        if n == 0 {
                            break;
                        }
                        let bytes = unsafe {
                            std::slice::from_raw_parts(
                                samples.as_ptr().cast::<u8>(),
                                std::mem::size_of_val(samples.as_slice()),
                            )
                        };
                        if m_pipe.write_all(bytes).is_err() {
                            break;
                        }
                    }
                    m_pipe.finish();
                }
            }));
        }

        // fMP4 stdout reader -> FragmentRingBuffer
        if let Some(mut stdout) = stdout {
            let ring_ref = Arc::clone(&ring);
            let stop_r = Arc::clone(&stop);
            handles.push(std::thread::spawn(move || {
                let mut parser = Fmp4Parser::new();
                let mut buf = [0u8; 32 * 1024];
                while !stop_r.load(Ordering::Relaxed) {
                    match stdout.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            for ev in parser.push(&buf[..n]) {
                                let mut guard = ring_ref.lock().unwrap();
                                match ev {
                                    Fmp4Event::InitSegment(b) => guard.set_init_segment(b),
                                    Fmp4Event::Fragment(b) => guard.push_fragment(b),
                                }
                            }
                        }
                    }
                }
            }));
        }

        Ok(Self {
            stop,
            ring,
            ffmpeg_path: paths.ffmpeg.clone(),
            _job: job,
            child: Mutex::new(Some(child)),
            handles,
        })
    }

    pub fn fragment_count(&self) -> usize {
        self.ring.lock().unwrap().fragment_count()
    }

    /// Flushes the ring buffer and runs a fast lossless FFmpeg remux (`-map 0 -c copy
    /// -avoid_negative_ts make_zero -movflags +faststart`) so evicted fragments always
    /// start at PTS 0.0s with a full seek index.
    pub fn flush_clip(&self, dest: &Path) -> Result<u64, RingError> {
        let raw_tmp = dest.with_extension("tmp.fmp4");
        self.ring.lock().unwrap().flush_to_file(&raw_tmp)?;

        let remux_tmp = dest.with_extension("remux.mp4");
        let remux_ok = JobObject::new().ok().and_then(|job| {
            let mut cmd = Command::new(&self.ffmpeg_path);
            cmd.args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-i",
                &raw_tmp.to_string_lossy(),
                "-map",
                "0",
                "-c",
                "copy",
                "-avoid_negative_ts",
                "make_zero",
                "-movflags",
                "+faststart",
                &remux_tmp.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
            let mut child = job.spawn_hidden(&mut cmd).ok()?;
            let status = child.wait().ok()?;
            status.success().then_some(())
        });

        let _ = std::fs::remove_file(&raw_tmp);

        if remux_ok.is_some() && remux_tmp.exists() {
            std::fs::rename(&remux_tmp, dest)?;
            Ok(std::fs::metadata(dest)?.len())
        } else {
            let _ = std::fs::remove_file(&remux_tmp);
            // Fallback to direct fMP4 flush if remux failed
            self.ring.lock().unwrap().flush_to_file(dest)
        }
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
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
