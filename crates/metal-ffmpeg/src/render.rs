//! The one place that builds FFmpeg filters for a finished picture. Exports, GIF/WebP and the
//! preview all come from here, so what's shown is what gets exported.

use crate::discovery::FfmpegPaths;
use crate::export::ExportError;
use crate::probe::{probe_media, MediaProbe};
use metal_core::edit::{BlurBox, BlurStyle, Crop, EditList, FrameShape, Segment};
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, TrackKind};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const SAMPLE_RATE: u32 = 48_000;

/// Seeks land this much early, so rounding can never skip the frame a part starts on. It's far
/// less than one frame, so the frame before is still left out.
const SEEK_LEAD_SECS: f64 = 0.001;

/// Each part opens its source again, so this bounds memory.
pub const MAX_SEGMENTS: usize = 100;

pub type Size = (u32, u32);

/// Arguments that read one part of a video, starting exactly on its first frame.
pub fn seek_args(source: &Path, start: f64, duration: Option<f64>) -> Vec<String> {
    let mut args = vec!["-ss".into(), format!("{:.6}", (start - SEEK_LEAD_SECS).max(0.0))];
    if let Some(duration) = duration {
        args.extend(["-t".into(), format!("{:.6}", duration + 0.1)]);
    }
    args.extend(["-i".into(), source.to_string_lossy().into_owned()]);
    args
}

/// Largest even size with the shape of `src` that fits inside `room`.
pub fn fit(src: Size, room: Size) -> Size {
    let (sw, sh) = (f64::from(src.0.max(1)), f64::from(src.1.max(1)));
    let scale = (f64::from(room.0) / sw).min(f64::from(room.1) / sh);
    let even = |v: f64, max: u32| (((v / 2.0).round() as u32) * 2).clamp(2, (max & !1).max(2));
    (even(sw * scale, room.0), even(sh * scale, room.1))
}

/// Which moment of its source a stream starts at, and how fast it goes.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    pub start: f64,
    pub speed: f64,
}

/// How one source's picture becomes the output picture.
#[derive(Debug, Clone, Copy)]
pub struct Picture<'a> {
    /// The source's own size.
    pub src: Size,
    pub boxes: &'a [BlurBox],
    pub frame: FrameShape,
    /// Output size; both numbers even.
    pub out: Size,
    pub fps: u32,
}

impl Picture<'_> {
    /// Filters turning stream `input` into `[output]`. Boxes are hidden first, on the source's own
    /// picture, so every copy made from it afterwards has them hidden too. Without a `clock`, what's
    /// hidden for some time only is hidden all the time.
    pub fn filters(&self, input: &str, output: &str, clock: Option<Clock>) -> String {
        let (sw, sh) = (self.src.0.max(16) & !1, self.src.1.max(16) & !1);
        // The size is forced so a box lands in the right place whatever the decoder delivers.
        let mut g = format!(
            "[{input}]fps={}:start_time=0,scale={sw}:{sh},setsar=1,format=yuv420p[{output}p0]",
            self.fps
        );
        let mut n = 0;
        for b in self.boxes {
            let Some((x, y, w, h)) = box_pixels(b, (sw, sh)) else {
                continue;
            };
            let (from, to) = (format!("{output}p{n}"), format!("{output}p{}", n + 1));
            n += 1;
            let during = match (b.during, clock) {
                (Some((start, end)), Some(clock)) => {
                    // A frame more on both sides: rather too long than a frame too short.
                    let spare = 1.0 / f64::from(self.fps.max(1)) + 0.02;
                    let at = |secs: f64| (secs - clock.start) / clock.speed;
                    format!(":enable='between(t,{:.4},{:.4})'", at(start) - spare, at(end) + spare)
                }
                _ => String::new(),
            };
            g += &match b.style {
                BlurStyle::Solid => {
                    format!(";[{from}]drawbox={x}:{y}:{w}:{h}:color=black:t=fill{during}[{to}]")
                }
                BlurStyle::Heavy => {
                    // Averaging into large cells first throws the detail away, so there's nothing
                    // for sharpening to bring back. The blur only smooths the cells.
                    let cell = (sh / 27).max(8);
                    let (cw, ch) = ((w / cell).max(2), (h / cell).max(2));
                    let sigma = f64::from(cell) * 0.4;
                    format!(
                        ";[{from}]split[{to}a][{to}b];[{to}b]crop={w}:{h}:{x}:{y},\
                         scale={cw}:{ch}:flags=area,scale={w}:{h}:flags=bicubic,\
                         gblur=sigma={sigma:.1}[{to}c];[{to}a][{to}c]overlay={x}:{y}{during}[{to}]"
                    )
                }
            };
        }

        let (w, h) = self.out;
        // What's left of the picture after cropping.
        let (cx, cy, cw, ch) = match self.frame {
            FrameShape::Cropped(crop) => crop_pixels(crop, (sw, sh)),
            _ => (0, 0, sw, sh),
        };
        let (fw, fh) = fit((cw, ch), self.out);
        let from = format!("{output}p{n}");
        g += &match self.frame {
            FrameShape::Original if (sw, sh) == (w, h) => format!(";[{from}]null[{output}]"),
            FrameShape::Original => format!(
                ";[{from}]scale={fw}:{fh},pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1[{output}]"
            ),
            FrameShape::Cropped(_) => format!(
                ";[{from}]crop={cw}:{ch}:{cx}:{cy},scale={fw}:{fh},pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1[{output}]"
            ),
            FrameShape::Vertical => {
                // Blurring a quarter-size copy looks the same and is several times faster.
                let (bw, bh) = ((w / 8 * 2).max(2), (h / 8 * 2).max(2));
                let sigma = (f64::from(bw) / 27.0).max(1.0);
                format!(
                    ";[{from}]split[{output}b][{output}f];\
                     [{output}b]scale={bw}:{bh}:force_original_aspect_ratio=increase,crop={bw}:{bh},\
                     gblur=sigma={sigma:.1},scale={w}:{h}[{output}g];\
                     [{output}f]scale={fw}:{fh}[{output}s];\
                     [{output}g][{output}s]overlay=(W-w)/2:(H-h)/2,setsar=1[{output}]"
                )
            }
        };
        g
    }
}

/// Left, top, width and height of what a crop keeps, all even.
fn crop_pixels(crop: Crop, (w, h): Size) -> (u32, u32, u32, u32) {
    let (x, y, cw, ch) = crop.area((w, h));
    let even = |part: f32, all: u32| ((f64::from(part) * f64::from(all) / 2.0).round() as u32 * 2).min(all & !1);
    let (cw, ch) = (even(cw, w).max(2), even(ch, h).max(2));
    (even(x, w).min(w - cw), even(y, h).min(h - ch), cw, ch)
}

/// Size of the picture that `crop` leaves of one of `size`.
pub fn cropped_size(crop: Crop, size: Size) -> Size {
    let (_, _, w, h) = crop_pixels(crop, (size.0.max(16) & !1, size.1.max(16) & !1));
    (w, h)
}

/// A box in whole pixels, grown to even edges because colour is stored for 2x2 blocks.
fn box_pixels(b: &BlurBox, (w, h): Size) -> Option<(u32, u32, u32, u32)> {
    let span = |from: f32, len: f32, max: u32| {
        let at = |f: f32| f64::from(f.clamp(0.0, 1.0)) * f64::from(max) / 2.0;
        let lo = (at(from).floor() as u32 * 2).min(max - 2);
        let hi = (at(from + len).ceil() as u32 * 2).clamp(lo + 2, max);
        (lo, hi - lo)
    };
    if !(b.w > 0.0 && b.h > 0.0) {
        return None;
    }
    let ((x, w), (y, h)) = (span(b.x, b.w, w), span(b.y, b.h, h));
    Some((x, y, w, h))
}

/// Everything known about the videos behind a list of parts.
pub struct Sources {
    probes: HashMap<PathBuf, MediaProbe>,
    /// Boxes for each source: the ones asked for, and the ones its own saved edit hides.
    boxes: HashMap<PathBuf, Vec<BlurBox>>,
    /// The sound each source's own saved edit silences.
    silent: HashMap<PathBuf, Vec<TrackKind>>,
}

impl Sources {
    pub fn load(
        paths: &FfmpegPaths,
        segments: &[Segment],
        blur: &[BlurBox],
        output: &Path,
    ) -> Result<Self, ExportError> {
        if segments.len() > MAX_SEGMENTS {
            return Err(ExportError::TooManyParts);
        }
        let existing = output.canonicalize().ok();
        let (mut probes, mut boxes, mut silent) = (HashMap::new(), HashMap::new(), HashMap::new());
        // The times of a box go by its own clip, which has it in its saved edit. If none has, nobody
        // knows whose they are, and it's hidden everywhere all the time.
        let mut blur = blur.to_vec();
        for b in blur.iter_mut().filter(|b| b.during.is_some()) {
            let saved = |s: &Segment| EditList::load(&s.source).is_ok_and(|edit| edit.blur.contains(b));
            if !segments.iter().any(saved) {
                b.during = None;
            }
        }
        blur.retain(|b| b.during.is_none());
        for segment in segments {
            if segment.duration() <= 0.05 {
                return Err(ExportError::InvalidTrim(segment.start, segment.end));
            }
            if probes.contains_key(&segment.source) {
                continue;
            }
            if existing.is_some() && segment.source.canonicalize().ok() == existing {
                return Err(ExportError::OutputIsSource);
            }
            let edit = EditList::load(&segment.source)?;
            silent.insert(segment.source.clone(), edit.silent());
            let mut hidden = blur.clone();
            for b in edit.blur {
                if !hidden.contains(&b) {
                    hidden.push(b);
                }
            }
            let mut probe = probe_media(paths, &segment.source)?;
            // Edits name tracks as the app lists them. An older export's track can have another
            // name in the file, and muting it must still work.
            let mut listed = FsLibraryStore::listed_tracks(&segment.source);
            if !listed.is_empty() {
                listed.retain(|t| (t.stream as usize) < probe.audio_streams);
                probe.tracks = listed;
            }
            probes.insert(segment.source.clone(), probe);
            boxes.insert(segment.source.clone(), hidden);
        }
        Ok(Self { probes, boxes, silent })
    }

    pub fn is_blurred(&self) -> bool {
        self.boxes.values().any(|b| !b.is_empty())
    }

    pub fn max_fps(&self) -> u32 {
        self.probes.values().map(|p| p.fps).max().unwrap_or(60).clamp(10, 120)
    }

    /// Streams of `source` that `tracks` adjust, matched by kind, with their volumes. What the
    /// source's own edit silences is at 0. Any other stream must stay out of the result.
    pub fn matched(&self, source: &Path, tracks: &[AudioTrack]) -> Vec<(u32, f32)> {
        let (own, silent) = (&self.probes[source].tracks, &self.silent[source]);
        let volume = |t: &AudioTrack| if silent.contains(&t.kind) { 0.0 } else { t.volume() };
        tracks
            .iter()
            .filter_map(|t| Some((own.iter().find(|o| o.kind == t.kind)?.stream, volume(t))))
            .collect()
    }

    /// Highest bitrate among the sources.
    pub fn max_kbps(&self) -> u32 {
        let kbps = |p: &MediaProbe| p.size_bytes as f64 * 0.008 / p.duration_secs.max(0.1);
        self.probes.values().map(kbps).fold(0.0, f64::max) as u32
    }

    /// Output size with its short side at most `max_short`. The first part sets the shape.
    pub fn canvas(&self, segments: &[Segment], frame: FrameShape, max_short: u32) -> Size {
        let (w, h) = match (frame, segments.first().map(|s| &self.probes[&s.source])) {
            (FrameShape::Original, Some(p)) => (p.width & !1, p.height & !1),
            (FrameShape::Cropped(crop), Some(p)) => cropped_size(crop, (p.width, p.height)),
            _ => (1080, 1920),
        };
        let short = w.min(h);
        if short <= max_short {
            return (w, h);
        }
        let scale = f64::from(max_short) / f64::from(short);
        let even = |v: u32| ((f64::from(v) * scale / 2.0).round() as u32) * 2;
        (even(w), even(h))
    }

    /// Input arguments and filters that play `segments` one after another, ending in `[v]` and,
    /// when `tracks` isn't empty, `[a]`. Every part is cut to a whole number of frames and its
    /// sound to exactly the same length, so they can't drift apart however many cuts there are.
    pub fn graph(
        &self,
        segments: &[Segment],
        tracks: &[AudioTrack],
        frame: FrameShape,
        out: Size,
        fps: u32,
    ) -> (Vec<String>, String) {
        let with_sound = !tracks.is_empty();
        let (mut inputs, mut g, mut joined) = (Vec::new(), String::new(), String::new());
        for (i, segment) in segments.iter().enumerate() {
            let probe = &self.probes[&segment.source];
            let start = metal_core::edit::snap_to_frame(segment.start, probe.fps);
            let frames = (segment.duration() * f64::from(fps)).round().max(1.0);
            if segments.len() > 8 {
                // One decoder per part: full threading in each would use gigabytes.
                inputs.extend(["-threads".into(), "2".into()]);
            }
            inputs.extend(seek_args(&segment.source, start, Some(segment.duration())));

            let picture = Picture {
                src: (probe.width, probe.height),
                boxes: &self.boxes[&segment.source],
                frame,
                out,
                fps,
            };
            g += &picture.filters(&format!("{i}:v:0"), &format!("p{i}"), Some(Clock { start, speed: 1.0 }));
            // A source that ends early holds its last frame rather than shortening the part.
            g += &format!(
                ";[p{i}]tpad=stop=-1:stop_mode=clone,trim=end_frame={frames},setpts=PTS-STARTPTS[v{i}];"
            );
            joined += &format!("[v{i}]");
            if with_sound {
                let samples = (frames * f64::from(SAMPLE_RATE) / f64::from(fps)).round();
                g += &sound(i, &self.matched(&segment.source, tracks));
                g += &format!("apad,atrim=end_sample={samples},asetpts=N/SR/TB[a{i}];");
                joined += &format!("[a{i}]");
            }
        }
        let (n, a) = (segments.len(), u8::from(with_sound));
        let sound_out = if with_sound { "[a]" } else { "" };
        g += &format!("{joined}concat=n={n}:v=1:a={a}[v]{sound_out}");
        (inputs, g)
    }
}

/// Mixes one part's streams at their volumes. Without any, the part is silent.
fn sound(i: usize, streams: &[(u32, f32)]) -> String {
    let format = "aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo";
    let heard: Vec<_> = streams.iter().filter(|(_, volume)| *volume > 0.0).collect();
    if heard.is_empty() {
        return format!("anullsrc=r={SAMPLE_RATE}:cl=stereo,{format},");
    }
    let (mut g, mut mixed) = (String::new(), String::new());
    for (k, (stream, volume)) in heard.iter().enumerate() {
        g += &format!(
            "[{i}:a:{stream}]aresample={SAMPLE_RATE}:async=1:first_pts=0,{format},volume={volume:.3}[t{i}_{k}];"
        );
        mixed += &format!("[t{i}_{k}]");
    }
    g + &format!(
        "{mixed}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,",
        heard.len()
    )
}
