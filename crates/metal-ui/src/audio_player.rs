use metal_core::models::AudioMix;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// Bounded 4-channel f32le PCM ring buffer (< 1.5 MB) with lock-free live gain/mute
/// and peak level meters for Game (ch 0..1) and Mic (ch 2..3).
pub struct DualTrackMixer {
    // 4 floats per frame (16 bytes). 65,536 frames = 1,048,576 bytes (~1.0 MB < 1.5 MB).
    ring: Mutex<VecDeque<[f32; 4]>>,
    max_frames: usize,
    game_gain_bits: AtomicU32,
    mic_gain_bits: AtomicU32,
    game_muted: AtomicBool,
    mic_muted: AtomicBool,
    game_peak_bits: AtomicU32,
    mic_peak_bits: AtomicU32,
}

impl DualTrackMixer {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            ring: Mutex::new(VecDeque::with_capacity(65_536)),
            max_frames: 65_536,
            game_gain_bits: AtomicU32::new(1.0_f32.to_bits()),
            mic_gain_bits: AtomicU32::new(1.0_f32.to_bits()),
            game_muted: AtomicBool::new(false),
            mic_muted: AtomicBool::new(false),
            game_peak_bits: AtomicU32::new(0.0_f32.to_bits()),
            mic_peak_bits: AtomicU32::new(0.0_f32.to_bits()),
        })
    }

    pub fn set_mix(&self, mix: AudioMix) {
        self.game_gain_bits
            .store(mix.game_gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        self.mic_gain_bits
            .store(mix.mic_gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        self.game_muted.store(mix.game_muted, Ordering::Relaxed);
        self.mic_muted.store(mix.mic_muted, Ordering::Relaxed);
    }

    pub fn push_interleaved_4ch(&self, frames: &[[f32; 4]]) {
        let mut guard = self.ring.lock().unwrap();
        for &f in frames {
            if guard.len() >= self.max_frames {
                guard.pop_front();
            }
            guard.push_back(f);
        }
    }

    /// Mixes next stereo output buffer (`out` has L, R interleaved) using live atomic gains/mutes.
    pub fn render_stereo(&self, out: &mut [f32]) {
        let g_gain = if self.game_muted.load(Ordering::Relaxed) {
            0.0
        } else {
            f32::from_bits(self.game_gain_bits.load(Ordering::Relaxed))
        };
        let m_gain = if self.mic_muted.load(Ordering::Relaxed) {
            0.0
        } else {
            f32::from_bits(self.mic_gain_bits.load(Ordering::Relaxed))
        };

        let mut g_peak = 0.0_f32;
        let mut m_peak = 0.0_f32;
        let mut guard = self.ring.lock().unwrap();

        for lr in out.chunks_exact_mut(2) {
            if let Some([gl, gr, ml, mr]) = guard.pop_front() {
                let gls = gl * g_gain;
                let grs = gr * g_gain;
                let mls = ml * m_gain;
                let mrs = mr * m_gain;
                g_peak = g_peak.max(gls.abs()).max(grs.abs());
                m_peak = m_peak.max(mls.abs()).max(mrs.abs());
                lr[0] = (gls + mls).clamp(-1.0, 1.0);
                lr[1] = (grs + mrs).clamp(-1.0, 1.0);
            } else {
                lr[0] = 0.0;
                lr[1] = 0.0;
            }
        }

        self.game_peak_bits
            .store(g_peak.min(1.0).to_bits(), Ordering::Relaxed);
        self.mic_peak_bits
            .store(m_peak.min(1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn game_peak(&self) -> f32 {
        f32::from_bits(self.game_peak_bits.load(Ordering::Relaxed))
    }

    pub fn mic_peak(&self) -> f32 {
        f32::from_bits(self.mic_peak_bits.load(Ordering::Relaxed))
    }

    pub fn buffered_frames(&self) -> usize {
        self.ring.lock().unwrap().len()
    }
}
