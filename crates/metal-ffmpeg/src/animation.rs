//! Short silent GIF and WebP copies, for places that don't play video.

use crate::discovery::FfmpegPaths;
use crate::export::{run_ffmpeg, ExportError};
use crate::job_object::JobObject;
use crate::probe::probe_media;
use crate::render::Sources;
use metal_core::edit::{total_duration, BlurBox, FrameShape, Segment};
use metal_core::models::ExportProgress;
use std::path::Path;

/// Longer ones are cut off here: a GIF takes about 1 MB per second.
pub const MAX_ANIMATION_SECS: f64 = 15.0;
const HEIGHT: u32 = 480;
const FPS: u32 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationFormat {
    Gif,
    Webp,
}

impl AnimationFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Gif => "gif",
            Self::Webp => "webp",
        }
    }
}

/// Makes an animation from part of a video, 480 lines at 15 fps. Anything the video's saved edit
/// hides is hidden here too.
pub fn render_animation(
    paths: &FfmpegPaths,
    job: &JobObject,
    input: &Path,
    output: &Path,
    start: f64,
    duration: f64,
    format: AnimationFormat,
) -> Result<(), ExportError> {
    let segment = Segment::new(input, start, start + duration);
    render_edit_animation(paths, job, &[segment], &[], FrameShape::Original, output, format, &mut |_| true)
}

/// The last `secs` seconds of a video, for a hotkey.
pub fn animate_last(
    paths: &FfmpegPaths,
    job: &JobObject,
    input: &Path,
    output: &Path,
    secs: f64,
    format: AnimationFormat,
) -> Result<(), ExportError> {
    let total = probe_media(paths, input)?.duration_secs;
    let secs = secs.min(MAX_ANIMATION_SECS).min(total);
    render_animation(paths, job, input, output, total - secs, secs, format)
}

/// As [`render_animation`], for the parts of an edit. `on_progress` returns `false` to cancel.
#[allow(clippy::too_many_arguments)]
pub fn render_edit_animation(
    paths: &FfmpegPaths,
    job: &JobObject,
    segments: &[Segment],
    blur: &[BlurBox],
    frame: FrameShape,
    output: &Path,
    format: AnimationFormat,
    on_progress: &mut dyn FnMut(ExportProgress) -> bool,
) -> Result<(), ExportError> {
    let segments = first_secs(segments, MAX_ANIMATION_SECS);
    if segments.is_empty() {
        return Err(ExportError::InvalidTrim(0.0, 0.0));
    }
    let sources = Sources::load(paths, &segments, blur, output)?;
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let (w, h) = sources.canvas(&segments, frame, HEIGHT);
    let (mut args, mut graph) = sources.graph(&segments, &[], frame, (w, h), FPS);
    if format == AnimationFormat::Gif {
        graph += ";[v]split[v1][v2];[v1]palettegen=stats_mode=diff[pal];\
                  [v2][pal]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle[out]";
    } else {
        graph += ";[v]null[out]";
    }
    args.extend(["-filter_complex".into(), graph, "-map".into(), "[out]".into()]);
    if format == AnimationFormat::Webp {
        let webp = ["-c:v", "libwebp_anim", "-q:v", "70", "-compression_level", "4"];
        args.extend(webp.map(String::from));
    }
    args.extend(["-loop".into(), "0".into()]);
    run_ffmpeg(paths, job, &args, output, total_duration(&segments), on_progress)
}

/// Shortens a list of parts to its first `limit` seconds.
fn first_secs(segments: &[Segment], limit: f64) -> Vec<Segment> {
    let mut left = limit;
    let mut kept = Vec::new();
    for segment in segments {
        let mut segment = segment.clone();
        segment.end = segment.end.min(segment.start + left);
        left -= segment.duration();
        if segment.duration() > 0.05 {
            kept.push(segment);
        }
    }
    kept
}
