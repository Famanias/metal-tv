//! Saves a clip when the player says "Metal, clip that". It hears the microphone sound the replay
//! is already recording, using the speech recognition built into Windows. Nothing said is kept,
//! logged or sent.

use crate::wasapi::ComGuard;
use metal_core::config::AppConfig;
use metal_core::voice_match::{self, VoicePrint};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use windows::core::{implement, w, Error, Interface, Result, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{E_NOTIMPL, E_OUTOFMEMORY, S_OK};
use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVE_FORMAT_PCM};
use windows::Win32::Media::Speech::{
    ISpObjectToken, ISpObjectTokenCategory, ISpProperties, ISpRecoGrammar, ISpRecoResult,
    ISpRecognizer, ISpStreamFormat, ISpStreamFormat_Impl, SpInprocRecognizer,
    SpObjectTokenCategory, SPCAT_RECOGNIZERS, SPEI_END_SR_STREAM, SPEI_FALSE_RECOGNITION,
    SPEI_INTERFERENCE, SPEI_RECOGNITION, SPEI_RESERVED1, SPEI_RESERVED2, SPEVENT,
    SPPROP_ADAPTATION_ON, SPRAF_Active, SPRAF_TopLevel, SPRECOGNIZERSTATUS, SPRST_ACTIVE,
    SPRS_ACTIVE, SPSTATEHANDLE, SPWT_LEXICAL,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemAlloc, CoTaskMemFree, ISequentialStream_Impl, IStream,
    IStream_Impl, CLSCTX_ALL, LOCKTYPE, STATFLAG, STATSTG, STGC, STREAM_SEEK,
};

/// Native acoustic model rate for Windows SAPI (downsampled 3:1 from the 48 kHz recorder stream).
const RECOGNIZER_SAMPLE_RATE: u32 = 16_000;
/// 20 ms analysis frame at 16 kHz, keeping AudioConditioner time constants invariant to read size.
const CONDITIONER_FRAME_16K: usize = (RECOGNIZER_SAMPLE_RATE / 50) as usize;
/// Reads of 20 ms that may wait while the engine loads or CPU spikes. Later ones are dropped.
const MAX_WAITING: usize = 250;

/// How long after starting it a listener that stopped is started again.
const RETRY_AFTER: Duration = Duration::from_secs(15);

const COMMAND: u32 = 1;
/// The command straight after other words, as in "nice shot, metal, clip that".
const COMMAND_AFTER_TALK: u32 = 2;
const DECOY: u32 = 3;
const DECOY_AFTER_TALK: u32 = 4;

/// Accepted command variants: natural "clip that" / "clip it", plus non-US / dental-stop
/// pronunciations ("dat", "dot") that the US-English SAPI acoustic model otherwise rejects.
const COMMAND_PHRASES: [&str; 1] = ["metal clip that|it|dat|dot"];
const COMMAND_AFTER_TALK_PHRASES: [&str; 1] = ["* metal clip that|it|dat|dot"];

/// Minimum confidence for the command after other words (`* metal clip that|it|dat|dot`).
/// Measured against SAPI on shouted, quiet, noisy, accented, and ordinary speech to keep
/// false alarms at 0.
const MIN_AFTER_TALK_AVG: f32 = 0.56;
/// First word ("metal") must be heard clearly so phrases like "little clip hat" don't slip through.
const MIN_AFTER_TALK_LEAD: f32 = 0.34;
/// Weakest single word in the command after other words.
const MIN_AFTER_TALK_WORD: f32 = 0.25;

/// Phrases that sound a bit like the command when spoken alone. With nothing else to choose from,
/// the engine hears the command in "get back to the site and plant it".
///
/// "little clip that" is left out on purpose: SAPI frequently prefers it over real fast or loud
/// "metal clip that" utterances.
const DECOYS: [&str; 8] = [
    "little|middle|mental|medical|better slip|chip|click|grip|kit|hit|get|look that|back|at|it|dat|dot",
    "metal slip|chip|click|grip|kit|hit|get|look that|back|at|it|dat|dot",
    "little clip hat",
    "metal clip|clips",
    "a|the|my metal clip|clips",
    "a|the|my metal clip|pipe|door on|and|is hit|that|it",
    "clip that|it|dat|dot",
    "you|bro|yo|dude|please|can|just|go|hey clip that|it|dat|dot",
];

/// After-talk decoys (`* <phrase>`). Uses specific lead-in words before "clip that" instead of a
/// bare `* clip that|it`, because a bare wildcard swallows shouted or noisy "metal, clip that".
const DECOYS_AFTER_TALK: [&str; 7] = [
    "little|middle|mental|medical|better slip|chip|click|grip|kit|hit|get|look that|back|at|it|dat|dot",
    "metal slip|chip|click|grip|kit|hit|get|look that|back|at|it|dat|dot",
    "little clip hat",
    "metal clip|clips",
    "a|the|my metal clip|clips",
    "a|the|my metal clip|pipe|door on|and|is hit|that|it",
    "you|bro|yo|dude|please|can|just|go|hey clip that|it|dat|dot",
];

/// Conditions raw 48 kHz microphone blocks into clean 16 kHz mono PCM in SAPI's optimal loudness
/// window.
///
/// Design invariants:
/// - Tracks ambient room noise and requires sustained speech (`>= 60 ms` for quiet signals) so
///   10-40 ms mouse clicks and keyboard clacks never pump gain up during idle listening.
/// - Holds gain steady across brief inter-syllable/inter-word pauses (`400 ms` hangover), then
///   smoothly relaxes back to unity (`1.0`) during silence so gain can never stay latched high on
///   continuous room noise.
/// - Caps boosted room noise below `-42 dB` RMS (`NOISE_OUT_CEIL = 0.008`) so SAPI's VAD never
///   trips on fan hum, while still lifting `-34 dB` quiet mics and attenuating shouted/clipped
///   audio below `SPINTERFERENCE_TOOLOUD`.
struct AudioConditioner {
    fir_buf: Vec<f32>,
    pending_16k: Vec<f32>,
    hpf_prev_x: f32,
    hpf_prev_y: f32,
    gain: f32,
    noise_floor: f32,
    speech_blocks: u32,
    hangover_blocks: u32,
}

impl AudioConditioner {
    fn new() -> Self {
        Self {
            fir_buf: vec![0.0; 4],
            pending_16k: Vec::new(),
            hpf_prev_x: 0.0,
            hpf_prev_y: 0.0,
            gain: 1.0,
            noise_floor: 0.0005,
            speech_blocks: 0,
            hangover_blocks: 0,
        }
    }

    fn process(&mut self, samples: &[f32], channels: usize) -> Vec<i16> {
        let ch = channels.max(1);
        // 1. Stereo -> mono, guarding against inverted-phase and single-channel USB/XLR mics,
        //    and sanitizing non-finite values so the IIR high-pass filter can never latch NaN.
        let mut mono_48k = Vec::with_capacity(samples.len() / ch);
        if ch == 2 {
            let (mut dot, mut e_l, mut e_r) = (0.0f32, 0.0f32, 0.0f32);
            for frame in samples.chunks_exact(2) {
                let l = if frame[0].is_finite() { frame[0] } else { 0.0 };
                let r = if frame[1].is_finite() { frame[1] } else { 0.0 };
                dot += l * r;
                e_l += l * l;
                e_r += r * r;
            }
            let inverted = e_l > 1e-8 && e_r > 1e-8 && dot < -0.5 * (e_l * e_r).sqrt();
            let left_only = e_l > 1e-8 && e_r < e_l * 0.02;
            let right_only = e_r > 1e-8 && e_l < e_r * 0.02;
            for frame in samples.chunks_exact(2) {
                let l = if frame[0].is_finite() { frame[0] } else { 0.0 };
                let r = if frame[1].is_finite() { frame[1] } else { 0.0 };
                mono_48k.push(if inverted || left_only {
                    l
                } else if right_only {
                    r
                } else {
                    0.5 * (l + r)
                });
            }
        } else {
            for frame in samples.chunks_exact(ch) {
                let sum: f32 = frame
                    .iter()
                    .map(|&s| if s.is_finite() { s } else { 0.0 })
                    .sum();
                mono_48k.push(sum / ch as f32);
            }
        }

        // 2. Anti-aliased 3:1 decimation (48 kHz -> 16 kHz) with a 5-tap Hann-sinc FIR,
        //    followed by a ~85 Hz first-order high-pass filter to strip DC offset and rumble.
        const TAPS: [f32; 5] = [0.0732, 0.2498, 0.3540, 0.2498, 0.0732];
        const ALPHA: f32 = 0.9677;
        self.fir_buf.extend_from_slice(&mono_48k);
        let mut pos = 0usize;
        while pos + 5 <= self.fir_buf.len() {
            let x = self.fir_buf[pos] * TAPS[0]
                + self.fir_buf[pos + 1] * TAPS[1]
                + self.fir_buf[pos + 2] * TAPS[2]
                + self.fir_buf[pos + 3] * TAPS[3]
                + self.fir_buf[pos + 4] * TAPS[4];
            let y = ALPHA * (self.hpf_prev_y + x - self.hpf_prev_x);
            self.hpf_prev_x = x;
            self.hpf_prev_y = y;
            self.pending_16k.push(y);
            pos += 3;
        }
        self.fir_buf.drain(..pos);

        // 3. Process fixed 20 ms (320-sample) frames so time constants never depend on WASAPI or
        //    Windows timer-resolution jitter.
        let mut out = Vec::with_capacity(self.pending_16k.len());
        let mut consumed = 0usize;
        let mut frame = [0.0f32; CONDITIONER_FRAME_16K];
        while consumed + CONDITIONER_FRAME_16K <= self.pending_16k.len() {
            frame.copy_from_slice(&self.pending_16k[consumed..consumed + CONDITIONER_FRAME_16K]);
            self.process_frame(&frame, &mut out);
            consumed += CONDITIONER_FRAME_16K;
        }
        if consumed > 0 {
            self.pending_16k.drain(..consumed);
        }
        out
    }

    fn process_frame(&mut self, frame: &[f32; CONDITIONER_FRAME_16K], out: &mut Vec<i16>) {
        let peak = frame.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
        let rms = (frame.iter().map(|&s| s * s).sum::<f32>() / frame.len() as f32).sqrt();

        if rms < self.noise_floor {
            self.noise_floor = (0.85 * self.noise_floor + 0.15 * rms).max(0.0005);
        } else if rms > 1e-6 {
            self.noise_floor = (0.995 * self.noise_floor + 0.005 * rms).min(0.05);
        }

        const TARGET_RMS: f32 = 0.14;
        const PEAK_CEIL: f32 = 0.55;
        const MIN_GAIN: f32 = 0.15;
        const MAX_GAIN: f32 = 16.0;
        // Keep amplified room noise safely below -42 dB RMS so SAPI's VAD never trips on fan hum.
        const NOISE_OUT_CEIL: f32 = 0.008;
        // Signal clearly louder than clicks/room noise (~-36 dB RMS) engages speech AGC immediately;
        // quieter signal requires 3 consecutive 20 ms frames (60 ms) so short 10-40 ms mouse
        // clicks and keyboard clacks never pump gain up.
        const CLEAR_SPEECH_RMS: f32 = 0.015;
        // Hold gain steady for 400 ms (20 frames) across stop closures and inter-word pauses so
        // fast or shouted utterances don't pump mid-phrase, then relax back to 1.0 in silence.
        const HANGOVER_FRAMES: u32 = 20;

        let peak_limit_gain = if peak > 1e-6 {
            PEAK_CEIL / peak
        } else {
            MAX_GAIN
        };
        let noise_cap_gain = (NOISE_OUT_CEIL / self.noise_floor.max(1e-4)).clamp(1.0, MAX_GAIN);

        let is_above_noise = rms > 0.0007 && rms > self.noise_floor * 1.8;
        if is_above_noise {
            self.speech_blocks = self.speech_blocks.saturating_add(1);
        } else {
            self.speech_blocks = 0;
        }
        let is_speech = is_above_noise
            && (rms >= CLEAR_SPEECH_RMS || self.hangover_blocks > 0 || self.speech_blocks >= 3);
        if is_speech {
            self.hangover_blocks = HANGOVER_FRAMES;
        } else {
            self.hangover_blocks = self.hangover_blocks.saturating_sub(1);
        }

        let desired_gain = if is_speech {
            (TARGET_RMS / rms)
                .min(peak_limit_gain)
                .min(noise_cap_gain)
                .clamp(MIN_GAIN, MAX_GAIN)
        } else if self.hangover_blocks > 0 {
            self.gain
                .min(peak_limit_gain)
                .min(noise_cap_gain)
                .clamp(MIN_GAIN, MAX_GAIN)
        } else {
            // Long silence / idle room noise: gently relax back to unity (1.0) so gain never
            // stays latched high on continuous room noise.
            1.0_f32
                .min(peak_limit_gain)
                .clamp(MIN_GAIN, MAX_GAIN)
        };

        let end_gain = if desired_gain < self.gain {
            if is_speech || self.hangover_blocks > 0 || peak * self.gain > PEAK_CEIL {
                desired_gain.min(peak_limit_gain)
            } else {
                (self.gain + (desired_gain - self.gain) * 0.08).min(peak_limit_gain)
            }
        } else if is_speech {
            self.gain + (desired_gain - self.gain) * 0.45
        } else {
            self.gain + (desired_gain - self.gain) * 0.05
        }
        .min(peak_limit_gain)
        .clamp(MIN_GAIN, MAX_GAIN);
        let start_gain = self.gain.min(peak_limit_gain);
        let n = frame.len() as f32;

        for (i, &x) in frame.iter().enumerate() {
            let g = start_gain + (end_gain - start_gain) * (i as f32 / n);
            let v = x * g;
            let limited = if v.abs() > PEAK_CEIL {
                v.signum() * (PEAK_CEIL + 0.10 * ((v.abs() - PEAK_CEIL) / 0.10).tanh())
            } else {
                v
            };
            out.push((limited.clamp(-0.70, 0.70) * f32::from(i16::MAX)) as i16);
        }
        self.gain = end_gain;
    }
}

/// The voice command, shared with the running replay so turning it on or off doesn't restart it.
#[derive(Default)]
pub struct VoiceClip {
    listener: Mutex<Option<Listener>>,
    /// Where the player's own voice is saved once they've taught it.
    print: OnceLock<PathBuf>,
}

struct AudioChunk {
    samples: Vec<f32>,
    channels: usize,
}

/// The speech thread ends by itself once this is dropped.
struct Listener {
    sound: SyncSender<AudioChunk>,
    error: Arc<OnceLock<String>>,
    alive: Arc<AtomicBool>,
    started: Instant,
    /// When the voice it listens for was taught.
    taught: Option<SystemTime>,
}

impl Listener {
    fn has_stopped(&self) -> bool {
        self.error.get().is_some() || !self.alive.load(Ordering::Acquire)
    }
}

struct AliveGuard(Arc<AtomicBool>);

impl Drop for AliveGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl VoiceClip {
    pub fn set_print_path(&self, path: PathBuf) {
        let _ = self.print.set(path);
    }

    fn taught(&self) -> Option<SystemTime> {
        std::fs::metadata(self.print.get()?).and_then(|m| m.modified()).ok()
    }

    /// Starts or stops listening. `heard` is called on the speech thread, once per command.
    pub fn configure(&self, config: &AppConfig, heard: impl Fn() + Send + 'static) {
        let taught = self.taught();
        let mut listener = self.listener.lock().unwrap();
        if !(config.voice_clip && config.mic_enabled) {
            *listener = None;
        } else if listener
            .as_ref()
            .is_none_or(|l| l.has_stopped() || l.taught != taught)
        {
            let last_error = listener.as_ref().and_then(|l| l.error.get().cloned());
            let (sound, incoming) = sync_channel(MAX_WAITING);
            let error = Arc::new(OnceLock::new());
            let alive = Arc::new(AtomicBool::new(true));
            let failed = Arc::clone(&error);
            let alive_flag = Arc::clone(&alive);
            let print = self.print.get().and_then(|path| load(path));
            std::thread::spawn(move || {
                let _alive = AliveGuard(alive_flag);
                let result = match print {
                    Some(print) => {
                        listen_for(&print, incoming, heard);
                        Ok(())
                    }
                    None => listen(incoming, |confidence| {
                        tracing::info!("Heard the voice command (confidence {confidence:.2})");
                        heard();
                    }),
                };
                if let Err(e) = result {
                    // Not on every try, or a PC without speech recognition fills the log.
                    if last_error.as_ref() != Some(&e) {
                        tracing::warn!("Voice command is off: {e}");
                    }
                    let _ = failed.set(e);
                }
            });
            *listener = Some(Listener {
                sound,
                error,
                alive,
                started: Instant::now(),
                taught,
            });
        }
    }

    /// Whether `configure` is worth another try: a new voice was taught, or it stopped a while ago.
    /// Windows' speech recognition can fail once and work a moment later.
    pub fn needs_restart(&self) -> bool {
        let taught = self.taught();
        let listener = self.listener.lock().unwrap();
        listener.as_ref().is_some_and(|l| {
            l.taught != taught || l.has_stopped() && l.started.elapsed() >= RETRY_AFTER
        })
    }

    /// Why it can't listen, if it can't.
    pub fn error(&self) -> Option<String> {
        self.listener.lock().unwrap().as_ref()?.error.get().cloned()
    }

    /// Passes on sound from the microphone. Never waits: this is called by the thread recording it.
    /// False if the sound was dropped because the listener is behind.
    pub fn hear(&self, samples: &[f32], channels: usize) -> bool {
        let Ok(listener) = self.listener.try_lock() else {
            return false;
        };
        let Some(listener) = listener.as_ref() else {
            return true;
        };
        let samples = samples.to_vec();
        !matches!(
            listener.sound.try_send(AudioChunk { samples, channels }),
            Err(TrySendError::Full(_))
        )
    }
}

fn load(path: &Path) -> Option<VoicePrint> {
    VoicePrint::load(path).unwrap_or_else(|e| {
        tracing::warn!("The taught voice can't be read, so Windows' speech recognition is used: {e}");
        None
    })
}

/// Listens for the player's own voice instead. Runs until the sender of `sound` is dropped.
fn listen_for(print: &VoicePrint, sound: Receiver<AudioChunk>, heard: impl Fn()) {
    tracing::info!("Listening for the voice command in the taught voice");
    let mut listener = voice_match::Listener::new(print);
    for chunk in sound {
        for _ in 0..listener.hear(&chunk.samples, chunk.channels) {
            tracing::info!("Heard the voice command in the taught voice");
            heard();
        }
    }
}

/// Runs until the sender of `sound` is dropped.
fn listen(
    sound: Receiver<AudioChunk>,
    heard: impl Fn(f32),
) -> std::result::Result<(), String> {
    let _com = ComGuard::new();
    let engine = find_english().map_err(|e| {
        tracing::warn!("No English speech recognition: {e}");
        "English speech recognition isn't installed in Windows"
    })?;
    recognize(&engine, sound, heard)
        .map_err(|e| {
            // Speech errors often have a number and no text.
            let (text, code) = (e.message(), e.code().0);
            format!("Windows speech recognition isn't working ({code:#010X}) {text}").trim_end().into()
        })
}

fn find_english() -> Result<ISpObjectToken> {
    unsafe {
        let engines: ISpObjectTokenCategory =
            CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
        engines.SetId(SPCAT_RECOGNIZERS, false)?;
        // 9 is English from any country.
        engines.EnumTokens(w!("Language=9"), PCWSTR::null())?.Item(0)
    }
}

fn accept_after_talk(rule_conf: f32, word_confs: &[f32]) -> bool {
    if word_confs.is_empty() {
        return rule_conf >= MIN_AFTER_TALK_AVG;
    }
    let avg = word_confs.iter().sum::<f32>() / word_confs.len() as f32;
    let lead = word_confs[0];
    let weakest = word_confs.iter().copied().fold(1.0f32, f32::min);
    avg >= MIN_AFTER_TALK_AVG && lead >= MIN_AFTER_TALK_LEAD && weakest >= MIN_AFTER_TALK_WORD
}

fn recognize(
    engine: &ISpObjectToken,
    sound: Receiver<AudioChunk>,
    heard: impl Fn(f32),
) -> Result<()> {
    unsafe {
        let recognizer: ISpRecognizer = CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_ALL)?;
        recognizer.SetRecognizer(engine)?;
        let properties: ISpProperties = recognizer.cast()?;
        // Otherwise Windows may learn from what's said and store that in the user's speech profile.
        // The "persisted" properties would do it too, but change the user's own setting for good.
        properties.SetPropertyNum(SPPROP_ADAPTATION_ON, 0)?;
        let stream: ISpStreamFormat = MicStream {
            incoming: Mutex::new(StreamState {
                sound,
                conditioner: AudioConditioner::new(),
                left: Vec::new(),
            }),
            position: AtomicU64::new(0),
        }
        .into();
        recognizer.SetInput(&stream, true)?;

        let context = recognizer.CreateRecoContext()?;
        context.SetNotifyWin32Event()?;
        // SAPI refuses a set of events without its two reserved ones.
        let events = [
            SPEI_RECOGNITION,
            SPEI_FALSE_RECOGNITION,
            SPEI_INTERFERENCE,
            SPEI_END_SR_STREAM,
            SPEI_RESERVED1,
            SPEI_RESERVED2,
        ]
        .iter()
        .fold(0u64, |all, event| all | 1 << event.0);
        context.SetInterest(events, events)?;

        let mut status = SPRECOGNIZERSTATUS::default();
        recognizer.GetStatus(&mut status)?;
        let grammar = context.CreateGrammar(0)?;
        grammar.ResetGrammar(status.aLangID[0])?;
        add_rule(&grammar, COMMAND, &COMMAND_PHRASES)?;
        add_rule(&grammar, COMMAND_AFTER_TALK, &COMMAND_AFTER_TALK_PHRASES)?;
        add_rule(&grammar, DECOY, &DECOYS)?;
        add_rule(
            &grammar,
            DECOY_AFTER_TALK,
            &DECOYS_AFTER_TALK.map(|d| format!("* {d}")),
        )?;
        grammar.Commit(0)?;
        grammar.SetRuleIdState(0, SPRS_ACTIVE)?;
        recognizer.SetRecoState(SPRST_ACTIVE)?;
        tracing::info!("Listening for the voice command");

        loop {
            let mut event = SPEVENT::default();
            let mut count = 0;
            context.GetEvents(1, &mut event, &mut count)?;
            if count == 0 {
                context.WaitForNotifyEvent(u32::MAX)?;
                continue;
            }
            // The low half is the event, the high half says what it carries.
            match event._bitfield & 0xFFFF {
                id if id == SPEI_END_SR_STREAM.0 => return Ok(()),
                id if id == SPEI_INTERFERENCE.0 => {
                    tracing::debug!("Voice command interference code {}", event.lParam.0);
                }
                id if id == SPEI_FALSE_RECOGNITION.0 => {
                    // It carries a result too, which has to be let go of.
                    drop((event.lParam.0 != 0).then(|| ISpRecoResult::from_raw(event.lParam.0 as *mut _)));
                    tracing::debug!("Voice command false recognition");
                }
                id if id == SPEI_RECOGNITION.0 => {
                    let result = ISpRecoResult::from_raw(event.lParam.0 as *mut _);
                    let phrase = result.GetPhrase()?;
                    let (rule, confidence) = (
                        (*phrase).Base.Rule.ulId,
                        (*phrase).Base.Rule.SREngineConfidence,
                    );
                    let mut word_confs = Vec::new();
                    let elem_count = (*phrase).Base.Rule.ulCountOfElements as usize;
                    if !(*phrase).Base.pElements.is_null() {
                        let elements =
                            std::slice::from_raw_parts((*phrase).Base.pElements, elem_count);
                        for elem in elements {
                            let is_wildcard = !elem.pszDisplayText.is_null()
                                && elem
                                    .pszDisplayText
                                    .to_string()
                                    .is_ok_and(|s| s == "...");
                            if !is_wildcard {
                                word_confs.push(elem.SREngineConfidence);
                            }
                        }
                    }
                    CoTaskMemFree(Some(phrase.cast()));
                    let after_talk =
                        rule == COMMAND_AFTER_TALK && accept_after_talk(confidence, &word_confs);
                    if rule == COMMAND || after_talk {
                        tracing::debug!(
                            "Voice command accepted (rule {rule}, conf {confidence:.2}, words {word_confs:?})"
                        );
                        heard(confidence);
                    } else if rule == COMMAND_AFTER_TALK {
                        // Never log recognized words (privacy rule); numeric stats only.
                        let avg = if word_confs.is_empty() {
                            confidence
                        } else {
                            word_confs.iter().sum::<f32>() / word_confs.len() as f32
                        };
                        let lead = word_confs.first().copied().unwrap_or(confidence);
                        let weakest = word_confs.iter().copied().fold(1.0f32, f32::min);
                        tracing::info!(
                            "Voice command below threshold (rule {rule}, conf {confidence:.2}, avg {avg:.2}, lead {lead:.2}, min {weakest:.2})"
                        );
                    } else {
                        // Never log recognized words (privacy rule); rule ID & confidence only.
                        tracing::debug!(
                            "Voice command ignored match (rule {rule}, confidence {confidence:.2})"
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

/// SPRULETRANS_WILDCARD, which the `windows` crate leaves out.
const ANY_WORDS: SPSTATEHANDLE = SPSTATEHANDLE(-2isize as *mut _);

/// Adds phrases to listen for. `a|b c` is "a c" or "b c", and `*` is any words at all.
unsafe fn add_rule(
    grammar: &ISpRecoGrammar,
    id: u32,
    phrases: &[impl AsRef<str>],
) -> Result<()> {
    let (end, no_property) = (SPSTATEHANDLE::default(), std::ptr::null());
    let attributes = (SPRAF_TopLevel.0 | SPRAF_Active.0) as u32;
    let mut start = end;
    grammar.GetRule(PCWSTR::null(), id, attributes, true, &mut start)?;
    for phrase in phrases {
        let mut from = start;
        let mut words = phrase.as_ref().split(' ').peekable();
        while let Some(alternatives) = words.next() {
            let mut to = end;
            if words.peek().is_some() {
                grammar.CreateNewState(start, &mut to)?;
            }
            if alternatives == "*" {
                grammar.AddRuleTransition(from, to, ANY_WORDS, 1.0, no_property)?;
                from = to;
                continue;
            }
            for word in alternatives.split('|') {
                let word = HSTRING::from(word);
                let kind = SPWT_LEXICAL;
                grammar.AddWordTransition(from, to, &word, w!(" "), kind, 1.0, no_property)?;
            }
            from = to;
        }
    }
    Ok(())
}

struct StreamState {
    sound: Receiver<AudioChunk>,
    conditioner: AudioConditioner,
    left: Vec<u8>,
}

/// The sound, as the stream SAPI reads its input from. SAPI does so on a thread of its own.
#[implement(ISpStreamFormat)]
struct MicStream {
    incoming: Mutex<StreamState>,
    position: AtomicU64,
}

impl ISequentialStream_Impl for MicStream_Impl {
    /// Waits for enough sound: a short read means the stream has ended.
    fn Read(&self, out: *mut core::ffi::c_void, size: u32, read: *mut u32) -> HRESULT {
        let mut state = self.incoming.lock().unwrap();
        while state.left.len() < size as usize {
            let Ok(chunk) = state.sound.recv() else {
                break;
            };
            let pcm = state.conditioner.process(&chunk.samples, chunk.channels);
            state.left.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
        }
        let count = state.left.len().min(size as usize);
        unsafe {
            std::ptr::copy_nonoverlapping(state.left.as_ptr(), out.cast(), count);
            if !read.is_null() {
                *read = count as u32;
            }
        }
        state.left.drain(..count);
        self.position.fetch_add(count as u64, Ordering::Relaxed);
        S_OK
    }

    fn Write(&self, _: *const core::ffi::c_void, _: u32, _: *mut u32) -> HRESULT {
        E_NOTIMPL
    }
}

impl IStream_Impl for MicStream_Impl {
    /// Only ever used to ask for the position.
    fn Seek(&self, _: i64, _: STREAM_SEEK, position: *mut u64) -> Result<()> {
        if !position.is_null() {
            unsafe { *position = self.position.load(Ordering::Relaxed) };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn CopyTo(&self, _: Option<&IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Revert(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, _: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}

/// SPDFID_WaveFormatEx, which the `windows` crate leaves out.
const WAVE_FORMAT: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);

impl ISpStreamFormat_Impl for MicStream_Impl {
    fn GetFormat(&self, id: *const GUID) -> Result<*mut WAVEFORMATEX> {
        unsafe {
            let format = CoTaskMemAlloc(size_of::<WAVEFORMATEX>()).cast::<WAVEFORMATEX>();
            if format.is_null() {
                return Err(Error::from(E_OUTOFMEMORY));
            }
            *format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 1,
                nSamplesPerSec: RECOGNIZER_SAMPLE_RATE,
                nAvgBytesPerSec: RECOGNIZER_SAMPLE_RATE * 2,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            // An output, though the crate has it as `const`.
            *id.cast_mut() = WAVE_FORMAT;
            Ok(format)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditioner_attenuates_shouting_below_sapi_clip_threshold_and_lifts_quiet_speech() {
        let mut cond = AudioConditioner::new();
        // 48 kHz stereo 440 Hz tone at extreme shouted/clipped level (4x, clamped to +-1.0)
        let loud: Vec<f32> = (0..960)
            .flat_map(|i| {
                let s = ((i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 4.0)
                    .clamp(-1.0, 1.0);
                [s, s]
            })
            .collect();
        let pcm = cond.process(&loud, 2);
        assert_eq!(pcm.len(), CONDITIONER_FRAME_16K);
        let max_abs = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(
            max_abs <= 23_000,
            "shouted peak must stay safely below full scale so SAPI avoids TOOLOUD, got {max_abs}"
        );

        // Quiet speech (-34 dB, amplitude 0.02) over several blocks must be boosted well above noise.
        let mut cond_quiet = AudioConditioner::new();
        let quiet: Vec<f32> = (0..960)
            .flat_map(|i| {
                let s = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.02;
                [s, s]
            })
            .collect();
        let mut last_max = 0u16;
        for _ in 0..8 {
            let pcm = cond_quiet.process(&quiet, 2);
            last_max = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        }
        assert!(
            last_max >= 4_000,
            "quiet speech should be boosted into SAPI's range, got peak {last_max}"
        );
    }

    #[test]
    fn conditioner_never_pumps_room_noise_or_clicks_and_survives_nan() {
        let mut cond = AudioConditioner::new();
        let mut seed = 12345u64;
        // 10 seconds of realistic -52 dB peak room noise with periodic -30 dB mouse/key clicks.
        let mut max_gain = 1.0f32;
        for block_idx in 0..500 {
            let mut block = Vec::with_capacity(960 * 2);
            for i in 0..960 {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let w = (seed >> 33) as f32 / (1u64 << 30) as f32 - 1.0;
                let mut s = w * 0.0025; // ~ -52 dB peak room noise
                if block_idx % 50 == 10 && i < 240 {
                    s += w * (1.0 - i as f32 / 240.0) * 0.03; // -30 dB click
                }
                block.push(s);
                block.push(s);
            }
            let _ = cond.process(&block, 2);
            max_gain = max_gain.max(cond.gain);
        }
        assert!(
            max_gain <= 1.05,
            "room noise and short clicks must never pump gain above unity, peaked at {max_gain:.2}"
        );

        // Non-finite samples must not poison the IIR filter or gain state.
        let bad = vec![f32::NAN; 960 * 2];
        let _ = cond.process(&bad, 2);
        let tone: Vec<f32> = (0..960)
            .flat_map(|i| {
                let s = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.2;
                [s, s]
            })
            .collect();
        let pcm = cond.process(&tone, 2);
        assert!(pcm.iter().any(|&s| s.unsigned_abs() > 1_000));
        assert!(cond.gain.is_finite() && cond.noise_floor.is_finite());
    }

    #[test]
    fn a_listener_that_stopped_is_started_again_after_a_while() {
        let voice = VoiceClip::default();
        assert!(!voice.needs_restart(), "off");
        let stopped = |error: Option<&str>, alive, seconds_ago| {
            let failed = OnceLock::new();
            if let Some(e) = error {
                failed.set(e.to_string()).unwrap();
            }
            *voice.listener.lock().unwrap() = Some(Listener {
                sound: sync_channel(1).0,
                error: Arc::new(failed),
                alive: Arc::new(AtomicBool::new(alive)),
                started: Instant::now() - Duration::from_secs(seconds_ago),
                taught: None,
            });
            voice.needs_restart()
        };
        assert!(!stopped(None, true, 60), "listening");
        assert!(!stopped(Some("failed"), false, 1), "not straight away");
        assert!(stopped(Some("failed"), false, 60));
        assert!(stopped(None, false, 60), "ended without an error");
    }

    #[test]
    fn accept_after_talk_rejects_weak_lead_word_and_accepts_noisy_command() {
        // SHOUT: "little clip hat" matched metal:0.16, clip:0.62, that:0.84 -> must reject.
        assert!(!accept_after_talk(0.62, &[0.16, 0.62, 0.84]));
        // Noisy shouted "metal clip that" matched metal:0.68, clip:0.76, that:0.34 -> must accept.
        assert!(accept_after_talk(0.71, &[0.68, 0.76, 0.34]));
    }
}
