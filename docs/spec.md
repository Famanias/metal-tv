# Metal TV v1 — Architecture & Product Specification

> **Status:** Locked v1 Spec (audited via `ponytail-audit` — all 13 Must-fix, Should-fix, and Nice-to-have findings resolved inline).
> **Target Repo:** `E:\orca\workspaces\metal-tv`
> **Target OS (v1):** Windows 10 (1903+) / Windows 11 (x64)
> **UI Visual Source of Truth:** `D:\downloads\metal tv\*.png` (6 locked reference screens)
> **Related Plan:** [plan.md](./plan.md)

---

## 1. Product Overview & Non-Goals

**Metal TV** (working name) is an open-source, local-first, zero-bloat Windows desktop game clipping and recording tool built in pure Rust (`egui` / `eframe` UI + headless Rust capture daemon + bundled FFmpeg).

### Core Goals
- **Instant & lightweight:** UI opens in `< 300 ms`, steady-state UI RAM `~15–35 MB` (via `eframe` `glow` backend, avoiding `wgpu` binary/RAM bloat), zero Electron / WebView2, zero background telemetry.
- **Anti-cheat safe:** Pure Windows Graphics Capture (WGC) + WASAPI audio. **Zero DLL injection, zero DXGI/Vulkan/OpenGL/OpenXR hooks, zero `WH_KEYBOARD_LL` hooks.**
- **Zero SSD wear during idle gaming:** Rolling Instant Replay buffer (default `2 min`) holds hardware-encoded fragmented MP4 chunks strictly in RAM; disk writes happen only when the user saves a clip or starts a full-session recording.
- **Two independent audio tracks:** Separate **Game Audio** (WASAPI loopback) and **Microphone** (WASAPI input) tracks stored independently in every clip so levels/mutes adjust live in the viewer and before export.
- **Local-first Prep & Share:** Compress to exact target sizes (`10 MB / 25 MB / 50 MB / 100 MB` or `Original`), copy the actual `.mp4` file directly to the Windows clipboard (`CF_HDROP`), reveal in Explorer, or launch a platform's web uploader — zero accounts, zero cloud servers.

### Strictly Out of Scope for v1
- AI agent support, watched outboxes, or scheduled auto-uploads
- Cloud hosting, user accounts, databases, telemetry, ads, watermarks, paywalls, or "Pro" upsells
- DLL / graphics API hook injection, VR/OpenXR/OpenVR, OCR/speech/game-event auto-clipping (game events were added later: see [auto-clipping.md](auto-clipping.md))
- Discord / per-app WASAPI audio isolation (deferred to v2; architecture keeps audio track list extensible)
- Auto-updater

### Trademark & FFmpeg Licensing Notes
1. **Working Name:** "Metal TV" is a working title. All brand strings (`APP_NAME`, `SAVE_DIR_NAME`, `IPC_PIPE_NAME`, `DAEMON_MUTEX_NAME`, `APPDATA_DIR_NAME`) are centralized in `crates/metal-core/src/brand.rs` so renaming before public release is a single-file change.
2. **FFmpeg Licensing (LGPL/GPL Compliance):**
   - Metal TV's Rust crates are licensed **MIT** and invoke `ffmpeg.exe` / `ffprobe.exe` strictly out-of-process via CLI/pipes (never statically or dynamically linked into Rust binaries).
   - **Recommended release packaging:** Bundle an **LGPL Windows build of FFmpeg** (compiled without `--enable-gpl`, providing `h264_nvenc`, `h264_amf`, `h264_qsv`, `h264_mf`, `aac`, `aac_mf`, and `libopenh264` software fallback) together with the LGPLv2.1 license text and source offer. This preserves MIT + LGPL distribution cleanliness.
   - **Developer / user-supplied FFmpeg:** `metal-ffmpeg` also supports user-installed GPL builds (e.g., Gyan.dev full build with `libx264`). If a release ever redistributes a GPL FFmpeg build directly, the bundle must ship under GPLv3 with the FFmpeg source offer.
   - **Binary discovery order:** (1) `<exe_dir>\ffmpeg\ffmpeg.exe` (bundled), (2) `config.ffmpeg_path` override, (3) `PATH` lookup (`ffmpeg.exe`). Same order for `ffprobe.exe`.

---

## 2. Technical Architecture

### 2.1 Workspace & Crate Layout (5 Focused Workspace Members)

```text
E:\orca\workspaces\metal-tv\
├── Cargo.toml                     # Workspace manifest (resolver = "2", edition = "2021", rust-version = "1.85")
├── docs/
│   ├── ui-google-flow-prompts.md  # Existing visual prompts
│   ├── spec.md                    # This locked v1 specification
│   └── plan.md                    # Ordered implementation plan for forge
├── assets/
│   ├── fonts/                     # OFL Inter (Regular/Medium/SemiBold) & JetBrainsMono (Regular/Medium)
│   └── games.json                 # Bundled local known-games list (~250+ exe names -> display titles)
└── crates/
    ├── metal-core/                # Shared types, brand constants, config.toml, traits, IPC schema,
    │                              # games DB, library scanner/cache, bitrate & preset math, sanitizer
    ├── metal-ffmpeg/              # Out-of-process FFmpeg/FFprobe wrapper, Win32 Job Object guard,
    │                              # encoder prober, fMP4 box parser, trim/compress exporter,
    │                              # streaming preview video+audio decoder, thumbnails/waveforms
    ├── metal-daemon/              # Headless Windows capture daemon (WGC, WASAPI dual-track,
    │                              # RAM replay ring, MKV full-session recorder, game detector +
    │                              # RegisterHotKey shared Win32 message thread, Named Pipe IPC server)
    ├── metal-toast/               # Lightweight zero-GPU Win32 layered corner toast binary
    │                              # (tiny-skia + ab_glyph + UpdateLayeredWindow; standalone CLI testable)
    └── metal-ui/                  # Pure Rust egui/eframe (glow) desktop app (metal-tv.exe),
                                   # DWM rounded native chrome, tray icon, IPC client,
                                   # streaming dual-track preview player, Win32 CF_HDROP & Shell reveal
```

### 2.2 Cross-Platform & Future-Extensibility Traits (`crates/metal-core/src/traits.rs` & `models.rs`)

Concrete shared stream/config structs live in `metal-core/src/models.rs` so every crate shares identical types:

```rust
pub struct RawVideoFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub pts_us: u64,
}
pub type FrameReceiver = std::sync::mpsc::Receiver<RawVideoFrame>;

pub struct AudioChunk {
    pub pcm_s16le: Vec<u8>,
    pub pts_us: u64,
    pub peak_db: f32,
}
pub struct AudioStreamHandle {
    pub rx: std::sync::mpsc::Receiver<AudioChunk>,
    pub stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

pub struct VideoCaptureConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub encoder: HardwareEncoder,
    pub bitrate_kbps: u32,
}

pub struct AudioMixSettings {
    pub game_gain: f32,    // 0.0..=1.5
    pub game_muted: bool,
    pub mic_gain: f32,     // 0.0..=1.5
    pub mic_muted: bool,
}
```

Canonical `CaptureTarget` serialization (`"window:<hwnd_hex>"` / `"display:<hmonitor_hex>"`) is implemented via `CaptureTarget::to_id(&self) -> String` and `CaptureTarget::parse_id(s: &str) -> Result<Self>` in `models.rs` so UI, IPC, and Daemon never diverge.

Platform-agnostic traits (`crates/metal-core/src/traits.rs`):

```rust
pub trait CaptureBackend: Send {
    fn list_sources(&self) -> anyhow::Result<Vec<CaptureSourceInfo>>;
    fn start(&mut self, target: CaptureTarget, config: VideoCaptureConfig) -> anyhow::Result<FrameReceiver>;
    fn stop(&mut self) -> anyhow::Result<()>;
}

pub trait AudioCaptureBackend: Send {
    fn list_devices(&self) -> anyhow::Result<AudioDeviceList>;
    fn start_loopback(&mut self, device_id: Option<&str>) -> anyhow::Result<AudioStreamHandle>;
    fn start_input(&mut self, device_id: Option<&str>) -> anyhow::Result<AudioStreamHandle>;
}

pub trait EncoderBackend: Send + Sync {
    fn probe_available(&self) -> Vec<HardwareEncoder>;
    fn resolve(&self, preferred: EncoderPreference) -> HardwareEncoder;
}

pub trait ToastNotifier: Send + Sync {
    fn show(&self, toast: ToastPayload) -> anyhow::Result<()>;
}

pub trait ShareTarget: Send + Sync {
    fn id(&self) -> PlatformId;
    fn preset(&self) -> PlatformPreset;
    fn web_upload_url(&self) -> &'static str;
    // Future OAuth plugins can implement direct upload methods without changing UI flows.
}
```

### 2.3 COM Threading Model (Windows Safety Invariant)
- **`metal-daemon` capture/audio worker threads:** Initialize MTA (`CoInitializeEx(None, COINIT_MULTITHREADED)`) for WGC (`Windows.Graphics.Capture`) and WASAPI.
- **`metal-ui` main thread:** Remains STA (owned by `eframe`/`winit`) so Windows Shell APIs (`SHOpenFolderAndSelectItems`, `IFileOpenDialog`), `CF_HDROP` clipboard, and `tray-icon` never fail with `RPC_E_CHANGED_MODE`.

### 2.4 Capture, Audio Sync & RAM Replay Buffer Pipeline (`metal-daemon`)

#### Video Capture (Windows Graphics Capture)
- Uses `windows` crate (`Windows.Graphics.Capture` + D3D11 device + `Direct3D11CaptureFramePool::CreateFreeThreaded`).
- Supports `CaptureTarget::Window(hwnd)` via `IGraphicsCaptureItemInterop::CreateForWindow` and `CaptureTarget::Display(hmonitor)` via `CreateForMonitor`.
- Checks `IsIconic(hwnd)` before calling `CreateForWindow` (minimized windows return `E_INVALIDARG`; defer attach until restored).
- Disables the Windows yellow capture border when supported (`session.SetIsBorderRequired(false)` on Windows 11 22000+; gracefully ignores `E_ACCESSDENIED`/unsupported on Windows 10).
- **Fixed-Resolution CFR Normalization (Prevents Resize/Alt-Tab Crashes):**
  - Captured WGC surfaces are GPU-blitted via D3D11 `ID3D11VideoProcessor` (with CPU bilinear BGRA fallback for virtual/headless adapters) into a fixed-size output texture matching `config.resolution` (default `1920x1080`, configurable `1280x720`, `1920x1080`, `2560x1440`) with black letterboxing if aspect ratio differs.
  - A monotonic `Instant` frame pacer ticks at `config.fps` (default `60`, configurable `30` / `60`), repeating the last valid frame if the game drops frames or minimizes. FFmpeg ALWAYS receives constant-resolution, constant-frame-rate BGRA frames.

#### Audio Capture (WASAPI Dual-Track + Silence Pacing)
- **Track 1 (Game Audio):** WASAPI loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) on the selected output endpoint (or system default render device).
- **Track 2 (Microphone):** WASAPI capture on the selected input endpoint (or system default capture device; `None` disables mic capture while pumping silence so 2-track schema remains consistent).
- Both capture loops resample/convert device mix formats (`f32`/`i16`, any sample rate/channels) into canonical **`48000 Hz`, stereo (`2ch`), `s16le` PCM** (`1920 bytes` per `10 ms` tick).
- **Silence Pacing (Solves WASAPI Loopback Drift):** Windows WASAPI loopback emits zero packets during silence. Both audio pumps pace against `session_epoch: Instant`, emitting exact `10 ms` (`480`-frame) chunks continuously — draining WASAPI packets when available and zero-filling silence on `AUDCLNT_BUFFERFLAGS_SILENT`, silence gaps, or `AUDCLNT_E_DEVICE_INVALIDATED` while attempting device re-open every `2s`.
- Computes instantaneous RMS/peak dB (`-60.0..=0.0 dB`) every `50 ms` and broadcasts `DaemonEvent::AudioLevels` only when a UI client subscribes (Settings open).

#### Feeding 3 Live Streams into FFmpeg on Windows (Deadlock-Free Named Pipes + Job Object)
- Each capture session creates 3 unique byte-mode Windows Named Pipes (`\\.\pipe\metal-tv-<pid>-<seq>-vid`, `-game`, `-mic`), DACL-restricted to the current user SID (`D:(A;;GA;;;OW)`).
- **Deadlock Prevention (Critical Windows/FFmpeg Invariant):**
  1. FFmpeg opens `-i` inputs sequentially and reads initial data from input 0 before opening input 1. Therefore, each pipe is served by its **own independent producer thread** with a 5-second overlapped `ConnectNamedPipe` timeout, and **starts writing immediately as soon as its own pipe connects** (never waiting on sibling pipes).
  2. Video pipe uses `nOutBufferSize = 1_048_576` (1 MiB) and a bounded drop-oldest channel (`capacity = 4` frames) so the WGC loop never blocks.
  3. Every FFmpeg input flag includes `-probesize 32 -analyzeduration 0 -thread_queue_size 64` BEFORE `-f rawvideo` / `-f s16le` so FFmpeg skips stream probing and opens all 3 pipes in `< 5 ms`.
- Every spawned `ffmpeg.exe` child uses `CREATE_NO_WINDOW` (`0x08000000`) and is immediately attached to a Win32 **Job Object** (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) so zero orphan `ffmpeg.exe` processes can survive a crash or forced kill.

#### Mode 1: Instant Replay RAM Ring Buffer
- Live FFmpeg command encodes WGC video + Track 1 (Game Audio) + Track 2 (Mic) with:
  - Forced 2-second keyframe interval: `-g <fps*2> -keyint_min <fps*2> -sc_threshold 0 -force_key_frames expr:gte(t,n_forced*2)`
  - Explicit dual audio tracks: `-map 0:v:0 -map 1:a:0 -map 2:a:0 -c:a aac -b:a 160k -metadata:s:a:0 title="Game Audio" -metadata:s:a:1 title="Microphone"`
  - Fragmented MP4 to `stdout`: `-f mp4 -movflags frag_keyframe+empty_moov+default_base_moof pipe:1`.
- `metal-daemon` parses the MP4 box stream (`Mp4FragmentParser`, supporting both 32-bit `size` and 64-bit `size == 1` extended `largesize` boxes):
  - Stores `ftyp` + `moov` once (`init_segment: Arc<Vec<u8>>`).
  - Buffers each `moof` + `mdat` pair as `MediaFragment { bytes: Arc<Vec<u8>>, duration_ms: u32 }` in a `VecDeque`.
  - Evicts oldest fragments when total duration exceeds `buffer_secs + 2` (default `120s`; configurable `30s / 60s / 120s / 300s`) **OR** when buffered bytes exceed hard RAM cap (`512 MiB` for `<= 2m`, `1024 MiB` for `5m`).
- **On `SaveReplay` (`F8` or UI trigger, debounced `1.5s`):**
  1. Check free disk space on save volume (`>= 500 MiB`); abort with error toast if low.
  2. Snapshot `init_segment` + all currently queued fragments (`< 2 ms`, zero capture pause). **Partial buffer support:** If the user hits `F8` after only `12s` of gameplay, flush those `12s` cleanly without error or blank padding.
  3. Async flush worker pipes snapshot into `ffmpeg -i pipe:0 -map 0 -c copy -fflags +genpts -avoid_negative_ts make_zero -movflags +faststart <save_dir>\.tmp\<name>.tmp.mp4` (rebases high `tfdt` offsets cleanly to `00:00.000`).
  4. Atomically rename `<tmp>.tmp.mp4` -> `<save_dir>\<sanitized_game>_<YYYYMMDD-HHMMSS>_clip.mp4`.
  5. Generate thumbnail (`.jpg`), update `library-cache.json`, broadcast `DaemonEvent::ClipSaved`, and launch `metal-toast.exe` (`Clip Saved`, `<m:ss> • <Game>`, hotkey `F8`).

#### Mode 2: Manual Full-Session Recording (`F9` or UI trigger)
- Captures WGC + WASAPI **once** per active target and fans frames/PCM to active sinks (Instant Replay Ring Sink and/or Full-Session MKV Sink), so saving a 2-minute highlight (`F8`) works even during a full-session recording (`F9`).
- Writes live session directly to `<save_dir>\.tmp\<sanitized_game>_<YYYYMMDD-HHMMSS>_session.mkv` (Matroska — resilient against sudden power loss).
- On startup, `metal-daemon` cleans stale `*.tmp.mp4` files older than 1 hour in `.tmp\` and automatically recovers/remuxes any leftover valid `.mkv` files into the library.
- On `StopRecording`: closes pipes cleanly -> remuxes `.mkv` -> `.mp4` (`-map 0 -c copy -movflags +faststart`) atomically into `<save_dir>\<sanitized_game>_<YYYYMMDD-HHMMSS>_session.mp4` -> deletes `.tmp` `.mkv` -> spawns `metal-toast.exe` (`Recording Saved`) -> emits `DaemonEvent::ClipSaved`.

### 2.5 Hardware Encoder Probing & Fallback (`metal-ffmpeg`)
- On daemon startup (and encoder preference changes), `EncoderProber` runs a real 1-frame null encode (`ffmpeg -hide_banner -loglevel error -f lavfi -i color=black:s=256x256:d=0.05:r=30 -frames:v 1 -c:v <enc> -f null -`, `3s` timeout) across `h264_nvenc` -> `h264_amf` -> `h264_qsv` -> `h264_mf` -> `libx264` -> `libopenh264`, caching verified working encoders in memory.
- If a hardware encoder fails mid-session (e.g., GPU driver reset), `metal-daemon` falls back to the next verified encoder and emits an error toast + IPC warning.

### 2.6 Foreground Game Detection & Global Hotkeys (Shared Win32 Message Thread)
- **Single Dedicated Win32 Message-Loop Thread (`GetMessageW`):** Hosts BOTH `SetWinEventHook(EVENT_SYSTEM_FOREGROUND, ..., WINEVENT_OUTOFCONTEXT)` AND `RegisterHotKey` (`WM_HOTKEY`), plus a `1000 ms` `SetTimer` for process-exit liveness checks, and exits cleanly on `PostThreadMessageW(WM_QUIT)`. (Avoids silent `SetWinEventHook` non-delivery when no message pump exists!)
- **Game Matching Rules (100% Local):**
  1. Read process executable basename (lowercased) from foreground `HWND`.
  2. Ignore denylisted system/productivity apps (`explorer.exe`, `metal-tv.exe`, `metal-daemon.exe`, `dwm.exe`, `shellexperiencehost.exe`, browsers, terminals, IDEs).
  3. Match bundled `assets/games.json` + optional `%LOCALAPPDATA%\MetalTV\games-custom.json` -> immediate match with canonical display title.
  4. **Borderless/Fullscreen Heuristic Fallback:** Window covers `>= 95%` of monitor rect AND process has loaded `d3d11.dll`, `d3d12.dll`, `vulkan-1.dll`, or `opengl32.dll` (checked read-only via `EnumProcessModules`) -> title from Win32 `FileDescription` or window title.
- **Alt-Tab Grace Window:** Keeps capturing occluded game `HWND` for **`30 seconds`** on alt-tab before going idle; debounces switches to a new game by `2 seconds`.
- **Global Hotkeys:** Defaults `F8` (Save Instant Replay) and `F9` (Start/Stop Full-Session Recording). Rebinding returns structured `HotkeyConflict` error if another app owns the key (`ERROR_HOTKEY_ALREADY_REGISTERED`).

### 2.7 Local IPC Contract (`\\.\pipe\metal-tv-ipc-v1`)
- **Transport:** Multi-instance Windows Named Pipe, newline-delimited JSON (NDJSON), DACL restricted to current user SID, max line length `1 MiB` (`1_048_576` bytes).
- **Single-Instance & Lifecycle:**
  - `metal-daemon.exe` holds `Local\MetalTVDaemonSingleInstance`.
  - `metal-tv.exe` connects on launch; on `ERROR_FILE_NOT_FOUND`, spawns `metal-daemon.exe` detached and retries with backoff (`50 ms` x 20).
  - Closing the `metal-tv.exe` window minimizes/hides to Windows system tray while `metal-daemon.exe` keeps capturing; tray menu provides `Open Metal TV`, `Save Replay (F8)`, `Start/Stop Recording (F9)`, and `Quit Metal TV`.

```rust
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcRequest {
    GetStatus,
    GetConfig,
    UpdateConfig { config: AppConfig },
    ListSources,
    SetCaptureSource { mode: CaptureMode, target_id: Option<String> },
    SaveReplay,
    StartRecording,
    StopRecording,
    ListAudioDevices,
    SubscribeLevels { enabled: bool },
    Ping,
    Shutdown,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcMessage {
    Response { id: u64, ok: bool, payload: serde_json::Value, error: Option<String> },
    Event { event: DaemonEvent },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum DaemonEvent {
    StatusChanged(DaemonStatus),
    ClipSaved(ClipMetadata),
    AudioLevels { game_db: f32, mic_db: f32 },
    Warning { code: String, message: String },
    Error { code: String, message: String },
}
```

### 2.8 Clip Library Storage, Index & Manual Cleanup
- **Source of Truth:** Local folder `config.save_dir` (default `%USERPROFILE%\Videos\MetalTV`). Zero SQLite dependency.
- **Filename Convention:** `<SanitizedGame>_<YYYYMMDD-HHMMSS>_<clip|session>.mp4` (sanitizes Windows reserved names `CON/PRN/AUX/NUL/COM1..9/LPT1..9`, illegal chars `<>:"/\|?*`, trailing dots/spaces, max 64 chars).
- **Subfolders Excluded from Main Grid:** `<save_dir>\exports\` (compressed/shared outputs) and `<save_dir>\.tmp\` (in-flight recordings/atomic writes).
- **Metadata & Thumbnail Cache:** `%LOCALAPPDATA%\MetalTV\library-cache.json` (keyed by `(path, mtime_unix, size_bytes)`) + `%LOCALAPPDATA%\MetalTV\thumbs\<blake3_16>.jpg` (`320x180` JPEG).
- **No Auto-Delete:** Disk usage indicator displays total bytes of `save_dir`; clicking opens a **Storage & Cleanup** modal with breakdown (`Clips`, `Sessions`, `Exports`, `Corrupt/Unreadable`), `Open Folder`, and manual delete actions with explicit confirmation.

### 2.9 Streaming Preview Player, Quick Trim & Target-Size Compressor

#### Streaming Preview Player (Bounded `< 4 MB` RAM Even on Multi-Hour Sessions)
- **Video Stream:** `ffmpeg -ss <seek> -i <clip> -vf scale=w=min(iw\,1280):h=-2 -f rawvideo -pix_fmt rgba pipe:1` -> bounded 4-frame channel -> single reused `egui::TextureHandle`.
- **Streaming Dual-Track Audio Mixer (Never Loads Whole Session Into RAM):**
  - Single FFmpeg audio process streams 48 kHz `f32le` PCM into a bounded 2-second ring buffer (`< 1.5 MB` RAM regardless of whether clip is 30 seconds or 3 hours!):
    - For 2-track clips: `-ss <seek> -i <clip> -filter_complex "[0:a:0][0:a:1]amerge=inputs=2[aout]" -map "[aout]" -f f32le -ar 48000 -ac 4 pipe:1` (interleaved `[game_L, game_R, mic_L, mic_R]`, sample-accurate sync!).
    - For 1-track clips: `-ss <seek> -i <clip> -map 0:a:0 -f f32le -ar 48000 -ac 2 pipe:1`.
  - `cpal` WASAPI shared output callback mixes `[game_L * g_gain + mic_L * m_gain, game_R * g_gain + mic_R * m_gain]` (soft-clamped to `-1.0..=1.0`) in real time using `AtomicU32` gain/mute parameters and updates live peak dB atomics for both segmented LED meters (`Game Audio` and `Microphone`).
- **Scrubbing, Frame Step & Timeline Assets:** Seeking restarts both lightweight pipes at `-ss <seek>` (`< 100 ms`). Async one-shot FFmpeg pass generates 10 filmstrip micro-thumbnails + 200 normalized waveform amplitude bars cached per clip.

#### Quick Trim & Target-Size Compression
- **`Save Trim` (Track-Preserving Cut):** Trims `[trim_start, trim_end]` (enforcing `>= 0.5s`), preserves **both independent audio tracks** (`-map 0:v:0 -map 0:a:0 -map 0:a:1?`), encodes frame-accurately at source quality into `.tmp\<name>_trim.tmp.mp4`, and atomically renames into `save_dir` as a new clip (never overwrites original).
- **`Compress & Copy Video` / `Prep & Share` (Single-Mix Target-Size Export):**
  - Applies `[trim_start, trim_end]` and bakes `AudioMixSettings` (`game_gain`/`game_muted` + `mic_gain`/`mic_muted`) into a single universally compatible stereo AAC track (`amix=inputs=2:duration=first:normalize=0`, or single active track if one muted).
  - **`TargetSizePreset`:** `Mb10 | Mb25 | Mb50 | Mb100 | Original`.
  - For `Original` (YouTube default): high-quality CQ/CRF encode (`-cq 20` / `-crf 20`) at source resolution/FPS with `-movflags +faststart`.
  - For `Mb10 | Mb25 | Mb50 | Mb100` (`compute_target_bitrate` in `metal-core`):
    - `budget_bytes = (target_mb as f64 * 1_000_000.0) * 0.93` (7% safety margin ensures strict compliance under both decimal `MB` and binary `MiB` limits).
    - `total_bps = (budget_bytes * 8.0) / duration_secs.max(0.5)`.
    - Adaptive audio bitrate: `128_000` if `total_bps >= 900_000`; `96_000` if `>= 500_000`; else `64_000`.
    - `video_bps = total_bps - audio_bps`. If `video_bps < 150_000`, return `Err(BitrateError::TargetSizeImpossible)` and display inline error: `"Trim clip shorter or choose a larger target size."`
    - Adaptive resolution guardrail: `>= 1_800_000` -> source (up to `1080p60`); `1_200_000..1_800_000` -> `720p60`; `800_000..1_200_000` -> `720p30`; `< 800_000` -> `480p30`.
    - Post-encode size guard: if actual output exceeds `target_mb * 1_000_000` bytes (VBR overshoot), automatically retry once at `0.85 * video_bps`.

### 2.10 Local-First Prep & Share (Zero Backend)

| Platform | Default Target Limit | Default Scale / Hint | Web Uploader URL |
| --- | --- | --- | --- |
| **Discord** | `Mb25` (`Mb10 / Mb25 / Mb50 / Mb100`) | `1080p60` (adaptive downscale if needed) | `https://discord.com/app` |
| **TikTok** | `Mb100` | `1080p` (`<= 60fps`) | `https://www.tiktok.com/upload` |
| **X** | `Mb50` (`140s` duration warning if longer) | `1080p60` | `https://x.com/compose/post` |
| **Facebook** | `Mb100` | `1080p60` | `https://www.facebook.com/` |
| **YouTube** | `Original` (or selected MB cap) | Source resolution/FPS | `https://studio.youtube.com/` |

- **`Compress & Copy Video`:** Encodes to `<save_dir>\exports\<slug>_<platform>.mp4` (atomic rename), updates inline progress bar on button, copies absolute path to Windows clipboard via **`CF_HDROP`** (`DROPFILES { pFiles: 20, fWide: 1 }` + UTF-16LE path + `\0\0`), and shows inline `Copied MP4 to clipboard` confirmation.
- **`Reveal in Explorer`:** Win32 `SHOpenFolderAndSelectItems` (safe on commas, spaces, Unicode).
- **`Open Web Uploader`:** Validates `https://` scheme strictly, then calls Win32 `ShellExecuteW`.

---

## 3. UX / UI & Motion Specification (Anchored to `D:\downloads\metal tv`)

Every token, proportion, and screen state maps directly to the 6 approved reference renders in `D:\downloads\metal tv\*.png`.

### 3.1 Design Tokens (`crates/metal-ui/src/theme.rs`)

| Token | Value | Usage |
| --- | --- | --- |
| `BG_CANVAS` | `#0E0F12` | Main app background, settings canvas |
| `BG_TITLEBAR` | `#121419` | `40px` custom window titlebar, Settings sidebar, modal summary box |
| `BG_SURFACE` | `#16181D` | Clip cards, timeline panel, audio/export dock panels, modals, empty-state card |
| `BG_CONTROL` | `#1E2128` | Inputs, dropdowns, pills, keycaps, slider troughs, inactive buttons |
| `BORDER_DEFAULT` | `#262A33` | `1px` crisp structural hairline borders & dividers |
| `BORDER_ACTIVE` | `#343A46` | Hovered control borders, modal outer hairline, secondary button outline |
| `TEXT_PRIMARY` | `#F1F3F5` | Headings, clip titles, primary dark-surface labels, active nav |
| `TEXT_SECONDARY` | `#939BA8` | Metadata, subtitles, inactive tabs, helper text |
| `TEXT_MUTED` | `#5E6673` | Placeholders, version footer, `0 B used` empty state |
| `ACCENT_AMBER` | `#F59E0B` | Primary CTAs, active tabs/pills, trim handles, active borders, replay toggle |
| `ACCENT_AMBER_HOVER` | `#FBBF24` | Primary button hover |
| `ACCENT_AMBER_TINT` | `rgba(245,158,11,0.14)` | Selected pill/card subtle warm tint |
| `TEXT_ON_AMBER` | `#0E0F12` | Bold dark text inside solid amber buttons |
| `STATUS_LIVE` | `#22C55E` | Live Replay Active dot, live audio meter green segments |
| `STATUS_ERROR` | `#EF4444` | **Reserved strictly** for errors, destructive delete confirmation, and active Recording tally dot |
| `RADIUS_WINDOW` | `8px` | Native DWM rounded window (`DWMWA_WINDOW_CORNER_PREFERENCE`), modals, empty-state card |
| `RADIUS_CARD` | `6px` | Clip cards, docked panels, toast card, platform tiles |
| `RADIUS_CONTROL` | `4px` | Buttons, inputs, status pills, keycaps, segment controls |

### 3.2 Fonts, Renderer & Native Window Chrome
- **Renderer:** `eframe` with default **`glow` backend** (fast builds, `~6 MB` exe, `~15–35 MB` RAM).
- **Frameless Opaque Window + Native Win11 DWM Corners:** `with_decorations(false)` + `with_transparent(false)` + Win32 `DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND)` and `DWMWA_BORDER_COLOR = 0x00332A26` (`#262A33` in COLORREF BGR). Crisp `8px` corners, native Windows 11 Snap Layouts, zero alpha-swapchain resize flicker. Default `1280x760`, minimum `1024x640`.
- **Fonts:** Embed OFL `Inter` (`Regular`, `Medium`, `SemiBold`) and `JetBrains Mono` (`Regular`, `Medium`) from `assets/fonts/` via `egui::FontDefinitions` (verified at build/test via `ab_glyph`). Fallback to Windows system `Segoe UI` + `Cascadia Mono` only if font loading ever fails.
- **Icons:** Crisp `1.5px` stroke monochrome vector icons drawn cleanly via `egui::Painter` (`16px` toolbar, `14px` inline, `20px` aperture emblem, `24px` platform glyphs).

### 3.3 Screen-by-Screen Layout & Reference Corrections

1. **Screen 1 — Main Clip Library (`Main Clip Library (Home View).png`):**
   - **Titlebar (`40px`, `#121419`):** Aperture emblem + `METAL TV` | Live Daemon Status Pill (`● Replay Active • <Game> (2m RAM)` green `#22C55E`; or `● Recording • <mm:ss>` red `#EF4444`; or `● Waiting for game • Replay Ready` amber `#F59E0B`) + `Auto-Detect ▾` source & `Start/Stop Recording` quick popover | Settings gear button + custom `—` / `□` / `×` controls.
   - **Sub-header Toolbar:** Search input (`Search clips or games...`) + Segmented tabs (`All` / `Clips` / `Sessions`) + `All Games ▾` dropdown | Grid/List toggle + clickable Storage indicator (`Videos\MetalTV` + `14.6 GB` + `3px` amber fill bar opening Storage Cleanup modal).
   - **Grid / List:** Responsive 3-col grid (`>= 1100px`) or 2-col (`< 1100px`) with `16px` gaps; List toggle switches to compact metadata table. Card anatomy: 16:9 thumbnail, top-left `CLIP` (dark) or `SESSION` (amber tint) badge, bottom-right monospace duration, 2-line footer (`Game Title` + `54.1 MB • Today 21:14`). Right-click context menu: `Open in Viewer`, `Prep & Share`, `Reveal in Explorer`, `Delete Clip...`.

2. **Screen 2 — Clip Viewer + Quick Trim + Compressor (`Clip Viewer + Quick Trim + Compressor.png`):**
   - **Titlebar:** `← Library` | vertical divider | Bold game title + monospace `1080p60 • 54.1 MB • 02:00` | Trash delete button + Settings gear + Window controls.
   - **Preview Viewport:** Centered 16:9 video frame in `#090A0C` well (`6px` radius, `1px #262A33`) with attached `#16181D` transport bar: Play/Pause (`Space`), Frame Back (`◀|`, `Left`), Frame Forward (`|▶`, `Right`), Loop toggle (`L`), right-aligned monospace `00:24.4 / 01:18.2 (53.8s trimmed)`.
   - **Quick Trim Timeline:** `#16181D` panel with `#1E2128` filmstrip + audio waveform, dual `#F59E0B` drag handles (`>= 0.5s` min range, `I`/`O` hotkeys), dimmed outside masks, `1.5px #F1F3F5` playhead with triangle cap.
   - **Lower 2-Column Dock (`50/50` split):**
     - Left (`AUDIO TRACKS`): `Game Audio` + `Microphone` rows (mute icon, amber slider `0..=150%`, monospace `%`, 24-segment green-to-amber live LED meter).
     - Right (`COMPRESS & EXPORT`): `10 MB` / `25 MB` / `50 MB` / `100 MB` pills, live estimate readout (`Est. 23.8 MB • NVENC H.264 • 1080p60`), `Save Trim` outline button + solid amber `Prep & Share` button.

3. **Screen 3 — Prep & Share Modal (`Prep and Share Sheet or Panel.png`):**
   - Centered `#16181D` modal (`8px` radius, `1px #343A46`) over `rgba(9,10,12,0.68)` scrim on whichever view opened it; `Esc` / `×` closes.
   - **Reference Copy Correction:** Section heading reads **`OUTPUT SUMMARY`** (never `"OUTPUT SUMMARY CARD"` from the reference render artifact).
   - **Sections:** Header (`Prep & Share` + `<Game> • <m:ss> trimmed • Local export only`) -> `TARGET PLATFORM` (5 equal tiles: `Discord / 25 MB`, `TikTok / 1080p`, `X / 140s`, `Facebook / 1080p`, `YouTube / Original`) -> `OUTPUT SUMMARY` (`#121419` box: `Target Limit` including `Orig` option, `Estimated Output`, `Local File`) -> `ONE-CLICK LOCAL ACTIONS` (full-width amber `Compress & Copy Video` + `Copies encoded MP4 directly to Windows clipboard` caption + equal `Reveal in Explorer` and `Open Web Uploader` outline buttons).

4. **Screen 4 — Capture Source & Settings View (`Capture Source & Settings View.png`):**
   - **Titlebar:** Aperture mark + `← Library` + `Settings` | `● Daemon Idle • Ready` + Window controls.
   - **Left Rail (`180px`, `#121419`):** `Capture & Video`, `Audio Tracks`, `Hotkeys`, `Storage` (scroll-to-section navigation) + bottom footer `Metal TV v0.1.0 • MIT`.
   - **Right Canvas (`#0E0F12`):** 4 grouped `#16181D` cards: `CAPTURE SOURCE`, `INSTANT REPLAY & VIDEO` (toggle, `30s/1m/2m/5m` pills + live RAM estimate, Resolution/FPS + Encoder dropdowns), `AUDIO DEVICES (SEPARATE TRACKS)` (Game + Mic dropdowns + live green level bars via `SubscribeLevels`), `HOTKEYS & STORAGE` (click-to-rebind `F8`/`F9` keycaps, `Save Folder` + `Browse` + `Manage Disk Usage...`).

5. **Screen 5 — Lightweight In-Game Corner Toast (`Lightweight In-Game Corner Toast Overlay.png`):**
   - Standalone `metal-toast.exe` (`tiny-skia` + `ab_glyph` + Win32 `UpdateLayeredWindow`, zero GPU context, `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`).
   - `312x60` logical px scaled by active game monitor DPI (`MonitorFromWindow` + `GetDpiForMonitor`), `18px` top-right margin, `#0E0F12` fill, `6px` radius, `1px #2E3440` border, `3px` left bar (`#F59E0B` Clip Saved / `#EF4444` Recording Started or Error), `#16181D` icon badge, bold title, monospace subtitle, right keycap badge.
   - Motion: `140 ms` slide/fade-in -> `3.2s` hold -> `180 ms` fade-out -> exit `0`.

6. **Screen 6 — Empty State (`Empty State First Launch.png`):**
   - Identical titlebar (`● Waiting for game • Replay Ready (2m RAM)` amber dot) + quiet toolbar (`Videos\MetalTV • 0 B used`).
   - Centered `#16181D` card (`max-width: 440px`, `8px` radius, `1px #262A33`): `48px` `#1E2128` icon box, `No clips yet`, concise 2-line copy, hotkey pill (`Save last 2 minutes anytime with [F8]`), solid amber `Pick Window / Display` + outline `Capture Settings`.

### 3.4 Component States & Error Handling
- All interactive controls define explicit Default, Hover (`BORDER_ACTIVE` / `ACCENT_AMBER_HOVER`), Active, Focus (`1.5px #F59E0B` ring), Disabled (`0.45` alpha), and Loading/Error states.
- Actionable banners for: Daemon disconnected (`Start Daemon` button), FFmpeg missing (shows discovery paths), Hotkey conflict (inline `#EF4444` text), Low disk space (`< 500 MiB`), Export failure (inline error + expandable FFmpeg stderr tail).

---

## 4. Verification & Acceptance Criteria (`gauntlet` QA Gate)

1. **Clean Build & Static Checks:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build --workspace --release` — **0 warnings, 100% tests passing**.
2. **Automated Integration Proof:**
   - `metal-core`: filename sanitizer, bitrate math (`10/25/50/100 MB` + `Original` + impossible-size error), IPC NDJSON + 1 MiB cap, `CaptureTarget` ID round-trip, library cache invalidation & `.tmp`/`exports` exclusion.
   - `metal-ffmpeg`: real local FFmpeg encoder probe, 64-bit fMP4 parser, `tfdt` rebase flush (`start_time < 0.25s`, 2 audio tracks), `Save Trim` (2 audio tracks preserved), `Compress & Copy` (`output_bytes <= target_bytes`, 1 mixed track), streaming video + 4ch audio preview decoder, thumbnail + filmstrip/waveform generation.
   - `metal-daemon`: RAM ring duration/byte eviction + partial-buffer flush, silence-paced WASAPI 48 kHz continuity on silence & disconnect, game detector 30s alt-tab grace & 2s debounce, Named Pipe IPC round-trip.
   - `metal-toast`: `--dump-png` pixel/alpha/accent check + live CLI run exit `0` without focus steal.
   - `metal-ui`: `CF_HDROP` UTF-16 encoding on commas/spaces/Unicode, HTTPS-only URL guard, dual-track live mixer math, trim clamping.
3. **Visual & Runtime QA (Screenshots Required):**
   - Capture real screenshots of all 6 screens (Empty State, Main Clip Library, Clip Viewer + Quick Trim, Prep & Share Modal, Capture Source & Settings, and In-Game Corner Toast) and compare against `D:\downloads\metal tv\*.png` at `1280x760` and `1024x640`.
   - Confirm steady-state idle RAM (`metal-tv.exe <= 45 MB`, `metal-daemon.exe <= 25 MB` idle) and zero orphan `ffmpeg.exe` processes after shutdown.

---

## 5. `ponytail-audit` Log (All 13 Findings Resolved Inline)

- **Must fix #1 (Windows FFmpeg 3-pipe probe deadlock):** Resolved via independent per-pipe producer threads, 1 MiB video pipe buffer, drop-oldest video queue, and `-probesize 32 -analyzeduration 0 -thread_queue_size 64` (§2.4).
- **Must fix #2 (`SetWinEventHook` silently never firing without message loop):** Resolved by hosting `SetWinEventHook` + `RegisterHotKey` + 1s `SetTimer` on one dedicated Win32 `GetMessageW` thread (§2.6).
- **Must fix #3 (Undefined `FrameReceiver`, `AudioStreamHandle`, `AudioMixSettings`, `VideoCaptureConfig` across crates):** Defined concrete structs/type aliases in `metal-core/src/models.rs` (§2.2).
- **Must fix #4 (`~1.95 GB` RAM explosion decoding 42-minute full-session audio in preview):** Replaced full-file decode with a single streaming 4-channel `amerge` FFmpeg audio pipe into a bounded `< 1.5 MB` ring buffer (§2.9).
- **Must fix #5 (WinRT MTA vs Win32 Shell STA COM apartment conflict):** Locked MTA on `metal-daemon` capture workers and STA on `metal-ui` main thread, plus `IsIconic` guard before `CreateForWindow` (§2.3, §2.4).
- **Must fix #6 (WASAPI loopback silence A/V drift, fMP4 `tfdt` offset, WGC resize crash, orphan `ffmpeg.exe`, `explorer.exe /select,` comma bug):** Resolved via 10 ms silence pacing, `-fflags +genpts -avoid_negative_ts make_zero`, D3D11 fixed-res letterbox + CFR pacer, Win32 Job Object, and `SHOpenFolderAndSelectItems` (§2.4, §2.10).
- **Should fix #7 (Unverified hardware encoders & VBR overshoot):** Resolved via real 1-frame null-encode startup probe, 93% budget factor, adaptive downscale, and 1x `0.85x` retry guard (§2.5, §2.9).
- **Should fix #8 (`YouTube / Original` preset missing from target-size enum):** Added `TargetSizePreset::Original` with CQ/CRF path (§2.9, §2.10).
- **Should fix #9 (`eframe` transparent swapchain resize flicker & `wgpu` RAM bloat):** Locked `eframe` default `glow` backend + opaque swapchain + native Win11 `DWMWA_WINDOW_CORNER_PREFERENCE` (§3.2).
- **Should fix #10 (Reference render artifact `"OUTPUT SUMMARY CARD"`, missing UI Record toggle, stale `.tmp` cleanup):** Fixed heading to `"OUTPUT SUMMARY"`, added `Start/Stop Recording` in top-bar source popover, added startup `.tmp` stale-file cleanup + `.mkv` recovery (§2.4, §3.3).
- **Should fix #11 (`CaptureTarget` vs `target_id` IPC mismatch & offline font fallback):** Locked `CaptureTarget::to_id` / `parse_id` and font verification + Windows system fallback (§2.2, §3.2).
- **Nice to have #12 (Partial replay buffer flush `< 2m` & zero-GPU toast):** Explicitly supported partial-buffer flush (`< 2m`) and zero-GPU `metal-toast.exe` (§2.4, §3.3).
- **Nice to have #13 (Single-file brand constants & zero SQLite C-build bloat):** Centralized in `brand.rs`; filesystem + JSON metadata cache (§1, §2.8).
