use metal_core::edit::Segment;
use metal_core::models::{AudioTrack, TrackKind};
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ui::audio_player::{TrackMixer, SAMPLE_RATE};
use metal_ui::playback::{Playback, Source, Timeline};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tempfile::tempdir;

/// Brightness gives the frame number modulo 50; a beep marks every whole second.
fn clip(ffmpeg: &Path, out: &Path, size: &str) {
    let video = format!("color=s={size}:r=30,format=yuv420p,geq=lum='16+4*mod(N,50)':cb=128:cr=128");
    let sound = "aevalsrc='if(lt(mod(t,1),0.02),0.5*sin(2*PI*1000*t),0)':s=48000";
    let status = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", &video])
        .args(["-f", "lavfi", "-i", sound, "-t", "8", "-c:v", "libx264", "-preset", "ultrafast"])
        .args(["-qp", "4", "-g", "60", "-c:a", "aac", "-b:a", "192k"])
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn playback_crosses_cuts_and_loops_without_a_stall() {
    plays_across_cuts_and_a_loop(1.0);
}

#[test]
fn slow_motion_takes_longer_and_stays_in_step() {
    plays_across_cuts_and_a_loop(0.5);
}

#[test]
fn fast_playback_stays_in_step() {
    plays_across_cuts_and_a_loop(2.0);
}

/// Times without "at" are in playing time, which isn't clip time at another speed.
fn plays_across_cuts_and_a_loop(speed: f64) {
    // These measure real time, so they'd slow each other down.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let dir = tempdir().unwrap();
    let (a, b) = (dir.path().join("a.mp4"), dir.path().join("b.mp4"));
    clip(&paths.ffmpeg, &a, "1280x720");
    clip(&paths.ffmpeg, &b, "640x480");

    let source = |size| Source {
        size,
        tracks: vec![(0, AudioTrack::new(TrackKind::Game, 0))],
        ..Source::default()
    };
    let timeline = Arc::new(Timeline {
        segments: vec![
            Segment::new(&a, 1.5, 3.0),
            Segment::new(&b, 5.2, 6.4),
            Segment::new(&a, 0.0, 1.0),
        ],
        sources: [(a, source((1280, 720))), (b, source((640, 480)))].into(),
        ..Timeline::default()
    });
    let total = timeline.total();
    assert_eq!(timeline.canvas(), (854, 480));

    // Stands in for the sound card: takes sound in real time, and keeps it.
    let mixer = TrackMixer::new();
    mixer.set_tracks(&[AudioTrack::new(TrackKind::Game, 0)]);
    let stop = Arc::new(AtomicBool::new(false));
    let card = {
        let (mixer, stop) = (Arc::clone(&mixer), Arc::clone(&stop));
        std::thread::spawn(move || {
            let (start, mut heard, mut blocks) = (Instant::now(), Vec::<f32>::new(), 0u32);
            while !stop.load(Ordering::Relaxed) {
                let clock = mixer.clock();
                let mut block = [0.0_f32; 960];
                mixer.render_stereo(&mut block);
                if mixer.clock() > clock || clock > 0.0 {
                    heard.extend(block.iter().step_by(2));
                }
                blocks += 1;
                let next = start + Duration::from_millis(10) * blocks;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            heard
        })
    };

    let opened = Instant::now();
    let mut playback = Playback::start(&paths, &timeline, &mixer, 0.0, (0.0, total), true, speed);
    let mut shown: Vec<(f64, f64, f64, u8)> = Vec::new(); // wall, due, at, brightness
    let mut started = None;
    // Once through and into the second lap, so the loop is a cut too.
    while mixer.clock() < (total + 1.8) / speed {
        if let Some(p) = playback.poll() {
            let first = *started.get_or_insert_with(Instant::now);
            let middle = p.image.height() / 2 * p.image.width() + p.image.width() / 2;
            shown.push((first.elapsed().as_secs_f64(), p.due, p.at, p.image.pixels[middle].r()));
        }
        assert!(opened.elapsed().as_secs() < 30, "playback stands still");
        std::thread::sleep(Duration::from_millis(2));
    }
    let lap = (Instant::now() - started.unwrap()).as_secs_f64();
    let stalled = lap - mixer.clock();
    drop(playback);
    stop.store(true, Ordering::Relaxed);
    let heard = card.join().unwrap();

    // The picture shown is the one that belongs there.
    for (_, _, at, brightness) in &shown {
        let source_secs = match *at + 1e-6 {
            t if t < 1.5 => t + 1.5,
            t if t < 2.7 => t - 1.5 + 5.2,
            t => t - 2.7,
        };
        // The nearest frame, up to half a step of the preview ahead.
        let frame = ((source_secs + speed.min(1.0) / 60.0 - 0.001) * 30.0) as u32 % 50;
        // Limited range to full range.
        let want = f64::from(4 * frame) * 255.0 / 219.0;
        assert!((f64::from(*brightness) - want).abs() < 3.0, "at {at}: {brightness} for {want}");
    }

    let gap = |around: f64| {
        let i = shown.iter().position(|s| s.1 >= around - 1e-6).unwrap();
        shown[i].0 - shown[i - 1].0
    };
    let cuts = [1.5, 2.7, total].map(|t| gap(t / speed) * 1000.0);
    let usual = 1000.0 / f64::from(timeline.fps());
    println!("gap between pictures at the cuts: {cuts:.0?} ms (usually {usual:.0} ms)");
    println!("sound stood still for {:.0} ms in all; first picture after {:.0} ms",
        stalled * 1000.0, (started.unwrap() - opened).as_secs_f64() * 1000.0);
    // Generous, for a busy machine. A cold start of FFmpeg alone takes longer than this.
    assert!(cuts.iter().all(|ms| *ms < 200.0), "{cuts:?}");
    assert!(stalled < 0.25, "{stalled}");

    // Beeps fall where the source's whole seconds land, on both sides of every cut.
    let mut beeps: Vec<f64> = Vec::new();
    for (i, s) in heard.iter().enumerate() {
        let t = i as f64 / f64::from(SAMPLE_RATE);
        if s.abs() > 0.2 && beeps.last().is_none_or(|last| t - last > 0.1) {
            beeps.push(t);
        }
    }
    println!("beeps at {:.3?}", beeps);
    if speed == 1.0 {
        let expected = [0.5, 1.5 + 0.8, 2.7, total + 0.5];
        assert!(beeps.len() >= expected.len(), "{beeps:?}");
        for (beep, want) in beeps.iter().zip(expected) {
            assert!((beep - want).abs() < 0.015 + stalled.max(0.0), "{beeps:?} for {expected:?}");
        }
        return;
    }
    // Changing the speed of sound works in blocks of about 0.04 seconds. That moves a beep a
    // little, and can lose or add one right at a cut.
    for want in [0.5, 1.5 + 0.8, total + 0.5].map(|t| t / speed) {
        let near = |beep: &f64| (beep - want).abs() < 0.06 + stalled.max(0.0);
        assert!(beeps.iter().any(near), "{beeps:?} without {want}");
    }
}
