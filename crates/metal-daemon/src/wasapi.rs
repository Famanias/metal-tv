use metal_core::traits::AudioBackend;
use std::time::Duration;

/// Silent/paced 48 kHz stereo f32 PCM backend used as a safe fallback
/// when no WASAPI endpoint is active or in headless environments.
pub struct PacedSilenceAudio {
    sample_rate: u32,
    channels: u16,
    chunk_frames: usize,
}

impl PacedSilenceAudio {
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        Self {
            sample_rate,
            channels,
            chunk_frames: (sample_rate / 50) as usize, // 20ms chunks
        }
    }
}

impl AudioBackend for PacedSilenceAudio {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn read_samples_f32(&mut self, out: &mut Vec<f32>) -> usize {
        std::thread::sleep(Duration::from_millis(20));
        let count = self.chunk_frames * self.channels as usize;
        out.clear();
        out.resize(count, 0.0);
        count
    }
}
