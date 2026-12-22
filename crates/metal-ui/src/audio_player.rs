use metal_core::models::AudioTrack;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// Game, voice chat and microphone.
pub const MAX_TRACKS: usize = 3;

/// One moment of every track: left and right of the first, then of the second, and so on.
pub type Frame = [f32; MAX_TRACKS * 2];

/// Bounded PCM ring buffer with live per-track volume and peak level meters. Tracks are numbered
/// by their position in the clip's list.
#[derive(Default)]
pub struct TrackMixer {
    ring: Mutex<VecDeque<Frame>>,
    volumes: [AtomicU32; MAX_TRACKS],
    peaks: [AtomicU32; MAX_TRACKS],
}

/// About 1.4 seconds.
const MAX_FRAMES: usize = 65_536;

impl TrackMixer {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    pub fn set_tracks(&self, tracks: &[AudioTrack]) {
        for (slot, track) in self.volumes.iter().zip(tracks) {
            slot.store(track.volume().to_bits(), Ordering::Relaxed);
        }
    }

    pub fn push(&self, frames: &[Frame]) {
        let mut guard = self.ring.lock().unwrap();
        guard.extend(frames);
        let extra = guard.len().saturating_sub(MAX_FRAMES);
        guard.drain(..extra);
    }

    /// Mixes the next stereo output buffer (L, R interleaved).
    pub fn render_stereo(&self, out: &mut [f32]) {
        let volumes: [f32; MAX_TRACKS] =
            std::array::from_fn(|i| f32::from_bits(self.volumes[i].load(Ordering::Relaxed)));
        let mut peaks = [0.0_f32; MAX_TRACKS];
        let mut guard = self.ring.lock().unwrap();
        for lr in out.chunks_exact_mut(2) {
            let frame = guard.pop_front().unwrap_or_default();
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

    pub fn buffered_frames(&self) -> usize {
        self.ring.lock().unwrap().len()
    }
}
