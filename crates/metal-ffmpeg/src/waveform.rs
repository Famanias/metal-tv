//! Loudness of each audio track over time, for drawing on the timeline.

use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
use metal_core::models::{AudioTrack, TrackKind};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

pub const PEAKS_PER_SEC: usize = 20;
const SAMPLE_RATE: usize = 16_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Waveform {
    pub kinds: Vec<TrackKind>,
    /// Loudest sample in each slice of time, 0 to 255: one per track, then the next slice.
    pub peaks: Vec<u8>,
}

impl Waveform {
    pub fn empty(tracks: &[AudioTrack]) -> Self {
        Self {
            kinds: tracks.iter().map(|t| t.kind).collect(),
            peaks: Vec::new(),
        }
    }

    /// Loudest point of one track between two moments, 0 to 1. `None` where nothing was scanned.
    pub fn peak(&self, kind: TrackKind, from: f64, to: f64) -> Option<f32> {
        let track = self.kinds.iter().position(|k| *k == kind)?;
        let slices = self.peaks.len() / self.kinds.len();
        let first = (from.max(0.0) * PEAKS_PER_SEC as f64) as usize;
        let last = ((to * PEAKS_PER_SEC as f64).ceil() as usize).max(first + 1).min(slices);
        let peak = (first..last).map(|i| self.peaks[i * self.kinds.len() + track]).max()?;
        Some(f32::from(peak) / 255.0)
    }

    /// Reads a saved waveform, if it was made from a video of this size with these tracks.
    pub fn load(path: &Path, video_bytes: u64, tracks: &[AudioTrack]) -> Option<Self> {
        let raw = std::fs::read(path).ok()?;
        let empty = Self::empty(tracks);
        let peaks = raw.strip_prefix(empty.header(video_bytes).as_bytes())?.to_vec();
        Some(Self { peaks, ..empty })
    }

    pub fn save(&self, path: &Path, video_bytes: u64) -> std::io::Result<()> {
        let mut raw = self.header(video_bytes).into_bytes();
        raw.extend_from_slice(&self.peaks);
        std::fs::write(path, raw)
    }

    fn header(&self, video_bytes: u64) -> String {
        format!("peaks1 {video_bytes} {PEAKS_PER_SEC} {:?}\n", self.kinds)
    }
}

/// Scans a video's sound, handing over peaks as they're found, so a long one can be drawn while
/// it's still being read. `on_peaks` returns false to stop.
pub fn scan_waveform(
    paths: &FfmpegPaths,
    job: &JobObject,
    media: &Path,
    tracks: &[AudioTrack],
    mut on_peaks: impl FnMut(&[u8]) -> bool,
) -> Result<(), JobError> {
    let count = tracks.len();
    if count == 0 {
        return Ok(());
    }
    let (mut filter, mut merged) = (String::new(), String::new());
    for (i, track) in tracks.iter().enumerate() {
        filter += &format!(
            "[0:a:{}]aresample={SAMPLE_RATE}:async=1:first_pts=0,\
             aformat=sample_fmts=s16:channel_layouts=mono[t{i}];",
            track.stream
        );
        merged += &format!("[t{i}]");
    }
    filter += &match count {
        1 => format!("{merged}anull[a]"),
        _ => format!("{merged}amerge=inputs={count}[a]"),
    };
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-vn", "-i"])
        .arg(media)
        .args(["-filter_complex", &filter, "-map", "[a]", "-f", "s16le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = job.spawn_hidden(&mut cmd)?;
    let Some(mut stdout) = child.stdout.take() else {
        return Ok(());
    };
    let mut slice = vec![0u8; SAMPLE_RATE / PEAKS_PER_SEC * count * 2];
    let mut peaks = vec![0u8; count];
    while stdout.read_exact(&mut slice).is_ok() {
        peaks.fill(0);
        for (i, sample) in slice.chunks_exact(2).enumerate() {
            let loud = i16::from_le_bytes([sample[0], sample[1]]).unsigned_abs();
            let peak = &mut peaks[i % count];
            *peak = (*peak).max((loud >> 7).min(255) as u8);
        }
        if !on_peaks(&peaks) {
            let _ = child.kill();
            break;
        }
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(std::io::Error::other("the sound couldn't be read").into());
    }
    Ok(())
}
