use metal_core::edit::{BlurBox, BlurStyle, Crop, CropShape, EditList, FrameShape, Segment, TrackVolume};
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, ClipMetadata, EncoderKind, ExportRequest, ExportTarget, TrackKind};
use metal_core::traits::LibraryStore;
use metal_ffmpeg::animation::{animate_last, render_animation, AnimationFormat};
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::export::{run_export, ExportError};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::probe::probe_media;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::{tempdir, TempDir};

struct Rig {
    paths: FfmpegPaths,
    job: JobObject,
    dir: TempDir,
}

/// Each frame's brightness gives its number, modulo 50.
const COUNTER: &str = "format=yuv420p,geq=lum='16+4*mod(N,50)':cb=128:cr=128";

impl Rig {
    fn new() -> Self {
        Self {
            paths: discover_ffmpeg().expect("ffmpeg.exe required"),
            job: JobObject::new().unwrap(),
            dir: tempdir().unwrap(),
        }
    }

    fn ffmpeg(&self, args: &[&str]) -> Vec<u8> {
        let mut cmd = Command::new(&self.paths.ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-y"]).args(args);
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    }

    /// Makes a clip whose tracks beep once a second: `(track name, Hz, seconds past the second)`.
    fn clip(&self, name: &str, video: &str, secs: u32, tracks: &[(&str, u32, f32)]) -> PathBuf {
        let out = self.dir.path().join(name);
        let mut args: Vec<String> = ["-f", "lavfi", "-i", video].map(String::from).to_vec();
        for (_, hz, at) in tracks {
            args.extend(["-f".into(), "lavfi".into(), "-i".into()]);
            args.push(format!(
                "aevalsrc='if(between(mod(t,1),{at},{at}+0.02),0.5*sin(2*PI*{hz}*t),0)':s=48000:d={secs}"
            ));
        }
        for i in 0..=tracks.len() {
            args.extend(["-map".into(), i.to_string()]);
        }
        for (i, (name, ..)) in tracks.iter().enumerate() {
            args.extend([format!("-metadata:s:a:{i}"), format!("handler_name={name}")]);
        }
        let enc = "-c:v libx264 -preset ultrafast -qp 4 -g 60 -c:a aac -b:a 192k -ac 2 -t";
        args.extend(enc.split(' ').map(String::from));
        args.extend([secs.to_string(), out.to_string_lossy().into_owned()]);
        self.ffmpeg(&args.iter().map(String::as_str).collect::<Vec<_>>());
        out
    }

    /// Every frame as raw yuv420p.
    fn frames(&self, path: &Path, (w, h): (usize, usize)) -> Vec<Vec<u8>> {
        let path = path.to_str().unwrap();
        let args = ["-i", path, "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"];
        let raw = self.ffmpeg(&args);
        assert_eq!(raw.len() % (w * h * 3 / 2), 0);
        raw.chunks(w * h * 3 / 2).map(<[u8]>::to_vec).collect()
    }

    /// When each beep of `hz` starts.
    fn beeps(&self, path: &Path, hz: u32) -> Vec<f64> {
        let filter = format!("pan=mono|c0=c0,bandpass=f={hz}:width_type=h:w=400");
        let path = path.to_str().unwrap();
        let raw = self.ffmpeg(&["-i", path, "-af", &filter, "-f", "f32le", "-ar", "48000", "-"]);
        let mut found = Vec::new();
        let mut quiet_since = -1.0;
        for (i, b) in raw.chunks_exact(4).enumerate() {
            let t = i as f64 / 48_000.0;
            if f32::from_le_bytes(b.try_into().unwrap()).abs() > 0.12 {
                if t - quiet_since > 0.1 {
                    found.push(t);
                }
                quiet_since = t;
            }
        }
        found
    }

    /// How many beeps of `hz` there are. A video without sound has none.
    fn beeps_if_any(&self, path: &Path, hz: u32) -> usize {
        match probe_media(&self.paths, path).unwrap().audio_streams {
            0 => 0,
            _ => self.beeps(path, hz).len(),
        }
    }

    fn request(&self, segments: Vec<Segment>) -> ExportRequest {
        ExportRequest {
            segments,
            output_path: self.dir.path().join("out.mp4"),
            target: ExportTarget::Original,
            tracks: vec![AudioTrack::new(TrackKind::Game, 0), AudioTrack::new(TrackKind::Mic, 1)],
            frame: FrameShape::Original,
            blur: vec![],
            encoder: EncoderKind::CpuX264,
        }
    }

    fn export(&self, req: &ExportRequest) -> Result<(), ExportError> {
        run_export(&self.paths, &self.job, req, || req.encoder, |_| true)
    }
}

const GAME: (&str, u32, f32) = ("Game Audio", 1000, 0.0);
const MIC: (&str, u32, f32) = ("Microphone", 4000, 0.5);

fn assert_near(found: &[f64], expected: &[f64]) {
    assert_eq!(found.len(), expected.len(), "{found:?} vs {expected:?}");
    for (f, e) in found.iter().zip(expected) {
        assert!((f - e).abs() < 0.008, "{found:?} vs {expected:?}");
    }
}

#[test]
fn an_export_that_copies_the_picture_looks_for_no_encoder() {
    let rig = Rig::new();
    let clip = rig.clip("a.mp4", "color=s=640x360:r=30", 2, &[GAME]);
    let req = rig.request(vec![Segment::new(clip, 0.0, 2.0)]);
    let encoder = || panic!("finding an encoder takes a while");
    run_export(&rig.paths, &rig.job, &req, encoder, |_| true).unwrap();
}

#[test]
fn joined_parts_are_exact_to_the_frame_and_their_sound_stays_aligned() {
    let rig = Rig::new();
    let a = rig.clip("a.mp4", &format!("color=s=640x360:r=30,{COUNTER}"), 6, &[GAME, MIC]);
    // Another size, shape and frame rate, and no game track.
    let b = rig.clip("b.mp4", &format!("color=s=480x360:r=60,{COUNTER}"), 3, &[MIC]);
    let parts = [(&a, 0.9, 2.0), (&b, 0.4, 1.4), (&a, 3.3, 4.8), (&a, 0.4, 1.1)];
    let mut req = rig.request(parts.iter().map(|(p, i, o)| Segment::new(*p, *i, *o)).collect());
    rig.export(&req).unwrap();

    // The first part's size, the fastest source's rate.
    let frames = rig.frames(&req.output_path, (640, 360));
    let mut expected = Vec::new();
    for (path, start, end) in parts {
        let fps = if path == &a { 30.0 } else { 60.0 };
        for k in 0..((end - start) * 60.0_f64).round() as usize {
            // At 60 fps each 30 fps frame shows twice.
            expected.push(((start * fps).round() as usize + k * fps as usize / 60) % 50);
        }
    }
    assert_eq!(frames.len(), expected.len());
    for (i, (frame, want)) in frames.iter().zip(&expected).enumerate() {
        let luma = i32::from(frame[180 * 640 + 320]);
        let got = (luma - 16 + 2) / 4;
        assert_eq!(got, *want as i32, "frame {i} (luma {luma})");
    }
    // The narrower clip is centred between black bars.
    let in_b = &frames[33 * 2 + 20];
    assert!(in_b[180 * 640 + 10] < 20 && in_b[180 * 640 + 630] < 20);

    // Parts start at 0, 1.1, 2.1 and 3.6 s.
    assert_near(&rig.beeps(&req.output_path, 1000), &[0.1, 1.1 + 1.0 + 0.7, 3.6 + 0.6]);
    assert_near(
        &rig.beeps(&req.output_path, 4000),
        &[0.6, 1.1 + 0.1, 2.1 + 0.2, 2.1 + 1.2, 3.6 + 0.1],
    );
    let probe = probe_media(&rig.paths, &req.output_path).unwrap();
    assert_eq!(probe.tracks, [AudioTrack::new(TrackKind::Mix, 0)]);

    req.tracks[0].muted = true;
    rig.export(&req).unwrap();
    assert_near(&rig.beeps(&req.output_path, 1000), &[]);

    // Never over a source.
    req.output_path = a.clone();
    let before = std::fs::metadata(&a).unwrap().len();
    assert!(matches!(rig.export(&req), Err(ExportError::OutputIsSource)));
    assert_eq!(std::fs::metadata(&a).unwrap().len(), before);
}

#[test]
fn a_size_target_holds_for_the_total_length() {
    let rig = Rig::new();
    // Noise is the worst case for an encoder.
    let noise = "nullsrc=s=1280x720:r=60,format=yuv420p,noise=alls=60:allf=t";
    let clip = rig.clip("noise.mp4", noise, 5, &[GAME]);
    let mut req = rig.request((0..6).map(|_| Segment::new(&clip, 0.5, 4.5)).collect());
    for mb in [1, 3] {
        req.target = ExportTarget::CustomMb(mb);
        rig.export(&req).unwrap();
        let out = probe_media(&rig.paths, &req.output_path).unwrap();
        assert!(out.size_bytes <= u64::from(mb) * 1024 * 1024, "{mb} MB: {}", out.size_bytes);
        assert!((out.duration_secs - 24.0).abs() < 0.1);
    }

    let hour = vec![Segment::new(&clip, 0.0, 3600.0)];
    let too_long = rig.export(&ExportRequest { segments: hour, ..req.clone() });
    assert!(matches!(too_long, Err(ExportError::TooLong(_))));
}

/// Fine black and white stripes inside the box, plain grey around it.
const SECRET: BlurBox = BlurBox::new(0.25, 0.5, 0.25, 0.25, BlurStyle::Heavy);
const STRIPES: &str = "color=s=640x360:r=30,format=yuv420p,\
    geq=lum='if(between(X,160,319)*between(Y,180,269),16+219*mod(floor(X/2)+N,2),126)'\
    :cb='if(between(X,80,159)*between(Y,90,134),240,128)':cr=128";

/// Biggest step between neighbouring pixels in a region of the brightness plane.
fn detail(frame: &[u8], w: usize, (x0, y0, x1, y1): (usize, usize, usize, usize)) -> u8 {
    (y0..y1)
        .flat_map(|y| (x0..x1 - 1).map(move |x| y * w + x))
        .map(|i| frame[i].abs_diff(frame[i + 1]))
        .max()
        .unwrap()
}

#[test]
fn no_exported_frame_shows_what_the_blur_hides() {
    let rig = Rig::new();
    let clip = rig.clip("secret.mp4", STRIPES, 3, &[]);
    let whole = |frame: &[u8], (w, h): (usize, usize)| detail(frame, w, (0, 0, w, h));
    assert!(whole(&rig.frames(&clip, (640, 360))[0], (640, 360)) > 150, "the secret is visible");

    let mut req = rig.request(vec![Segment::new(&clip, 0.5, 1.5), Segment::new(&clip, 2.0, 3.0)]);
    req.tracks.clear();
    req.blur = vec![SECRET];
    for (shape, size) in [(FrameShape::Original, (640, 360)), (FrameShape::Vertical, (1080, 1920))] {
        for style in [BlurStyle::Heavy, BlurStyle::Solid] {
            req.frame = shape;
            req.blur[0].style = style;
            rig.export(&req).unwrap();
            let frames = rig.frames(&req.output_path, size);
            assert_eq!(frames.len(), 60);
            for (i, frame) in frames.iter().enumerate() {
                match style {
                    // Any stripe left anywhere would be a big step.
                    BlurStyle::Heavy => {
                        let step = whole(frame, size);
                        assert!(step < 45, "{shape:?} frame {i}: step of {step}");
                    }
                    // The secret is the only blue thing in the picture, background copy included.
                    BlurStyle::Solid => {
                        let blue = &frame[size.0 * size.1..size.0 * size.1 * 5 / 4];
                        let most = blue.iter().max().unwrap();
                        assert!(*most < 140, "{shape:?} frame {i}: blue of {most}");
                    }
                }
            }
            if style == BlurStyle::Solid {
                // The box is where it should be: its middle is black, just outside is grey.
                let (mid, out) = match shape {
                    FrameShape::Original => ((240, 224), (150, 224)),
                    // The picture is 1080x608, 656 down.
                    FrameShape::Vertical => ((405, 656 + 380), (255, 656 + 380)),
                    FrameShape::Cropped(_) => unreachable!(),
                };
                let at = |(x, y): (usize, usize)| frames[30][y * size.0 + x];
                assert!(at(mid) < 24 && at(out) > 110, "{shape:?}: {} {}", at(mid), at(out));
            }
        }
    }

    // A clip added from elsewhere brings its own hidden boxes with it, whoever asks.
    req.blur.clear();
    req.frame = FrameShape::Original;
    req.segments.truncate(1);
    let edit = EditList { blur: vec![SECRET], ..EditList::default() };
    edit.save(&clip).unwrap();
    rig.export(&req).unwrap();
    for frame in rig.frames(&req.output_path, (640, 360)) {
        assert!(whole(&frame, (640, 360)) < 45);
    }
    let gif = rig.dir.path().join("out.gif");
    animate_last(&rig.paths, &rig.job, &clip, &gif, 2.0, AnimationFormat::Gif).unwrap();
    let frames = rig.frames(&gif, (640, 360));
    assert_eq!(frames.len(), 30);
    for frame in frames {
        // GIF's few colours need some dithering.
        assert!(whole(&frame, (640, 360)) < 70);
    }
    std::fs::write(EditList::path_for(&clip), "not json").unwrap();
    assert!(rig.export(&req).is_err(), "an unreadable edit might hide something");
}

#[test]
fn animations_are_small_and_capped() {
    let rig = Rig::new();
    let clip = rig.clip("c.mp4", "testsrc2=s=1280x720:r=60", 18, &[GAME]);
    for format in [AnimationFormat::Gif, AnimationFormat::Webp] {
        let out = rig.dir.path().join("anim").with_extension(format.extension());
        render_animation(&rig.paths, &rig.job, &clip, &out, 1.0, 60.0, format).unwrap();
        assert!(std::fs::metadata(&out).unwrap().len() > 10_000);
        if format == AnimationFormat::Gif {
            let probe = probe_media(&rig.paths, &out).unwrap();
            assert_eq!((probe.width, probe.height), (854, 480));
            assert!((probe.duration_secs - 15.0).abs() < 0.2, "{}", probe.duration_secs);
        }
    }
}

#[test]
fn a_thumbnail_shows_the_chosen_moment_and_never_a_hidden_part() {
    use metal_ffmpeg::thumbnail::{drop_stale_thumbnail, generate_thumbnail, ThumbnailError};
    let rig = Rig::new();
    let clip = rig.clip("a.mp4", &format!("color=s=640x360:r=30,{COUNTER}"), 1, &[]);
    let jpg = rig.dir.path().join("a.mp4.thumb.jpg");
    let make = || generate_thumbnail(&rig.paths, &rig.job, &clip, &jpg, 0.1);
    // The number of the frame in the picture, and how bright the middle of its left half is.
    let look = || {
        let raw = rig.ffmpeg(&["-i", jpg.to_str().unwrap(), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
        assert_eq!(raw.len(), 640 * 360 * 3);
        let at = |x: usize| f32::from(raw[(180 * 640 + x) * 3]);
        ((at(480) * 219.0 / 255.0 / 4.0).round() as u32, at(160))
    };
    make().unwrap();
    assert_eq!(look().0, 3, "the usual moment");

    let mut edit = EditList { thumbnail_at: Some(0.7), ..EditList::default() };
    edit.save(&clip).unwrap();
    make().unwrap();
    let (frame, left) = look();
    assert_eq!(frame, 21, "the chosen one");
    assert!(left > 60.0);

    // Hiding something makes it out of date, however new it is.
    std::fs::File::options().write(true).open(&jpg).unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
    edit.blur = vec![BlurBox::new(0.0, 0.0, 0.5, 1.0, BlurStyle::Solid)];
    edit.save(&clip).unwrap();
    assert!(drop_stale_thumbnail(&clip, &jpg) && !jpg.exists());
    make().unwrap();
    let (frame, left) = look();
    assert_eq!(frame, 21, "still the chosen one");
    assert!(left < 8.0, "not covered: {left}");
    assert!(!drop_stale_thumbnail(&clip, &jpg), "it would be made again on every scan");

    // Past the last picture, the end is close enough.
    edit.thumbnail_at = Some(1.0);
    edit.save(&clip).unwrap();
    make().unwrap();
    assert!(look().0 >= 14);

    std::fs::write(EditList::path_for(&clip), "{").unwrap();
    assert!(matches!(make(), Err(ThumbnailError::Edit(_))));
    assert!(!jpg.exists(), "nobody knows what it should hide");
}

fn muting(kind: TrackKind) -> EditList {
    let volumes = vec![TrackVolume::new(kind, 1.0, true)];
    EditList { volumes, ..EditList::default() }
}

/// Every track beeps at its own pitch, so whatever gets through can be told apart. The mix has its
/// own too: it must never be used in place of the tracks.
const MIX: (&str, u32, f32) = ("Full Mix", 7000, 0.25);

#[test]
fn what_a_joined_clip_mutes_is_silent_in_every_kind_of_export() {
    let rig = Rig::new();
    let picture = "testsrc2=s=160x90:r=10";
    let main = rig.clip("main.mp4", picture, 2, &[MIX, GAME, MIC]);
    let joined = rig.clip("joined.mp4", picture, 2, &[MIX, GAME, MIC]);
    let mut req = rig.request(vec![Segment::new(&main, 0.0, 2.0), Segment::new(&joined, 0.0, 2.0)]);
    rig.export(&req).unwrap();
    assert_near(&rig.beeps(&req.output_path, 4000), &[0.5, 1.5, 2.5, 3.5]);

    muting(TrackKind::Mic).save(&joined).unwrap();
    for target in [ExportTarget::Original, ExportTarget::CustomMb(5)] {
        req.target = target;
        rig.export(&req).unwrap();
        assert_near(&rig.beeps(&req.output_path, 4000), &[0.5, 1.5]);
        assert_eq!(rig.beeps(&req.output_path, 1000).len(), 4);
        assert_near(&rig.beeps(&req.output_path, 7000), &[]);
    }

    // Only the joined clip is left, so its picture is copied and not encoded.
    req.target = ExportTarget::Original;
    req.segments.remove(0);
    let (game, mic) = (req.tracks[0], req.tracks[1]);
    for (tracks, game_beeps) in [(vec![game, mic], 2), (vec![game], 2), (vec![mic], 0), (vec![], 0)] {
        req.tracks = tracks;
        rig.export(&req).unwrap();
        assert_eq!(rig.beeps_if_any(&req.output_path, 1000), game_beeps, "{:?}", req.tracks);
        assert_eq!(rig.beeps_if_any(&req.output_path, 4000), 0, "{:?}", req.tracks);
        assert_eq!(rig.beeps_if_any(&req.output_path, 7000), 0, "{:?}", req.tracks);
    }
}

#[test]
fn a_clip_with_only_one_track_can_be_muted_whatever_the_file_calls_it() {
    let rig = Rig::new();
    let picture = "testsrc2=s=160x90:r=10";
    let main = rig.clip("main.mp4", picture, 2, &[GAME]);
    let mix = rig.clip("mix.mp4", picture, 2, &[MIX]);
    // An export that kept its track's old name, though the app lists it as a mix.
    let export = rig.clip("export.mp4", picture, 2, &[("Game Audio", 7000, 0.25)]);
    let listed = ClipMetadata {
        file_path: export.clone(),
        tracks: vec![AudioTrack::new(TrackKind::Mix, 0)],
        ..ClipMetadata::default()
    };
    FsLibraryStore::new(rig.dir.path().into()).save_sidecar(&listed).unwrap();
    for joined in [mix, export] {
        let parts = vec![Segment::new(&main, 0.0, 2.0), Segment::new(&joined, 0.0, 2.0)];
        let mut req = rig.request(parts);
        req.tracks = vec![AudioTrack::new(TrackKind::Game, 0), AudioTrack::new(TrackKind::Mix, 0)];
        rig.export(&req).unwrap();
        assert_near(&rig.beeps(&req.output_path, 7000), &[2.25, 3.25]);

        // Muted in this edit, then in its own.
        req.tracks[1].muted = true;
        rig.export(&req).unwrap();
        assert_near(&rig.beeps(&req.output_path, 7000), &[]);
        req.tracks[1].muted = false;
        muting(TrackKind::Mix).save(&joined).unwrap();
        rig.export(&req).unwrap();
        assert_near(&rig.beeps(&req.output_path, 7000), &[]);
        assert_eq!(rig.beeps(&req.output_path, 1000).len(), 2);
        req.segments.remove(0);
        rig.export(&req).unwrap();
        assert_eq!(rig.beeps_if_any(&req.output_path, 7000), 0);
    }
}

#[test]
fn what_is_hidden_for_a_while_is_hidden_then_and_nowhere_else() {
    let rig = Rig::new();
    let clip = rig.clip("secret.mp4", STRIPES, 4, &[]);
    let timed = BlurBox { during: Some((1.0, 2.0)), phone: true, ..SECRET };
    // Out of order, so the times must go by the clip and not by the export.
    let mut req = rig.request(vec![Segment::new(&clip, 1.5, 3.0), Segment::new(&clip, 0.5, 1.5)]);
    req.tracks.clear();
    req.blur = vec![timed];
    let seen = |req: &ExportRequest| -> Vec<bool> {
        rig.export(req).unwrap();
        let frames = rig.frames(&req.output_path, (640, 360));
        frames.iter().map(|f| detail(f, 640, (170, 190, 310, 260)) > 45).collect()
    };
    // Whose times they are isn't known: hidden all the time.
    assert!(seen(&req).iter().all(|seen| !seen));

    EditList { blur: vec![timed], ..EditList::default() }.save(&clip).unwrap();
    for style in [BlurStyle::Heavy, BlurStyle::Solid] {
        let timed = BlurBox { style, ..timed };
        EditList { blur: vec![timed], ..EditList::default() }.save(&clip).unwrap();
        req.blur = vec![timed];
        let seen = seen(&req);
        assert_eq!(seen.len(), 75);
        for (i, seen) in seen.iter().enumerate() {
            let at = if i < 45 { 1.5 + i as f64 / 30.0 } else { 0.5 + (i - 45) as f64 / 30.0 };
            if (1.0..=2.0).contains(&at) {
                assert!(!seen, "{style:?}: shown at {at}");
            } else if !(0.9..=2.1).contains(&at) {
                assert!(seen, "{style:?}: still hidden at {at}");
            }
        }
    }

    // Another clip in the same export has nothing to do with it.
    let other = rig.clip("other.mp4", STRIPES, 3, &[]);
    req.segments = vec![Segment::new(&clip, 1.0, 2.0), Segment::new(&other, 1.0, 2.0)];
    let seen = seen(&req);
    assert!(seen[..30].iter().all(|s| !s) && seen[33..].iter().all(|s| *s), "{seen:?}");
}

#[test]
fn a_cropped_export_has_only_that_part() {
    let rig = Rig::new();
    let clip = rig.clip("halves.mp4", "color=s=640x360:r=30,format=yuv420p,geq=lum='if(lt(X,320),40,200)':cb=128:cr=128", 1, &[]);
    let mut req = rig.request(vec![Segment::new(&clip, 0.0, 1.0)]);
    req.tracks.clear();
    for (shape, at, size, lit) in [
        (CropShape::Tall, 0.0, (202, 360), false),
        (CropShape::Tall, 1.0, (202, 360), true),
        (CropShape::Square, 1.0, (360, 360), true),
    ] {
        req.frame = FrameShape::Cropped(Crop { shape, at });
        rig.export(&req).unwrap();
        let out = probe_media(&rig.paths, &req.output_path).unwrap();
        assert_eq!((out.width, out.height), (size.0 as u32, size.1 as u32));
        let frame = &rig.frames(&req.output_path, size)[10];
        let right = frame[180 * size.0 + size.0 - 10];
        assert_eq!(right > 120, lit, "{shape:?} {at}: {right}");
    }
}
