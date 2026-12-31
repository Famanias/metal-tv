use metal_core::models::{EncoderKind, ResolutionPreset, SessionEvent, TrackKind};
use metal_core::traits::{AudioBackend, CaptureBackend};
use metal_daemon::frame_counts::FrameCounts;
use metal_daemon::pipe_feeder::DropOldestQueue;
use metal_daemon::recorder::CaptureSession;
use metal_daemon::ring_buffer::FragmentRingBuffer;
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::probe::probe_media;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::tempdir;

/// How many video frames a file really has.
fn frames_in(paths: &FfmpegPaths, file: &Path) -> u64 {
    let ffprobe = paths.ffprobe.as_ref().expect("ffprobe.exe required");
    let out = std::process::Command::new(ffprobe)
        .args(["-v", "error", "-select_streams", "v:0", "-count_packets"])
        .args(["-show_entries", "stream=nb_read_packets", "-of", "default=nk=1:nw=1"])
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().parse().unwrap()
}

struct FakeVideo {
    width: u32,
    height: u32,
    fps: u32,
    frame_idx: u32,
}

impl CaptureBackend for FakeVideo {
    fn width(&self) -> u32 {
        self.width
    }
    fn height(&self) -> u32 {
        self.height
    }
    fn fps(&self) -> u32 {
        self.fps
    }
    fn next_bgra_frame(&mut self, out: &mut Vec<u8>) -> bool {
        std::thread::sleep(Duration::from_millis(1000 / u64::from(self.fps)));
        let len = (self.width * self.height * 4) as usize;
        out.resize(len, 0);
        let v = (self.frame_idx % 255) as u8;
        for px in out.chunks_exact_mut(4) {
            px[0] = v;
            px[1] = 40;
            px[2] = 200;
            px[3] = 255;
        }
        self.frame_idx = self.frame_idx.wrapping_add(1);
        true
    }
}

struct SineAudio {
    freq: f32,
    sample_rate: u32,
    phase: f32,
}

impl AudioBackend for SineAudio {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    fn channels(&self) -> u16 {
        2
    }
    fn read_samples_f32(&mut self, out: &mut Vec<f32>) -> usize {
        std::thread::sleep(Duration::from_millis(20));
        let frames = (self.sample_rate / 50) as usize;
        out.clear();
        out.reserve(frames * 2);
        let step = 2.0 * std::f32::consts::PI * self.freq / self.sample_rate as f32;
        for _ in 0..frames {
            let s = (self.phase).sin() * 0.2;
            out.push(s);
            out.push(s);
            self.phase = (self.phase + step) % (2.0 * std::f32::consts::PI);
        }
        out.len()
    }
}

fn sine(freq: f32) -> Box<dyn AudioBackend> {
    Box::new(SineAudio {
        freq,
        sample_rate: 48_000,
        phase: 0.0,
    })
}

#[test]
fn ring_buffer_evicts_oldest_and_flushes_atomically() {
    let mut ring = FragmentRingBuffer::new(2); // one fragment per second
    ring.set_init_segment(b"INIT".to_vec());
    ring.push_fragment(b"FRAG1".to_vec());
    ring.push_fragment(b"FRAG2".to_vec());
    ring.push_fragment(b"FRAG3".to_vec());
    assert_eq!(ring.fragment_count(), 2);

    let dir = tempdir().unwrap();
    let dest = dir.path().join("clip.mp4");
    let written = ring.flush_to_file(&dest).unwrap();
    assert_eq!(written, 14);
    assert_eq!(std::fs::read(&dest).unwrap(), b"INITFRAG2FRAG3");

    // A clip is written from a clone, while new video goes on arriving.
    let saving = ring.clone();
    ring.push_fragment(b"FRAG4".to_vec());
    saving.flush_to_file(&dest).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"INITFRAG2FRAG3");
}

#[test]
fn ring_buffer_evicts_by_elapsed_duration_not_just_fragment_count() {
    // 60s buffer has max_fragments = 60, but if an encoder emits 15s GOPs,
    // pushing 6 fragments (90s span) must evict the oldest so span stays <= 60s.
    let mut ring = FragmentRingBuffer::new(60);
    ring.set_init_segment(b"INIT".to_vec());
    let base = Instant::now();
    for i in 0..6u64 {
        let ts = base + Duration::from_secs(i * 15);
        ring.push_fragment_at(ts, format!("F{i}").into_bytes());
    }
    // At t=75s, t=0s (age 75s > 60s) must be evicted; t=15..75s (5 fragments, span 60s) remain.
    assert_eq!(ring.fragment_count(), 5);
}

#[test]
fn ring_buffer_forgets_marks_with_their_fragment() {
    let mut ring = FragmentRingBuffer::new(2);
    let base = Instant::now();
    let at = |ms| base + Duration::from_millis(ms);
    let mark = |label: &str| SessionEvent {
        at_ms: 0,
        kind: "bookmark".into(),
        source: "hotkey".into(),
        label: label.into(),
    };
    let marks = |ring: &FragmentRingBuffer| -> Vec<(u128, String)> {
        ring.marks().into_iter().map(|(ago, e)| (ago.as_millis(), e.label)).collect()
    };
    ring.add_mark(at(500), mark("a"));
    assert!(marks(&ring).is_empty(), "nothing is buffered yet");
    ring.push_fragment_at(at(1000), vec![1]);
    ring.add_mark(at(1500), mark("b"));
    assert_eq!(marks(&ring), [(500, "a".into())], "b isn't in a fragment yet");
    ring.push_fragment_at(at(2000), vec![2]);
    assert_eq!(marks(&ring), [(1500, "a".into()), (500, "b".into())]);
    ring.push_fragment_at(at(3000), vec![3]);
    assert_eq!(marks(&ring), [(1500, "b".into())]);
}

#[test]
fn a_part_of_the_replay_keeps_its_marks_in_place() {
    let base = Instant::now();
    let at = |ms| base + Duration::from_millis(ms);
    let mut ring = FragmentRingBuffer::new(60);
    ring.set_init_segment(vec![0]);
    // Each fragment holds the second before it arrives.
    for i in 1..=10u8 {
        ring.push_fragment_at(at(u64::from(i) * 1000), vec![i]);
    }
    let kill = SessionEvent { at_ms: 0, kind: "kill".into(), source: "cs2".into(), label: "Ace".into() };
    ring.add_mark(at(5500), kill);
    let part = |from, to| {
        let mut part = ring.clone();
        part.cut(at(from), at(to));
        let dir = tempdir().unwrap();
        part.flush_to_file(&dir.path().join("clip.mp4")).unwrap();
        let marks: Vec<u128> = part.marks().iter().map(|(ago, _)| ago.as_millis()).collect();
        (std::fs::read(dir.path().join("clip.mp4")).unwrap(), marks)
    };
    assert_eq!(part(3500, 6500), (vec![0, 4, 5, 6, 7], vec![1500]));
    assert_eq!(part(0, 99_000).0.len(), 11, "more than there is");
    assert_eq!(part(50_000, 99_000).0, [0, 10], "never empty");
}

#[test]
fn ring_buffer_counts_only_the_frames_it_still_holds() {
    let mut ring = FragmentRingBuffer::new(2);
    let base = Instant::now();
    assert_eq!(ring.frame_counts(), FrameCounts::default());
    for (i, dropped) in [100, 20, 3].into_iter().enumerate() {
        let frames = FrameCounts { written: 30, dropped, repeated: 1 };
        ring.push_counted_fragment_at(base + Duration::from_secs(i as u64), vec![0], frames);
    }
    assert_eq!(ring.frame_counts(), FrameCounts { written: 60, dropped: 23, repeated: 2 });
}

#[test]
fn drop_oldest_queue_caps_size() {
    let q = DropOldestQueue::new(2);
    q.push(1);
    q.push(2);
    q.push(3);
    assert_eq!(q.pop(), Some(2));
    assert_eq!(q.pop(), Some(3));
}

#[test]
fn real_three_pipe_capture_produces_playable_two_track_mp4() {
    capture_and_check(EncoderKind::CpuX264);
}

/// The fallback on PCs without a graphics encoder, as the FFmpeg we ship has no x264.
#[test]
fn windows_encoder_can_run_the_replay_buffer() {
    capture_and_check(EncoderKind::MediaFoundation);
}

fn capture_and_check(encoder: EncoderKind) {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let session = CaptureSession::start(
        &paths,
        Box::new(FakeVideo {
            width: 320,
            height: 180,
            fps: 30,
            frame_idx: 0,
        }),
        vec![
            (TrackKind::Game, sine(440.0)),
            (TrackKind::Mic, sine(880.0)),
        ],
        encoder,
        ResolutionPreset::Native,
        1500,
    )
    .unwrap();
    session.start_replay(10);

    let deadline = Instant::now() + Duration::from_secs(10);
    while session.fragment_count() == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        session.fragment_count() >= 1,
        "expected at least 1 fMP4 fragment within 10s"
    );

    let dir = tempdir().unwrap();
    let out_mp4 = dir.path().join("ring_clip.mp4");
    let saved = session.replay_handle().unwrap().flush_clip(&out_mp4).unwrap();
    assert!(saved.size_bytes > 1024);

    session.stop();

    let probe = probe_media(&paths, &out_mp4).unwrap();
    assert_eq!(probe.width, 320);
    assert_eq!(probe.height, 180);
    let kinds: Vec<TrackKind> = probe.tracks.iter().map(|t| t.kind).collect();
    assert_eq!(kinds, [TrackKind::Game, TrackKind::Mic]);
    assert_eq!(probe.audio_streams, 3, "the mix comes first");
}

#[test]
fn evicted_ring_buffer_remux_rebases_timestamps_to_zero() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    // 2s buffer, run for ~4.5s so early fragments are evicted and remaining PTS starts > 0
    let session = CaptureSession::start(
        &paths,
        Box::new(FakeVideo {
            width: 320,
            height: 180,
            fps: 30,
            frame_idx: 0,
        }),
        vec![(TrackKind::Game, sine(440.0))],
        EncoderKind::CpuX264,
        ResolutionPreset::Native,
        1000,
    )
    .unwrap();
    session.start_replay(2);

    std::thread::sleep(Duration::from_millis(4500));
    let dir = tempdir().unwrap();
    let out_mp4 = dir.path().join("rebased_clip.mp4");
    let saved = session.replay_handle().unwrap().flush_clip(&out_mp4).unwrap();
    assert!(saved.size_bytes > 1024);
    assert_eq!(saved.frames.written, frames_in(&paths, &out_mp4), "the clip's own frames");
    session.stop();

    let probe = probe_media(&paths, &out_mp4).unwrap();
    assert!(
        probe.duration_secs > 0.5 && probe.duration_secs <= 4.0,
        "rebased clip duration should be ~2s (not cumulative uptime), got {}",
        probe.duration_secs
    );

    // Frame extraction at t=0.5s must succeed with real pixels
    let job = metal_ffmpeg::job_object::JobObject::new().unwrap();
    let frame = metal_ffmpeg::preview::decode_thumb_rgba(&paths, &job, &out_mp4, 0.5, (160, 90));
    assert!(
        frame.is_some(),
        "frame extraction at t=0.5s must succeed on rebased MP4"
    );
}

#[test]
fn wgc_and_wasapi_device_enumeration_succeeds() {
    let (_render_count, _capture_count) =
        metal_daemon::wasapi::enumerate_wasapi_endpoint_counts();
    let cap = metal_daemon::wgc::WgcCapture::new(30).expect("primary display");
    assert!(cap.width() >= 64 && cap.height() >= 64);
}

#[test]
fn wgc_created_on_one_thread_and_dropped_on_another_leaves_com_intact() {
    use windows::Win32::System::Com::{
        CoGetApartmentType, CoInitializeEx, CoUninitialize, APTTYPE, APTTYPEQUALIFIER,
        COINIT_APARTMENTTHREADED,
    };

    // Mirrors `open_real_session` + `CaptureSession::start`: created on one thread, used and
    // dropped on another. Neither thread's COM apartment may be leaked or torn down.
    let (cap, creator_sta) = std::thread::spawn(|| {
        let cap = metal_daemon::wgc::WgcCapture::new(30).expect("primary display");
        let sta = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if sta.is_ok() {
            unsafe { CoUninitialize() };
        }
        (cap, sta)
    })
    .join()
    .unwrap();
    assert!(
        creator_sta.is_ok(),
        "WgcCapture::new must not leave the creating thread in explicit MTA: {creator_sta:?}"
    );

    let (before, after) = std::thread::spawn(move || {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .expect("receiver STA init");
        let (mut apt_before, mut qual_before) = (APTTYPE::default(), APTTYPEQUALIFIER::default());
        let _ = unsafe { CoGetApartmentType(&mut apt_before, &mut qual_before) };

        let mut cap = cap;
        let mut frame = Vec::new();
        assert!(cap.next_bgra_frame(&mut frame));
        drop(cap);

        let (mut apt_after, mut qual_after) = (APTTYPE::default(), APTTYPEQUALIFIER::default());
        let _ = unsafe { CoGetApartmentType(&mut apt_after, &mut qual_after) };
        unsafe { CoUninitialize() };
        ((apt_before, qual_before), (apt_after, qual_after))
    })
    .join()
    .unwrap();
    assert_eq!(before, after, "WgcCapture::drop must not alter the dropping thread's COM apartment");
}

#[test]
fn wgc_repeated_start_and_close_across_threads_does_not_crash() {
    for _ in 0..10 {
        let cap = std::thread::spawn(|| {
            let _ = metal_daemon::wasapi::enumerate_wasapi_endpoint_counts();
            metal_daemon::wgc::WgcCapture::new(60).expect("primary display")
        })
        .join()
        .unwrap();
        std::thread::spawn(move || {
            let mut cap = cap;
            let mut frame = Vec::new();
            assert!(cap.next_bgra_frame(&mut frame));
            drop(cap);
        })
        .join()
        .unwrap();
    }
    // Give any asynchronous WGC cleanup callbacks time to run while the process is still alive.
    std::thread::sleep(Duration::from_millis(250));
}
