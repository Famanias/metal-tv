//! Saves a clip when the player says "Metal, clip that". It hears the microphone sound the replay
//! is already recording, using the speech recognition built into Windows. Nothing said is kept,
//! logged or sent.

use crate::wasapi::ComGuard;
use metal_core::config::AppConfig;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::{implement, w, Error, Interface, Result, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{E_NOTIMPL, E_OUTOFMEMORY, S_OK};
use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVE_FORMAT_PCM};
use windows::Win32::Media::Speech::{
    ISpObjectToken, ISpObjectTokenCategory, ISpProperties, ISpRecoGrammar, ISpRecoResult,
    ISpRecognizer, ISpStreamFormat, ISpStreamFormat_Impl, SpInprocRecognizer,
    SpObjectTokenCategory, SPCAT_RECOGNIZERS, SPEI_END_SR_STREAM, SPEI_RECOGNITION,
    SPEI_RESERVED1, SPEI_RESERVED2, SPEVENT, SPPROP_ADAPTATION_ON, SPRAF_Active, SPRAF_TopLevel,
    SPRECOGNIZERSTATUS, SPRST_ACTIVE, SPRS_ACTIVE, SPSTATEHANDLE, SPWT_LEXICAL,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemAlloc, CoTaskMemFree, ISequentialStream_Impl, IStream,
    IStream_Impl, CLSCTX_ALL, LOCKTYPE, STATFLAG, STATSTG, STGC, STREAM_SEEK,
};

/// The rate every track is recorded at. Windows converts it to what the engine wants.
const SAMPLE_RATE: u32 = 48_000;
/// Reads of 20 ms that may wait while the engine loads or falls behind. Later ones are dropped.
const MAX_WAITING: usize = 100;

const COMMAND: u32 = 1;
/// The command straight after other words, as in "nice shot, metal, clip that".
const COMMAND_AFTER_TALK: u32 = 2;
const DECOY: u32 = 3;
const DECOY_AFTER_TALK: u32 = 4;
/// With any words allowed before it, ordinary talk is taken for the command more easily.
const MIN_AFTER_TALK: f32 = 0.75;
/// Phrases that sound a bit like the command. With nothing else to choose from, the engine hears
/// the command in "get back to the site and plant it". Each word is one of its alternatives.
///
/// Anything closer, such as "middle flip that", is left out on purpose: in a noisy game it wins
/// from the real command.
const DECOYS: [&str; 6] = [
    "little|middle|mental|medical|better slip|chip|click|grip|kit|hit|get|look that|back|at|it",
    "metal slip|chip|click|grip|kit|hit|get|look that|back|at|it",
    "little clip that|hat",
    "metal clip|clips",
    "a|the|my metal clip|pipe|door on|and|is hit|that|it",
    "clip that|it",
];

/// The voice command, shared with the running replay so turning it on or off doesn't restart it.
#[derive(Default)]
pub struct VoiceClip(Mutex<Option<Listener>>);

/// The speech thread ends by itself once this is dropped.
struct Listener {
    sound: SyncSender<Vec<i16>>,
    error: Arc<OnceLock<String>>,
}

impl VoiceClip {
    /// Starts or stops listening. `heard` is called on the speech thread, once per command.
    pub fn configure(&self, config: &AppConfig, heard: impl Fn() + Send + 'static) {
        let mut listener = self.0.lock().unwrap();
        if !(config.voice_clip && config.mic_enabled) {
            *listener = None;
        } else if listener.as_ref().is_none_or(|l| l.error.get().is_some()) {
            let (sound, incoming) = sync_channel(MAX_WAITING);
            let error = Arc::new(OnceLock::new());
            let failed = Arc::clone(&error);
            std::thread::spawn(move || {
                let result = listen(incoming, |confidence| {
                    tracing::info!("Heard the voice command (confidence {confidence:.2})");
                    heard();
                });
                if let Err(e) = result {
                    tracing::warn!("Voice command is off: {e}");
                    let _ = failed.set(e);
                }
            });
            *listener = Some(Listener { sound, error });
        }
    }

    /// Why it can't listen, if it can't.
    pub fn error(&self) -> Option<String> {
        self.0.lock().unwrap().as_ref()?.error.get().cloned()
    }

    /// Passes on sound from the microphone. Never waits: this is called by the thread recording it.
    pub fn hear(&self, samples: &[f32], channels: usize) {
        let Ok(listener) = self.0.try_lock() else {
            return;
        };
        if let Some(listener) = listener.as_ref() {
            let mono = samples.chunks_exact(channels).map(|frame| {
                let level = frame.iter().sum::<f32>() / channels as f32;
                (level * f32::from(i16::MAX)) as i16
            });
            let _ = listener.sound.try_send(mono.collect());
        }
    }
}

/// Runs until the sender of `sound` is dropped.
fn listen(
    sound: Receiver<Vec<i16>>,
    heard: impl Fn(f32),
) -> std::result::Result<(), String> {
    let _com = ComGuard::new();
    let engine = find_english().map_err(|e| {
        tracing::warn!("No English speech recognition: {e}");
        "English speech recognition isn't installed in Windows"
    })?;
    recognize(&engine, sound, heard)
        .map_err(|e| format!("Windows speech recognition isn't working: {}", e.message()))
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

fn recognize(
    engine: &ISpObjectToken,
    sound: Receiver<Vec<i16>>,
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
            incoming: Mutex::new((sound, Vec::new())),
            position: AtomicU64::new(0),
        }
        .into();
        recognizer.SetInput(&stream, true)?;

        let context = recognizer.CreateRecoContext()?;
        context.SetNotifyWin32Event()?;
        // SAPI refuses a set of events without its two reserved ones.
        let events = [SPEI_RECOGNITION, SPEI_END_SR_STREAM, SPEI_RESERVED1, SPEI_RESERVED2]
            .iter()
            .fold(0u64, |all, event| all | 1 << event.0);
        context.SetInterest(events, events)?;

        let mut status = SPRECOGNIZERSTATUS::default();
        recognizer.GetStatus(&mut status)?;
        let grammar = context.CreateGrammar(0)?;
        grammar.ResetGrammar(status.aLangID[0])?;
        add_rule(&grammar, COMMAND, &["metal clip that"])?;
        add_rule(&grammar, COMMAND_AFTER_TALK, &["* metal clip that"])?;
        add_rule(&grammar, DECOY, &DECOYS)?;
        add_rule(&grammar, DECOY_AFTER_TALK, &DECOYS.map(|d| format!("* {d}")))?;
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
                id if id == SPEI_RECOGNITION.0 => {
                    let result = ISpRecoResult::from_raw(event.lParam.0 as *mut _);
                    let phrase = result.GetPhrase()?;
                    let (rule, confidence) =
                        ((*phrase).Base.Rule.ulId, (*phrase).Base.Rule.SREngineConfidence);
                    CoTaskMemFree(Some(phrase.cast()));
                    let after_talk = rule == COMMAND_AFTER_TALK && confidence >= MIN_AFTER_TALK;
                    if rule == COMMAND || after_talk {
                        heard(confidence);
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

/// The sound, as the stream SAPI reads its input from. SAPI does so on a thread of its own.
#[implement(ISpStreamFormat)]
struct MicStream {
    /// What has yet to arrive, and what's left over from the last read.
    incoming: Mutex<(Receiver<Vec<i16>>, Vec<u8>)>,
    position: AtomicU64,
}

impl ISequentialStream_Impl for MicStream_Impl {
    /// Waits for enough sound: a short read means the stream has ended.
    fn Read(&self, out: *mut core::ffi::c_void, size: u32, read: *mut u32) -> HRESULT {
        let mut incoming = self.incoming.lock().unwrap();
        let (sound, left) = &mut *incoming;
        while left.len() < size as usize {
            let Ok(samples) = sound.recv() else {
                break;
            };
            left.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        }
        let count = left.len().min(size as usize);
        unsafe {
            std::ptr::copy_nonoverlapping(left.as_ptr(), out.cast(), count);
            if !read.is_null() {
                *read = count as u32;
            }
        }
        left.drain(..count);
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
                nSamplesPerSec: SAMPLE_RATE,
                nAvgBytesPerSec: SAMPLE_RATE * 2,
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
