use crate::voice_clip::VoiceClip;
use metal_core::config::AppConfig;
use metal_core::hotkeys::parse_talk_key;
use metal_core::traits::AudioBackend;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

const OFF: i32 = i32::MIN;
/// Quietest level reported; also what silence counts as.
const FLOOR_DB: i32 = -100;

fn is_held(key: i32) -> bool {
    // Only looks at the key, so Discord and the game still get it.
    key != 0 && unsafe { GetAsyncKeyState(key) } < 0
}

/// Microphone settings and state shared by every running capture, so changing a setting doesn't
/// restart the replay buffer.
pub struct MicControl {
    /// `OFF`, or the noise gate's threshold.
    gate_db: AtomicI32,
    /// `OFF`, or the push-to-talk key. 0 is a key that couldn't be read, and never counts as held.
    talk_key: AtomicI32,
    live: AtomicBool,
    level_db: AtomicI32,
}

impl MicControl {
    pub fn new(config: &AppConfig) -> Arc<Self> {
        let control = Self {
            gate_db: AtomicI32::new(OFF),
            talk_key: AtomicI32::new(OFF),
            live: AtomicBool::new(false),
            level_db: AtomicI32::new(FLOOR_DB),
        };
        control.configure(config);
        Arc::new(control)
    }

    pub fn configure(&self, config: &AppConfig) {
        let gate = if config.noise_gate { config.noise_gate_db } else { OFF };
        self.gate_db.store(gate, Ordering::Relaxed);
        let key = if config.push_to_talk {
            parse_talk_key(&config.push_to_talk_key).unwrap_or(0) as i32
        } else {
            OFF
        };
        if key == 0 {
            tracing::warn!("Push-to-talk has no usable key, so the microphone stays silent");
        }
        self.talk_key.store(key, Ordering::Relaxed);
    }

    /// Sound is getting through right now.
    pub fn is_live(&self) -> bool {
        self.live.load(Ordering::Relaxed)
    }

    /// Recent peak before the gate.
    pub fn level_db(&self) -> i32 {
        self.level_db.load(Ordering::Relaxed)
    }
}

/// Silences the microphone while it's below a threshold or its key isn't held, fading in and out
/// so the edges don't click.
pub struct MicGate {
    gain: f32,
    loud_left: u32,
    talk_left: u32,
    hold: u32,
    talk_release: u32,
    attack: f32,
    release: f32,
}

impl MicGate {
    pub fn new(rate: u32) -> Self {
        let frames = |ms: u32| rate * ms / 1000;
        Self {
            gain: 0.0,
            loud_left: 0,
            talk_left: 0,
            hold: frames(250),
            talk_release: frames(200),
            attack: 1.0 / frames(5) as f32,
            release: 1.0 / frames(100) as f32,
        }
    }

    /// `threshold` is an amplitude; `held` is the push-to-talk key. `None` means not in use.
    /// Returns whether sound was getting through at the end.
    pub fn process(
        &mut self,
        samples: &mut [f32],
        channels: usize,
        threshold: Option<f32>,
        held: Option<bool>,
    ) -> bool {
        let mut open = true;
        for frame in samples.chunks_exact_mut(channels) {
            self.loud_left = match threshold {
                Some(t) if frame.iter().all(|s| s.abs() < t) => self.loud_left.saturating_sub(1),
                _ => self.hold,
            };
            self.talk_left = match held {
                Some(false) => self.talk_left.saturating_sub(1),
                _ => self.talk_release,
            };
            open = self.loud_left > 0 && self.talk_left > 0;
            self.gain = if open {
                (self.gain + self.attack).min(1.0)
            } else {
                (self.gain - self.release).max(0.0)
            };
            for s in frame {
                *s *= self.gain;
            }
        }
        open
    }
}

/// A microphone with the noise gate and push-to-talk applied.
pub struct GatedMic<B> {
    inner: B,
    gate: MicGate,
    /// Applies push-to-talk (without the noise gate) to the voice command feed so a strict noise
    /// gate never chops the quiet start of "Metal, clip that".
    voice_ptt: MicGate,
    control: Arc<MicControl>,
    voice: Option<Arc<VoiceClip>>,
    /// The voice command is only listened for while this is set.
    listening: Arc<AtomicBool>,
}

impl<B: AudioBackend> GatedMic<B> {
    /// `voice` listens for the voice command in what gets through.
    pub fn new(inner: B, control: Arc<MicControl>, voice: Option<Arc<VoiceClip>>) -> Self {
        let rate = inner.sample_rate();
        Self {
            gate: MicGate::new(rate),
            voice_ptt: MicGate::new(rate),
            inner,
            control,
            voice,
            listening: Arc::new(AtomicBool::new(true)),
        }
    }

    pub fn listening_while(mut self, listening: Arc<AtomicBool>) -> Self {
        self.listening = listening;
        self
    }
}

impl<B: AudioBackend> AudioBackend for GatedMic<B> {
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn channels(&self) -> u16 {
        self.inner.channels()
    }

    /// The key is checked once per read, about every 20 ms. Sound arrives a little later than the
    /// key does, so checking more often wouldn't catch any more of it.
    fn read_samples_f32(&mut self, out: &mut Vec<f32>) -> usize {
        let read = self.inner.read_samples_f32(out);
        let c = &self.control;

        let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let db = (20.0 * peak.log10()).max(FLOOR_DB as f32) as i32;
        // Falls slowly, so a meter that looks a few times a second still sees short sounds.
        c.level_db.store(db.max(c.level_db() - 1), Ordering::Relaxed);

        let setting = |v: &AtomicI32| Some(v.load(Ordering::Relaxed)).filter(|v| *v != OFF);
        let threshold = setting(&c.gate_db).map(|db| 10f32.powf(db as f32 / 20.0));
        let held = setting(&c.talk_key).map(is_held);
        let channels = usize::from(self.inner.channels()).max(1);
        let listening = self.voice.is_some() && self.listening.load(Ordering::Relaxed);
        let raw_for_voice = listening.then(|| out.clone());
        let live = self.gate.process(out, channels, threshold, held);
        c.live.store(live, Ordering::Relaxed);
        if let (Some(voice), Some(mut voice_samples)) = (&self.voice, raw_for_voice) {
            if held.is_some() {
                self.voice_ptt.process(&mut voice_samples, channels, None, held);
            }
            voice.hear(&voice_samples, channels);
        }
        read
    }
}
