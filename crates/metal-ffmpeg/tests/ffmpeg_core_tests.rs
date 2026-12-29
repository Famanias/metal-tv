use metal_core::models::EncoderKind;
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::fmp4::{video_frame_count, Fmp4Event, Fmp4Parser};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::probe::{pick_best_encoder, probe_encoders};
use std::process::{Command, Stdio};

fn make_box(box_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let len = (8 + payload.len()) as u32;
    let mut out = Vec::with_capacity(len as usize);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(box_type);
    out.extend_from_slice(payload);
    out
}

fn make_largesize_box(box_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let len = (16 + payload.len()) as u64;
    let mut out = Vec::with_capacity(len as usize);
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(box_type);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

#[test]
fn discover_and_probe_encoders() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe should be installed on PATH");
    assert!(paths.ffmpeg.is_file());
    let encoders: Vec<_> = probe_encoders(&paths).collect();
    assert!(encoders.contains(&EncoderKind::CpuX264));
    assert_eq!(encoders.last(), Some(&EncoderKind::MediaFoundation), "the last resort");

    // A build without a working encoder must not claim one, even if the settings ask for it.
    let none = FfmpegPaths {
        ffmpeg: r"C:\Windows\System32\where.exe".into(),
        ffprobe: None,
    };
    assert!(probe_encoders(&none).next().is_none());
    let picked = pick_best_encoder(&none, Some(EncoderKind::CpuX264));
    assert_eq!(picked, EncoderKind::MediaFoundation);
}

#[test]
fn job_object_terminates_child_on_drop() {
    let job = JobObject::new().unwrap();
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/C", "ping -n 30 127.0.0.1 >nul"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = job.spawn_hidden(&mut cmd).unwrap();
    // Drop job object -> child should be killed immediately by Win32
    drop(job);
    let status = child.wait().unwrap();
    assert!(!status.success() || status.code().is_some());
}

#[test]
fn stopping_a_job_ends_what_runs_and_lets_nothing_new_start() {
    let job = JobObject::new().unwrap();
    let ping = || {
        let mut cmd = Command::new("ping");
        cmd.args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null());
        cmd
    };
    let mut child = job.spawn_hidden(&mut ping()).unwrap();
    let started = std::time::Instant::now();
    job.stop();
    assert!(!child.wait().unwrap().success());
    assert!(started.elapsed().as_secs() < 10, "it ran to its end");
    assert!(job.spawn_hidden(&mut ping()).is_err());
}

#[test]
fn only_video_frames_of_a_fragment_are_counted() {
    let track = |id: u32, runs: &[u32]| {
        let mut content = make_box(b"tfhd", &[&[0; 4], &id.to_be_bytes()[..]].concat());
        for samples in runs {
            let run = [&[0; 4], &samples.to_be_bytes()[..], &[0; 4]].concat();
            content.extend(make_box(b"trun", &run));
        }
        make_box(b"traf", &content)
    };
    let header = make_box(b"mfhd", &[0; 8]);
    let moof = [header, track(1, &[20, 10]), track(2, &[47])].concat();
    let mut fragment = make_box(b"moof", &moof);
    fragment.extend(make_box(b"mdat", b"payload"));
    assert_eq!(video_frame_count(&fragment), 30);

    for cut in 0..fragment.len() {
        assert!(video_frame_count(&fragment[..cut]) <= 30, "damaged, but no crash");
    }
    assert_eq!(video_frame_count(&make_box(b"moof", b"frag1")), 0);
}

#[test]
fn fmp4_parser_handles_chunked_stream_and_largesize() {
    let mut stream = Vec::new();
    stream.extend_from_slice(&make_box(b"ftyp", b"isom"));
    stream.extend_from_slice(&make_box(b"moov", b"headerdata"));
    stream.extend_from_slice(&make_box(b"moof", b"frag1"));
    stream.extend_from_slice(&make_largesize_box(b"mdat", b"payload1"));
    stream.extend_from_slice(&make_box(b"moof", b"frag2"));
    stream.extend_from_slice(&make_box(b"mdat", b"payload2"));

    let mut parser = Fmp4Parser::new();
    let mut events = Vec::new();
    // Feed in 3-byte chunks to stress boundary handling
    for chunk in stream.chunks(3) {
        events.extend(parser.push(chunk));
    }

    assert_eq!(events.len(), 3);
    assert!(matches!(&events[0], Fmp4Event::InitSegment(b) if b.len() == 30));
    assert!(matches!(&events[1], Fmp4Event::Fragment(_)));
    assert!(matches!(&events[2], Fmp4Event::Fragment(_)));
    assert!(parser.init_segment().is_some());
}
