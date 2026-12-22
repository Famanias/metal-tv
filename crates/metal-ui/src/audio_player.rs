use metal_core::models::AudioTrack;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// The full mix, game, voice chat and microphone. No clip has them all, but an edit can.
pub const MAX_TRACKS: usize = 4;

/// One moment of every track: left and right of the first, then of the second, and so on.
pub type Frame = [f32; MAX_TRACKS * 2];

pub const SAMPLE_RATE: u32 = 48_000;

#[derive(Default)]
struct Ring {
    frames: VecDeque<Frame>,
    /// Goes up with every restart, so a feeder that hasn't stopped yet can't add old sound.
    run: u64,
    /// Frames played since the restart. This is the clock the picture follows.
    played: u64,
    held: bool,
}

/// Bounded PCM ring buffer with live per-track volume and peak level meters. Tracks are numbered
/// by their position in the clip's list.
#[derive(Default)]
pub struct TrackMixer {
    ring: Mutex<Ring>,
    volumes: [AtomicU32; MAX_TRACKS],
    peaks: [AtomicU32; MAX_TRACKS],
    /// The sound device went away; playback needs a new one.
    pub device_lost: AtomicBool,
    /// Plays to nowhere, so tests and screenshots make no sound.
    pub quiet: AtomicBool,
}

impl TrackMixer {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    pub fn set_tracks(&self, tracks: &[AudioTrack]) {
        for (slot, track) in self.volumes.iter().zip(tracks) {
            slot.store(track.volume().to_bits(), Ordering::Relaxed);
        }
    }

    /// Drops what's buffered and holds the clock at zero until [`Self::release`]. Returns the
    /// number of the new run.
    pub fn restart(&self) -> u64 {
        let mut ring = self.ring.lock().unwrap();
        *ring = Ring {
            run: ring.run + 1,
            held: true,
            ..Ring::default()
        };
        ring.run
    }

    pub fn release(&self, run: u64) {
        let mut ring = self.ring.lock().unwrap();
        if ring.run == run {
            ring.held = false;
        }
    }

    /// Adds sound to a run. Returns the number of frames waiting, or `None` if the run is over.
    pub fn push(&self, run: u64, frames: &[Frame]) -> Option<usize> {
        let mut ring = self.ring.lock().unwrap();
        if ring.run != run {
            return None;
        }
        ring.frames.extend(frames);
        Some(ring.frames.len())
    }

    /// Seconds of sound played since the last restart. Stands still whenever the sound does.
    pub fn clock(&self) -> f64 {
        self.ring.lock().unwrap().played as f64 / f64::from(SAMPLE_RATE)
    }

    /// Mixes the next stereo output buffer (L, R interleaved).
    pub fn render_stereo(&self, out: &mut [f32]) {
        let volumes: [f32; MAX_TRACKS] =
            std::array::from_fn(|i| f32::from_bits(self.volumes[i].load(Ordering::Relaxed)));
        let mut peaks = [0.0_f32; MAX_TRACKS];
        let mut ring = self.ring.lock().unwrap();
        for lr in out.chunks_exact_mut(2) {
            let next = if ring.held { None } else { ring.frames.pop_front() };
            ring.played += u64::from(next.is_some());
            let frame = next.unwrap_or_default();
            let (mut left, mut right) = (0.0, 0.0);
            for (i, track) in frame.chunks_exact(2).enumerate() {
                let (l, r) = (track[0] * volumes[i], track[1] * volumes[i]);
                peaks[i] = peaks[i].max(l.abs()).max(r.abs());
                left += l;
                right += r;
            }
            lr[0] = left.clamp(-1.0, 1.0);
            lr[1] = right.clamp(-1.0, 1.0);
        }
        for (slot, peak) in self.peaks.iter().zip(peaks) {
            slot.store(peak.min(1.0).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn peak(&self, track: usize) -> f32 {
        self.peaks
            .get(track)
            .map_or(0.0, |p| f32::from_bits(p.load(Ordering::Relaxed)))
    }
}
