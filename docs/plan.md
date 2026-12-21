# Metal TV v1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tasks marked `[PARALLEL Wave N]` modify disjoint files and may be executed concurrently once all earlier waves complete.

**Goal:** Build Metal TV v1 — a pure Rust Windows-only local-first game clipping desktop app (`egui`/`eframe` `glow` UI + headless WGC/WASAPI capture daemon + out-of-process FFmpeg pipeline + zero-GPU Win32 corner toast) matching all 6 locked UI references in `D:\downloads\metal tv`.

**Architecture:** Five-crate Cargo workspace (`metal-core`, `metal-ffmpeg`, `metal-daemon`, `metal-toast`, `metal-ui`). `metal-daemon.exe` captures video once via WGC (D3D11 fixed-resolution CFR blit) and dual audio tracks (Game Audio loopback + Microphone) via silence-paced WASAPI into an out-of-process FFmpeg pipeline protected by a Win32 Job Object and 3 deadlock-free named pipes (`-probesize 32 -analyzeduration 0`), keeping a 2-minute fragmented-MP4 replay ring strictly in RAM and writing full-session recordings to crash-resilient `.mkv`. `metal-tv.exe` talks to the daemon over a user-SID-scoped Windows Named Pipe (`\\.\pipe\metal-tv-ipc-v1`), renders the 6 dark carbon + molten amber screens in opaque DWM-rounded `eframe`/`egui`, streams bounded-RAM video + 4-channel dual-track audio during preview, trims/compresses to exact MB limits (or `Original`), and copies exported MP4s directly to the Windows clipboard (`CF_HDROP`).

**Tech Stack:** Rust 1.85+ (`edition = "2021"`), `windows` (0.58+ for WGC, D3D11, DWM, WASAPI, Named Pipes, Job Objects, `RegisterHotKey`, `SetWinEventHook`, Clipboard `CF_HDROP`, `SHOpenFolderAndSelectItems`, `IFileOpenDialog`, `UpdateLayeredWindow`), `eframe` / `egui` (0.31+, default `glow` backend), `cpal`, `tray-icon`, `tiny-skia` + `ab_glyph`, `serde` / `serde_json` / `toml`, `tokio`, `blake3`, `chrono`, `anyhow`, `tracing`, out-of-process `ffmpeg.exe` + `ffprobe.exe`.

**Spec:** [spec.md](./spec.md)

## Global Constraints

- **Isolated Git Worktree Always (Squad Rule #9):** Never commit or edit source code directly on `main`/`master`; after Task 1 initializes the repo, all code tasks execute strictly inside `E:\orca\workspaces\metal-tv-v1` on branch `feat/metal-tv-v1`.
- **Target OS & COM Threading:** Windows 10 (1903+) / Windows 11 x64 only in v1; `metal-daemon` capture/audio workers use COM MTA (`COINIT_MULTITHREADED`), while `metal-ui` main thread stays STA for Windows Shell / Clipboard / Tray APIs.
- **Anti-Cheat Safety:** Zero DLL injection, zero DXGI/Vulkan/OpenGL/OpenXR hooks, zero `WH_KEYBOARD_LL` hooks (use WGC + WASAPI + `RegisterHotKey` + `UpdateLayeredWindow`).
- **Out-of-Process FFmpeg:** Never link FFmpeg C libraries into Rust binaries; spawn `ffmpeg.exe`/`ffprobe.exe` with `CREATE_NO_WINDOW` (`0x08000000`) and attach to a Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).
- **Visual Source of Truth:** Match `D:\downloads\metal tv\*.png` exact palette (`#0E0F12`, `#121419`, `#16181D`, `#1E2128`, `#262A33`, `#343A46`, `#F1F3F5`, `#939BA8`, `#5E6673`, `#F59E0B`, `#22C55E`, `#EF4444` reserved strictly for errors/delete/active recording dot), native DWM rounded corners (`8px`), `6px`/`4px` inner radii, and corrected copy (`OUTPUT SUMMARY`, never `"OUTPUT SUMMARY CARD"`).
- **Single-File Brand Constants:** All user-facing names, pipe names, mutex names, and default folders come exclusively from `crates/metal-core/src/brand.rs`.
- **Zero Scope Creep:** No AI agents/outbox, no cloud/accounts/telemetry/ads/watermarks/Pro badges, no auto-delete, no Discord per-app audio, no auto-updater.
- **Proof From Real Execution (Squad Rule #2):** Every task closes with observed `cargo test` & `cargo clippy --workspace --all-targets -- -D warnings` output, and final QA closes with real screenshots of all 6 screens.

## Review Focus

1. **Filename sanitization on hostile/weird game titles** (`"CON"`, `"Game: Part 2 / Final?..."`, trailing dots/spaces, 200-char strings, `..\..`) — must always produce a safe Windows `.mp4` filename inside `save_dir` with zero path traversal. *(Pinned in Task 2)*
2. **Fragmented MP4 replay flush with 64-bit `largesize` boxes, partial `< 2m` buffers, and high `tfdt` offsets** (e.g., flushing 12s of buffer or flushing after 45m uptime) — parser must stay in sync and remuxed `.mp4` must start at `0.0s` with both audio tracks intact. *(Pinned in Task 3, Task 4 & Task 6)*
3. **Target-size compression under extreme durations, VBR overshoot, and `Original` mode** (`5m` clip -> `10 MB` adaptive downscale or `TargetSizeImpossible`, `10 MB` strict byte cap with `0.85x` retry, YouTube `Original` CQ/CRF path). *(Pinned in Task 2 & Task 4)*
4. **WASAPI loopback silence, USB mic unplug, and 3-pipe FFmpeg probe timing** — total silence or `AUDCLNT_E_DEVICE_INVALIDATED` must keep exact 48 kHz cadence; 3-pipe FFmpeg startup with `-probesize 32 -analyzeduration 0` must never deadlock. *(Pinned in Task 4 & Task 6)*
5. **Streaming dual-track preview on long sessions & Windows Shell special characters** — streaming 4-channel preview audio must stay bounded (`< 2 MB` RAM) on long clips, and `CF_HDROP` + `SHOpenFolderAndSelectItems` must handle spaces, commas, and Unicode (`Apex, Drift (日本語) 01.mp4`) without shell quoting bugs. *(Pinned in Task 4 & Task 9)*

---

## File Structure Map

- `Cargo.toml` — Workspace manifest (`resolver = "2"`, `edition = "2021"`, `rust-version = "1.85"`)
- `assets/games.json` — Bundled local known-games database (`exe` -> canonical display title)
- `assets/fonts/` — Embedded OFL `Inter` & `JetBrainsMono` TTF files
- `crates/metal-core/src/`
  - `lib.rs`, `brand.rs`, `sanitize.rs`, `models.rs`, `config.rs`, `traits.rs`, `ipc.rs`, `games.rs`, `bitrate.rs`, `library.rs`
- `crates/metal-ffmpeg/src/`
  - `lib.rs`, `discovery.rs`, `job_object.rs`, `probe.rs`, `fmp4.rs`, `pipeline.rs`, `export.rs`, `preview.rs`, `thumbnail.rs`
- `crates/metal-daemon/src/`
  - `main.rs`, `wgc.rs`, `wasapi.rs`, `pipe_feeder.rs`, `ring_buffer.rs`, `recorder.rs`, `win_events.rs`, `ipc_server.rs`
- `crates/metal-toast/src/`
  - `main.rs`, `render.rs`, `window.rs`
- `crates/metal-ui/src/`
  - `main.rs`, `app.rs`, `theme.rs`, `icons.rs`, `ipc_client.rs`, `tray.rs`, `win_shell.rs`, `audio_player.rs`, `qa_seed.rs`
  - `views/mod.rs`, `views/titlebar.rs`, `views/library.rs`, `views/empty_state.rs`, `views/viewer.rs`, `views/prep_share.rs`, `views/settings.rs`, `views/storage_modal.rs`

---

## Ordered Implementation Tasks

### Task 1: Repo Initialization, Isolated Worktree & Workspace Scaffold

**Wave:** Sequential (Bootstrap — must complete before all other tasks)

**Files:**
- Create (on `main` in `E:\orca\workspaces\metal-tv`): `.gitignore`
- Create (in isolated worktree `E:\orca\workspaces\metal-tv-v1`, branch `feat/metal-tv-v1`):
  - `Cargo.toml`
  - `assets/games.json`
  - `assets/fonts/` (`Inter-Regular.ttf`, `Inter-Medium.ttf`, `Inter-SemiBold.ttf`, `JetBrainsMono-Regular.ttf`, `JetBrainsMono-Medium.ttf` — OFL fonts; verified with `ab_glyph`, with system `Segoe UI`/`Cascadia Mono` runtime fallback if offline)
  - Minimal crate `Cargo.toml` + `src/lib.rs` or `src/main.rs` stubs for `metal-core`, `metal-ffmpeg`, `metal-daemon`, `metal-toast`, `metal-ui`

**Interfaces:**
- Produces: Clean Git repo on `main` (docs only) + isolated feature worktree `E:\orca\workspaces\metal-tv-v1` on `feat/metal-tv-v1` where `cargo check --workspace` exits `0`.

- [ ] **Step 1: Initialize Git repo & create isolated worktree (Squad Rule #9)**
  In `E:\orca\workspaces\metal-tv`:
  `git init -b main`; create `.gitignore` (`/target/`, `*.tmp.mp4`, `*.mkv`, `.env`); commit `docs/` + `.gitignore` on `main`; create isolated worktree `git worktree add -b feat/metal-tv-v1 E:\orca\workspaces\metal-tv-v1 main`.
  **All subsequent steps and tasks run strictly inside `E:\orca\workspaces\metal-tv-v1`.**

- [ ] **Step 2: Scaffold 5-crate workspace, `assets/games.json`, and OFL fonts**
  Configure root `Cargo.toml` (`resolver = "2"`, `edition = "2021"`, `eframe` with default `glow` feature — NO `wgpu`), `windows` 0.58+ with required WGC/D3D11/DWM/WASAPI/Shell/Security features. Populate `assets/games.json` (~250 common Windows PC games) and `assets/fonts/`.

- [ ] **Step 3: Verify workspace compiles cleanly**
  Run: `cargo check --workspace` in `E:\orca\workspaces\metal-tv-v1`
  Expected: PASS (`Finished dev profile`), exit code `0`.

- [ ] **Step 4: Commit**
  `git add . && git commit -m "chore: scaffold metal-tv 5-crate Rust workspace"`

---

### Task 2: `metal-core` — Brand Constants, Models, Traits, Config, Sanitizer, Bitrate Math, Games DB, IPC & Library Index

**Wave:** Sequential (Foundational crate consumed by all other crates)

**Files:**
- Create: `crates/metal-core/src/{brand.rs, sanitize.rs, models.rs, config.rs, traits.rs, ipc.rs, games.rs, bitrate.rs, library.rs}`
- Modify: `crates/metal-core/src/lib.rs`
- Test: `crates/metal-core/tests/core_tests.rs`

**Interfaces:**
- Consumes: `assets/games.json` via `include_str!("../../../assets/games.json")`
- Produces:
  - `brand::{APP_NAME, SAVE_DIR_NAME, IPC_PIPE_NAME, DAEMON_MUTEX_NAME, APPDATA_DIR_NAME}`
  - `sanitize::sanitize_filename(raw: &str) -> String`
  - `models::{RawVideoFrame, FrameReceiver, AudioChunk, AudioStreamHandle, VideoCaptureConfig, AudioMixSettings, ClipKind, ClipMetadata, AudioTrackInfo, CaptureMode, CaptureTarget (with to_id / parse_id), CaptureSourceInfo, AudioDeviceInfo, AudioDeviceList, DaemonState, DaemonStatus, HardwareEncoder, PlatformId, PlatformPreset, TargetSizePreset (Mb10|Mb25|Mb50|Mb100|Original), ToastKind, ToastPayload}`
  - `config::{AppConfig, ResolutionPreset, BufferLengthSecs, EncoderPreference}` with `AppConfig::load_or_default(path)` / `save_atomic(path)`
  - `traits::{CaptureBackend, AudioCaptureBackend, EncoderBackend, ToastNotifier, ShareTarget}`
  - `ipc::{IpcEnvelope, IpcRequest, IpcMessage, DaemonEvent, MAX_IPC_LINE_BYTES}`
  - `games::GameDatabase::{bundled, lookup_exe, is_ignored_exe}`
  - `bitrate::{CompressionPlan, BitrateError, compute_target_bitrate(duration_secs: f64, preset: TargetSizePreset, src_w: u32, src_h: u32, src_fps: u32) -> Result<CompressionPlan, BitrateError>}`
  - `library::{LibraryIndex, LibraryScanResult, DiskUsageBreakdown}`

- [ ] **Step 1: Write failing unit tests in `crates/metal-core/tests/core_tests.rs`**
  Cover:
  - `test_sanitize_filename_windows_reserved_and_illegal`: `"CON"` -> `"CON_clip"`, `"Game: Part 2 / Final?..."` -> `"Game_Part_2_Final"`, 200-char input `<= 64`, `""` -> `"Recording"`, `"..\\..\\evil"` has zero path separators.
  - `test_capture_target_id_roundtrip`: `Window(0x1204A0)` <-> `"window:001204a0"`, `Display(0x10001)` <-> `"display:00010001"`, invalid string returns `Err`.
  - `test_bitrate_presets_downscale_original_and_impossible`: 30s @ `Mb10` keeps `1080p60` (`est_bytes <= 9_400_000`); 300s @ `Mb10` downscales to `480p30` + `64 kbps`; 1800s @ `Mb10` returns `Err(BitrateError::TargetSizeImpossible)`; `Original` returns lossless/CQ plan keeping source dimensions.
  - `test_config_roundtrip_defaults`: `1080p60`, `buffer_secs == 120`, `F8`, `F9`, `save_dir` ends with `Videos\MetalTV`.
  - `test_ipc_ndjson_roundtrip_and_max_line`: round-trips all variants; rejects lines `> 1_048_576` bytes.
  - `test_library_scanner_excludes_exports_tmp_and_flags_zero_byte`: ignores `exports\` & `.tmp\`, flags `0`-byte `.mp4` as unreadable, invalidates cache entry when size/mtime changes.
  - `test_platform_presets_all_five`: verifies Discord, TikTok, X, Facebook, YouTube presets and `https://` uploader URLs.

- [ ] **Step 2: Run tests to verify failure**
  Run: `cargo test -p metal-core`
  Expected: FAIL.

- [ ] **Step 3: Implement all `metal-core` modules**
  Use atomic temp-file + `rename` writes for `config.toml` and `library-cache.json`. Keep `brand.rs` as the single source of brand strings.

- [ ] **Step 4: Verify tests & clippy pass**
  Run: `cargo test -p metal-core` and `cargo clippy -p metal-core --all-targets -- -D warnings`
  Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**
  `git add crates/metal-core assets/games.json && git commit -m "feat(core): add models, traits, config, IPC schema, bitrate math, sanitizer, and library index"`

---

### Task 3: `metal-ffmpeg` — Discovery, Win32 Job Object, Encoder Prober & fMP4 Fragment Parser

**Wave:** `[PARALLEL Wave 2]` (Disjoint from Task 5; depends on Task 2)

**Files:**
- Create: `crates/metal-ffmpeg/src/{discovery.rs, job_object.rs, probe.rs, fmp4.rs}`
- Modify: `crates/metal-ffmpeg/src/lib.rs`
- Test: `crates/metal-ffmpeg/tests/ffmpeg_core_tests.rs`

**Interfaces:**
- Consumes: `metal_core::{HardwareEncoder, EncoderPreference, AudioTrackInfo}`
- Produces:
  - `discovery::{FfmpegBinaries, FfmpegMissingError, discover_ffmpeg(config_override: Option<&Path>) -> Result<FfmpegBinaries, FfmpegMissingError>}`
  - `job_object::{ChildJobGuard, spawn_in_job(cmd: &mut Command) -> anyhow::Result<ChildJobGuard>}` (`CREATE_NO_WINDOW` + Win32 Job Object `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`)
  - `probe::{EncoderProber, MediaProbe, probe_media(bins: &FfmpegBinaries, path: &Path) -> anyhow::Result<MediaProbe>}`
  - `fmp4::{Mp4BoxHeader, Mp4Fragment, ParsedEvent, Mp4FragmentParser}` (handles 32-bit and 64-bit `size == 1` boxes across arbitrary read boundaries)

- [ ] **Step 1: Write failing tests in `crates/metal-ffmpeg/tests/ffmpeg_core_tests.rs`**
  - `test_discover_ffmpeg_finds_local_binary`: verifies `discover_ffmpeg(None)` finds `ffmpeg.exe` & `ffprobe.exe`.
  - `test_encoder_prober_verifies_real_encoder`: runs real 1-frame null encode probe and asserts `>= 1` working encoder returned.
  - `test_fmp4_parser_handles_32bit_and_64bit_largesize_split_chunks`: feeds synthetic `ftyp` + `moov` + `moof` + `mdat` (including `size == 1` 64-bit box header fed 3 bytes at a time) and asserts exact `InitSegment` + `Fragment` outputs.
  - `test_job_object_spawns_and_drops_cleanly`: spawns `ffmpeg -version` inside `ChildJobGuard`, verifies exit `0`.

- [ ] **Step 2: Run tests to verify failure**
  Run: `cargo test -p metal-ffmpeg`
  Expected: FAIL.

- [ ] **Step 3: Implement `discovery.rs`, `job_object.rs`, `probe.rs`, `fmp4.rs`**
  Attach every spawned child process to a Job Object before returning `ChildJobGuard`.

- [ ] **Step 4: Run tests & clippy**
  Run: `cargo test -p metal-ffmpeg` and `cargo clippy -p metal-ffmpeg --all-targets -- -D warnings`
  Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**
  `git add crates/metal-ffmpeg && git commit -m "feat(ffmpeg): add discovery, Job Object guard, encoder prober, and fMP4 parser"`

---

### Task 4: `metal-ffmpeg` — Capture Commands, Replay Flush, Trim/Compress Exporter, Streaming Preview Decoder & Thumbnails

**Wave:** Sequential after Task 3

**Files:**
- Create: `crates/metal-ffmpeg/src/{pipeline.rs, export.rs, preview.rs, thumbnail.rs}`
- Modify: `crates/metal-ffmpeg/src/lib.rs`
- Test: `crates/metal-ffmpeg/tests/export_and_preview_tests.rs`

**Interfaces:**
- Consumes: `metal_core::{CompressionPlan, AudioMixSettings, VideoCaptureConfig, TargetSizePreset}`, `metal_ffmpeg::{FfmpegBinaries, ChildJobGuard, MediaProbe, Mp4Fragment}`
- Produces:
  - `pipeline::{CapturePipePaths, build_replay_ffmpeg_cmd, build_session_mkv_ffmpeg_cmd, flush_fmp4_to_mp4, remux_mkv_to_mp4}` (includes `-probesize 32 -analyzeduration 0 -thread_queue_size 64` per pipe input)
  - `export::{ExportRequest, ExportProgress, ExportResult, save_trim_multitrack, compress_for_share}` (atomic `.tmp.mp4` -> `rename`, auto `0.85x` retry on VBR overshoot, CQ/CRF path for `TargetSizePreset::Original`)
  - `preview::{VideoFrameStream, StreamingAudioDecoder, AudioChannelLayout (StereoSingle | QuadDual)}` (bounded-RAM streaming video RGBA + streaming 4-channel `amerge` `f32le` audio decoder with seek support)
  - `thumbnail::{TimelineAssets, generate_thumbnail, generate_filmstrip_and_waveform}`

- [ ] **Step 1: Write failing real-FFmpeg tests in `crates/metal-ffmpeg/tests/export_and_preview_tests.rs`**
  Synthesize a real 4-second 2-track MP4 (`testsrc2` + `sine=440` + `sine=880`) in `tempdir`, then assert:
  - `test_fmp4_replay_flush_rebases_high_tfdt_to_zero`: encode with `setpts=PTS+300/TB` into fMP4, parse chunks, call `flush_fmp4_to_mp4`, assert `probe.start_time < 0.25`, `probe.audio_tracks.len() == 2`.
  - `test_save_trim_preserves_two_audio_tracks`: trim `1.0..3.0`, assert `1.8 <= duration <= 2.2` and `audio_tracks.len() == 2`.
  - `test_compress_for_share_respects_mb_cap_and_original_mode`: compress with `Mb10` (and strict `1 MB` synthetic test for tight VBR check) asserting `output_bytes <= target_bytes` and `audio_tracks.len() == 1`; also test `TargetSizePreset::Original` produces valid playable MP4.
  - `test_streaming_preview_video_and_4ch_audio_bounded_ram`: open `VideoFrameStream` + `StreamingAudioDecoder` at `seek = 1.0s`, read 5 RGBA frames and 5 `4ch` PCM chunks, verify exact layout and clean drop (`ChildJobGuard` terminates FFmpeg immediately).
  - `test_thumbnail_filmstrip_and_waveform`: verifies valid JPEG (`FF D8`), 10 filmstrip frames, and 200 normalized waveform bars.

- [ ] **Step 2: Run tests to verify failure**
  Run: `cargo test -p metal-ffmpeg --test export_and_preview_tests`
  Expected: FAIL.

- [ ] **Step 3: Implement `pipeline.rs`, `export.rs`, `preview.rs`, `thumbnail.rs`**
  Use `-fflags +genpts -avoid_negative_ts make_zero -movflags +faststart` on replay flush; parse `-progress pipe:1` `out_time_us` for progress callbacks.

- [ ] **Step 4: Run tests & clippy**
  Run: `cargo test -p metal-ffmpeg` and `cargo clippy -p metal-ffmpeg --all-targets -- -D warnings`
  Expected: PASS.

- [ ] **Step 5: Commit**
  `git add crates/metal-ffmpeg && git commit -m "feat(ffmpeg): add streaming preview decoder, replay flush, multitrack trim, and target-size exporter"`

---

### Task 5: `metal-toast` — Zero-GPU Win32 Layered Corner Toast Binary

**Wave:** `[PARALLEL Wave 2]` (Disjoint from Task 3 & Task 4; depends only on Task 2)

**Files:**
- Create: `crates/metal-toast/src/{render.rs, window.rs}`
- Modify: `crates/metal-toast/src/main.rs`
- Test: `crates/metal-toast/tests/toast_render_tests.rs`

**Interfaces:**
- Consumes: `metal_core::{ToastKind, ToastPayload}`, embedded fonts from `assets/fonts/`
- Produces:
  - Standalone `metal-toast.exe` CLI: `--title <str> --subtitle <str> [--hotkey <str>] [--kind clip-saved|recording-started|error] [--duration-ms <u64>] [--dump-png <path>]`
  - `render::render_toast_bitmap(payload: &ToastPayload, dpi_scale: f32) -> tiny_skia::Pixmap` matching `Lightweight In-Game Corner Toast Overlay.png` (`312x60` logical px, `#0E0F12`, `6px` radius, `1px #2E3440`, `3px` `#F59E0B` or `#EF4444` left bar, `#16181D` icon badge, bold title, monospace subtitle, right keycap).

- [ ] **Step 1: Write failing tests in `crates/metal-toast/tests/toast_render_tests.rs`**
  - `test_render_toast_bitmap_dpi_corners_and_accent`: verifies `312x60` @ `1.0x` and `468x90` @ `1.5x`, corner `(0,0)` alpha `== 0`, `#F59E0B` bar for `ClipSaved`, `#EF4444` bar for `RecordingStarted`/`Error`, and embedded fonts parse cleanly via `ab_glyph`.
  - `test_toast_cli_dump_png_and_exits_zero`: invokes `metal-toast.exe --title "Clip Saved" --subtitle "2:00 • Vanguard Zero" --hotkey F8 --dump-png <tmp.png> --duration-ms 150`, asserts exit `0` and non-empty valid PNG.

- [ ] **Step 2: Run tests to verify failure**
  Run: `cargo test -p metal-toast`
  Expected: FAIL.

- [ ] **Step 3: Implement `render.rs`, `window.rs`, `main.rs`**
  Use `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`, active game monitor detection (`MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST)` + `GetDpiForMonitor`), premultiplied BGRA `UpdateLayeredWindow`, `140ms` slide/fade-in -> hold -> `180ms` fade-out.

- [ ] **Step 4: Run tests & clippy**
  Run: `cargo test -p metal-toast` and `cargo clippy -p metal-toast --all-targets -- -D warnings`
  Expected: PASS.

- [ ] **Step 5: Commit**
  `git add crates/metal-toast && git commit -m "feat(toast): add zero-GPU Win32 layered corner toast matching reference design"`

---

### Task 6: `metal-daemon` — WGC Capture, Silence-Paced WASAPI, Deadlock-Free Pipe Feeder & RAM Replay Ring

**Wave:** Sequential after Task 4

**Files:**
- Create: `crates/metal-daemon/src/{wgc.rs, wasapi.rs, pipe_feeder.rs, ring_buffer.rs, recorder.rs}`
- Test: `crates/metal-daemon/tests/capture_ring_tests.rs`

**Interfaces:**
- Consumes: `metal_core::*`, `metal_ffmpeg::{FfmpegBinaries, Mp4FragmentParser, pipeline::*}`
- Produces:
  - `wgc::{WgcCaptureBackend, enumerate_capturable_windows, enumerate_displays}` (MTA thread, `IsIconic` guard, D3D11 fixed-res letterbox blit + CPU fallback, monotonic CFR pacer)
  - `wasapi::{WasapiAudioBackend, SilencePacedPump}` (MTA thread, continuous 48 kHz stereo `s16le` cadence + auto-recovery on `AUDCLNT_E_DEVICE_INVALIDATED` + live peak dB atomics)
  - `pipe_feeder::NamedPipeFeeder` (3 independent user-SID-secured pipe threads, 1 MiB video buffer, 5s connect timeout, independent write-start on connect)
  - `ring_buffer::{ReplayRingBuffer, ReplaySnapshot}` (duration + byte cap eviction + partial `< 2m` snapshot)
  - `recorder::CaptureSessionManager` (single capture fan-out to Replay Ring Sink and/or Full-Session MKV Sink + startup `.tmp\*.mkv` recovery + stale `*.tmp.mp4` cleanup)

- [ ] **Step 1: Write failing tests in `crates/metal-daemon/tests/capture_ring_tests.rs`**
  - `test_ring_buffer_evicts_by_duration_and_ram_cap_and_supports_partial_flush`: pushes 6 fragments (`12s`) -> partial snapshot yields exact `12s`; pushes 100 fragments (`5 MB` each) -> evicts to duration cap & `<= 512 MiB`.
  - `test_silence_paced_pump_emits_exact_48khz_during_silence_and_disconnect`: 200 ms with 0 incoming packets + simulated `DeviceInvalidated` -> emits exact `38_400` bytes without stalling.
  - `test_named_pipe_feeder_feeds_real_ffmpeg_without_deadlock`: creates 3 named pipes via `NamedPipeFeeder`, launches `build_replay_ffmpeg_cmd`, pumps 30 synthetic BGRA frames + 500 ms silent PCM on both audio pipes -> FFmpeg emits valid `ftyp+moov+moof+mdat` without hanging!
  - `test_enumerate_displays_and_audio_devices`: asserts `>= 1` display and non-crashing WASAPI enumeration.

- [ ] **Step 2: Run tests to verify failure**
  Run: `cargo test -p metal-daemon --test capture_ring_tests`
  Expected: FAIL.

- [ ] **Step 3: Implement `wgc.rs`, `wasapi.rs`, `pipe_feeder.rs`, `ring_buffer.rs`, `recorder.rs`**
  Ensure every capture/WASAPI worker initializes COM MTA (`COINIT_MULTITHREADED`) and uninitializes on drop.

- [ ] **Step 4: Run tests & clippy**
  Run: `cargo test -p metal-daemon --test capture_ring_tests` and `cargo clippy -p metal-daemon --all-targets -- -D warnings`
  Expected: PASS.

- [ ] **Step 5: Commit**
  `git add crates/metal-daemon && git commit -m "feat(daemon): add WGC capture, silence-paced WASAPI, deadlock-free 3-pipe feeder, and RAM replay ring"`

---

### Task 7: `metal-daemon` — Shared Win32 Event/Hotkey Thread, Toast Spawner & User-Scoped Named Pipe IPC Server

**Wave:** Sequential after Task 6 (uses `metal-toast` from Task 5)

**Files:**
- Create: `crates/metal-daemon/src/{win_events.rs, ipc_server.rs}`
- Modify: `crates/metal-daemon/src/main.rs`
- Test: `crates/metal-daemon/tests/daemon_ipc_tests.rs`

**Interfaces:**
- Consumes: `metal_core::{ipc::*, games::GameDatabase, brand::*}`, `metal_daemon::recorder::CaptureSessionManager`, `metal-toast.exe`
- Produces:
  - `win_events::{WinEventController, GameDetectorState, parse_hotkey_string}` (single Win32 `GetMessageW` thread hosting `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` + `RegisterHotKey` + `1s` liveness timer + `WM_QUIT` clean shutdown; 30s alt-tab grace; 2s game-switch debounce; `HotkeyConflict` reporting)
  - `ipc_server::IpcServer` (user-SID-scoped `\\.\pipe\metal-tv-ipc-v1` + `--pipe-name` override for tests + multi-client event broadcaster)
  - Complete `metal-daemon.exe` binary holding `Local\MetalTVDaemonSingleInstance` mutex.

- [ ] **Step 1: Write failing tests in `crates/metal-daemon/tests/daemon_ipc_tests.rs`**
  - `test_ipc_server_ping_status_config_update_and_shutdown`: boots `IpcServer` on a unique test pipe name, verifies `Ping`, `GetStatus`, `UpdateConfig`, `ListAudioDevices`, `SubscribeLevels`, and `Shutdown`.
  - `test_game_detector_state_machine_grace_and_debounce`: game detected -> alt-tab to `chrome.exe` stays pinned for `< 30s` -> idles at `>= 30s`; switching to a second game debounces `2s`.
  - `test_parse_hotkey_string_valid_and_invalid`: `"F8"`, `"F9"`, `"Ctrl+Shift+F10"` parse cleanly; `"InvalidKey"` returns `Err`.

- [ ] **Step 2: Run tests to verify failure**
  Run: `cargo test -p metal-daemon --test daemon_ipc_tests`
  Expected: FAIL.

- [ ] **Step 3: Implement `win_events.rs`, `ipc_server.rs`, `main.rs`**
  Wire `SaveReplay` (`F8`, `1.5s` debounce) and `ToggleRecording` (`F9`) to `CaptureSessionManager` + `metal-toast.exe` spawner.

- [ ] **Step 4: Run full daemon tests & clippy**
  Run: `cargo test -p metal-daemon` and `cargo clippy -p metal-daemon --all-targets -- -D warnings`
  Expected: PASS.

- [ ] **Step 5: Commit**
  `git add crates/metal-daemon && git commit -m "feat(daemon): add shared Win32 game-detect/hotkey thread and user-scoped IPC server"`

---

### Task 8: `metal-ui` — Theme, Fonts, Vector Icons, DWM Native Frameless Chrome, IPC Client & Library / Empty State

**Wave:** `[PARALLEL Wave 3]` (Disjoint from Task 7; starts once Tasks 2 & 4 complete)

**Files:**
- Create: `crates/metal-ui/src/{theme.rs, icons.rs, ipc_client.rs}`
- Create: `crates/metal-ui/src/views/{mod.rs, titlebar.rs, library.rs, empty_state.rs, storage_modal.rs}`
- Modify: `crates/metal-ui/src/{app.rs, main.rs}`
- Test: `crates/metal-ui/tests/ui_state_tests.rs`

**Interfaces:**
- Consumes: `metal_core::*`, `metal_ffmpeg::thumbnail`, `assets/fonts/*`
- Produces:
  - `theme::apply_metal_theme(ctx: &egui::Context)` + exact hex/radius tokens from `spec.md` §3.1 + Win11 DWM rounded corner helper (`apply_dwm_window_chrome(hwnd)`)
  - `icons::draw_*` crisp `1.5px` stroke monochrome vector icons
  - `ipc_client::DaemonClient` (auto-spawns `metal-daemon.exe` if absent, reconnects cleanly, forwards `DaemonEvent`s + triggers `ctx.request_repaint()`)
  - Complete **Main Clip Library** (Grid/List toggle, search, `All/Clips/Sessions`, `All Games ▾`, clickable Storage bar + manual Storage Cleanup modal, `Auto-Detect ▾` source + `Start/Stop Recording` quick popover) and **Empty State (First Launch)** matching `Main Clip Library (Home View).png` and `Empty State First Launch.png`.

- [ ] **Step 1: Write failing tests in `crates/metal-ui/tests/ui_state_tests.rs`**
  - `test_library_filtering_search_kind_and_game`: verifies `All`/`Clips`/`Sessions`, case-insensitive search, and game dropdown filter.
  - `test_empty_state_transitions_to_library_on_clip_saved`: verifies empty state route flips to Library on `DaemonEvent::ClipSaved`.
  - `test_embedded_fonts_parse_valid`: verifies embedded font bytes parse cleanly.

- [ ] **Step 2: Run tests to verify failure**
  Run: `cargo test -p metal-ui`
  Expected: FAIL.

- [ ] **Step 3: Implement theme, icons, DWM chrome, IPC client, Library, Empty State, and Storage Cleanup modal**
  Use `eframe` default `glow` backend with `with_decorations(false)`, `with_transparent(false)`, `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`, `DWMWA_BORDER_COLOR`, titlebar drag (`StartDrag`), double-click maximize, 8-edge resize, and `min_inner_size([1024.0, 640.0])`.

- [ ] **Step 4: Run tests & clippy**
  Run: `cargo test -p metal-ui` and `cargo clippy -p metal-ui --all-targets -- -D warnings`
  Expected: PASS.

- [ ] **Step 5: Commit**
  `git add crates/metal-ui && git commit -m "feat(ui): add dark-amber egui theme, DWM frameless chrome, clip library, and empty state"`

---

### Task 9: `metal-ui` — Streaming Clip Viewer, Live Dual-Track Audio Player, Quick Trim, Prep & Share Modal, Settings & Win32 Shell

**Wave:** Sequential after Task 8

**Files:**
- Create: `crates/metal-ui/src/{audio_player.rs, win_shell.rs, tray.rs}`
- Create: `crates/metal-ui/src/views/{viewer.rs, prep_share.rs, settings.rs}`
- Modify: `crates/metal-ui/src/{app.rs, views/mod.rs, main.rs}`
- Test: `crates/metal-ui/tests/win_shell_and_player_tests.rs`

**Interfaces:**
- Consumes: `metal_ffmpeg::{preview::*, export::*, thumbnail::*}`, `metal_core::{bitrate::*, models::*, traits::ShareTarget}`, `metal_ui::{theme, icons, ipc_client}`
- Produces:
  - `audio_player::StreamingDualTrackPlayer` (`cpal` output stream consuming bounded `StreamingAudioDecoder` chunks, live atomic `Game Audio` + `Microphone` gains/mutes, live RMS/peak dB atomics for both 24-segment LED meters)
  - `win_shell::{build_hdrop_bytes(path: &Path) -> Vec<u8>, copy_file_to_clipboard_hdrop(path: &Path) -> anyhow::Result<()>, reveal_in_explorer(path: &Path) -> anyhow::Result<()>, open_https_url(url: &str) -> anyhow::Result<()>, pick_folder_dialog(initial: Option<&Path>) -> Option<PathBuf>}`
  - `tray::TrayController` (`Open Metal TV`, `Save Replay (F8)`, `Start/Stop Recording (F9)`, `Quit Metal TV`)
  - Complete **Clip Viewer + Quick Trim + Compressor**, **Prep & Share Modal** (with `OUTPUT SUMMARY` heading and all 5 `ShareTarget` presets), and **Capture Source & Settings View** matching `D:\downloads\metal tv\*.png`.

- [ ] **Step 1: Write failing tests in `crates/metal-ui/tests/win_shell_and_player_tests.rs`**
  - `test_hdrop_payload_encoding_unicode_spaces_and_commas`: tests `E:\tmp\Apex, Drift (日本語) 01.mp4` -> `pFiles == 20`, `fWide == 1`, exact UTF-16LE bytes, double NUL terminator.
  - `test_open_https_url_rejects_non_https_schemes`: rejects `file://`, `javascript:`, `http://`; accepts `https://discord.com/app`.
  - `test_streaming_mixer_applies_independent_gains_mutes_and_meters`: mixes interleaved 4ch frame `[game_L, game_R, mic_L, mic_R]` with `game=1.0, mic_muted=true` -> output equals Game track only and `mic_db <= -60.0`.
  - `test_trim_handle_clamping_min_half_second`: enforces `trim_end - trim_start >= 0.5`.

- [ ] **Step 2: Run tests to verify failure**
  Run: `cargo test -p metal-ui --test win_shell_and_player_tests`
  Expected: FAIL.

- [ ] **Step 3: Implement `audio_player.rs`, `win_shell.rs`, `tray.rs`, `viewer.rs`, `prep_share.rs`, `settings.rs`, wire into `app.rs`**
  - Keep `metal-ui` main thread STA so `SHOpenFolderAndSelectItems`, `IFileOpenDialog`, `CF_HDROP`, and `tray-icon` work reliably.
  - Subscribe to `IpcRequest::SubscribeLevels { enabled: true }` while Settings is open and unsubscribe when leaving Settings.

- [ ] **Step 4: Run full workspace tests & clippy**
  Run: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`
  Expected: PASS, 0 warnings, all tests green.

- [ ] **Step 5: Commit**
  `git add crates/metal-ui && git commit -m "feat(ui): add streaming clip viewer, live dual-track mixer, trim/compress, prep & share, settings, and tray"`

---

### Task 10: Deterministic QA Launch Flags, Release Build & Documentation (`gauntlet` Handoff Ready)

**Wave:** Final verification wave (Sequential after Tasks 7 & 9)

**Files:**
- Create: `crates/metal-ui/src/qa_seed.rs`
- Modify: `crates/metal-ui/src/main.rs`, `crates/metal-ui/src/app.rs`
- Create: `README.md`

**Interfaces:**
- Produces: Release binaries (`target\release\{metal-tv.exe, metal-daemon.exe, metal-toast.exe}`), optional CLI flags `--clips-dir <path> --qa-screen <empty|library|viewer|prep-share|settings>` for reproducible `gauntlet` screenshots, and concise `README.md` (build/run, working-name trademark note, FFmpeg LGPL/GPL notice).

- [ ] **Step 1: Add `--clips-dir` & `--qa-screen` launch flags in `metal-ui` and write `README.md`**
  Allow `gauntlet` to launch each screen deterministically against seeded synthetic clips without adding any UI clutter.

- [ ] **Step 2: Run full verification suite & release build**
  Run:
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - `cargo build --workspace --release`
  Expected: All exit `0`, zero warnings, all 3 release binaries built.

- [ ] **Step 3: Execute live runtime smoke check & record proof**
  - Generate 2 synthetic 2-track clips in a temp folder, verify `metal-daemon.exe` ping/status/shutdown, run `metal-toast.exe --dump-png`, launch `metal-tv.exe` across all 5 app screens, verify idle RAM (`metal-tv.exe <= 45 MB`, `metal-daemon.exe <= 25 MB`), and verify 0 orphan `ffmpeg.exe` processes remain after exit.

- [ ] **Step 4: Commit**
  `git add crates/metal-ui README.md && git commit -m "feat(qa): add deterministic QA launch flags and project README"`
