# Metal TV — Engineering Handoff Document

> **Purpose:** Complete, verified context for continuing development of **Metal TV** in Claude. Written 2026-12-22 from live workspace state.

---

## 1. Quick Orientation

| Item | Value |
|---|---|
| **Product** | Open-source, local-first, zero-backend Windows gaming clip recorder (native Rust) |
| **Working Name** | `Metal TV` *(isolated in `crates/metal-core/src/brand.rs` for easy pre-release rename)* |
| **Main repo (docs only)** | `E:\orca\workspaces\metal-tv` (`main` @ `39ce409`) |
| **Active dev worktree** | **`E:\orca\workspaces\metal-tv-v1`** (branch **`feat/metal-tv-v1`** @ **`7c9a44a`**, clean, **not pushed / no PR**) |
| **UI Reference PNGs** | `D:\downloads\metal tv` (6 Google Flow reference images) |
| **Spec & Plan** | `docs/spec.md`, `docs/plan.md`, `docs/ui-google-flow-prompts.md` |
| **User Config** | `C:\Users\PC\AppData\Roaming\MetalTV\config.toml` |
| **Daemon Log** | `C:\Users\PC\AppData\Roaming\MetalTV\daemon.log` |
| **Default Clips Folder** | `C:\Users\PC\Videos\Metal TV` *(currently contains 3 real rescued & repaired Valorant clips in `VALORANT\`)* |
| **Release Binaries** | `E:\orca\workspaces\metal-tv-v1\target\release\{metal-ui.exe,metal-daemon.exe,metal-toast.exe}` *(built `2026-12-22 05:20 AM`)* |
| **Toolchain** | Windows, Rust/Cargo (`rustc 1.97.1`), `ffmpeg` / `ffprobe` (`8.1.2` via WinGet, with `h264_nvenc`, `amf`, `qsv`, `h264_mf`, `libx264`) |

> **Git Rule:** Keep working on isolated branch/worktree `feat/metal-tv-v1` (or branch off it). Never commit app code directly to `main`.

---

## 2. Locked Product & Architecture Decisions

- **OS:** Windows-only for v1 (clean traits in `metal-core` for future Linux/macOS support).
- **Stack:** Pure Rust 5-crate workspace — **headless background capture daemon** + **native `egui`/`eframe` (`glow` backend)** UI. Zero Electron, zero WebView2, zero database, zero cloud backend, zero telemetry, zero watermarks, zero DLL/Vulkan/OpenXR hooks (anti-cheat safe).
- **5 Crates:**
  1. `crates/metal-core` — shared models (`CaptureSource`, `WindowTarget`, `DisplayTarget`, `CaptureTargets`, `CaptureStatus`, `AppConfig`), `brand.rs`, `games.rs` (known games list), `ipc.rs` (`IpcRequest`/`IpcResponse`), traits.
  2. `crates/metal-ffmpeg` — out-of-process `ffmpeg`/`ffprobe` discovery, Win32 `JobObject` (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + `CREATE_NO_WINDOW`), 3-pipe capture args, export/compression (`Original`, `10/25/50/100 MB` presets), thumbnail generation, `preview.rs` (streaming RGBA video, 4ch `f32le` audio, `decode_single_frame_rgba`, `extract_filmstrip_rgba`), fMP4 parser.
  3. `crates/metal-daemon` (`metal-daemon.exe`) — WGC capture (`wgc.rs`), dual-track WASAPI capture (`wasapi.rs`: render loopback + mic with silence pacing), real Win32 `EnumWindows` + `EnumDisplayMonitors`/`EnumDisplayDevicesW` (`targets.rs`), 3-pipe feeder (`pipe_feeder.rs`), bounded time+count `FragmentRingBuffer` (`ring_buffer.rs`), lossless remux on flush (`recorder.rs`), shared Win32 hotkey + foreground hook loop (`win_events.rs`), named-pipe IPC server (`\\.\pipe\metal-tv-daemon-v1`).
  4. `crates/metal-toast` (`metal-toast.exe`) — zero-GPU `tiny-skia` + `UpdateLayeredWindow` toast overlay (`--dump-png <path>` CLI flag for testing).
  5. `crates/metal-ui` (`metal-ui.exe`) — `eframe` desktop app:
     - `app.rs` — `MetalApp` orchestration, background enrichment (`start_library_enrichment`), `BackgroundDaemonClient` (disabled in `--clips-dir`/`--qa-screen`/tests!), background export thread, tray event wiring.
     - `player.rs` — `ClipPlayer` live FFmpeg RGBA video streaming + 4ch `cpal` `DualTrackMixer` + real peak meters + 9-frame filmstrip extraction + immediate `ffprobe` fallback.
     - `tray.rs` — 32×32 procedural amber 6-blade aperture icon, right-click menu (`Open Metal TV`, `Save Replay (F8)`, `Start / Stop Recording (F9)`, `Quit Metal TV`), push-based event handlers + Win32 `restore_main_window` wake, close-to-tray, `TrayHandle::disabled()`.
     - `win_shell.rs` — `IFileOpenDialog` (`FOS_PICKFOLDERS`) native folder picker, `SHOpenFolderAndSelectItems` (safe on commas/spaces/Unicode), strict `https://`-only `ShellExecuteW`, `CF_HDROP` clipboard copy, `restore_main_window()`.
     - `ipc_client.rs` — non-blocking `BackgroundDaemonClient` + `BackgroundDaemonClient::disabled()`.
     - `views/` — `titlebar.rs`, `library.rs`, `viewer.rs`, `prep_share.rs`, `settings.rs`, `empty_state.rs`, `storage_modal.rs`.
- **FilmCraft reference check** (`E:\Artcraft Launcher\FilmCraft`): Compiled binary-only bundle built with `storytold/egui` + Inter/JetBrains Mono (same UI framework as Metal TV); no local source present.
- **FFmpeg licensing note:** Dev machine has GPL FFmpeg 8.1.2; for public redistribution, bundle LGPL FFmpeg (`h264_nvenc`/`amf`/`qsv`/`mf` + `libopenh264`) or license app under GPL-3.0.

---

## 3. Current Status (Commit `7c9a44a` on `feat/metal-tv-v1`)

### Verified Working
- **Build & Lint:**
  - `cargo clippy --workspace --all-targets -- -D warnings` → **0 warnings**
  - `cargo test --workspace` → **38/38 passing** (`metal-core` 8, `metal-daemon` 8, `metal-ffmpeg` 5, `metal-toast` 1, `metal-ui` 16)
  - `cargo build --workspace --release` → **clean** (`2026-12-22 05:20 AM`)
- **Live End-to-End Proven on This PC:**
  - `metal-ui.exe` auto-spawns sibling `metal-daemon.exe` (`CREATE_NO_WINDOW`) and connects over `\\.\pipe\metal-tv-daemon-v1`.
  - Real `EnumWindows` detects **`VALORANT — VALORANT-Win64-Shipping.exe`** (`is_known_game: true`, index 0) alongside Discord, Orca, Brave, Riot Client, Steam. Vanguard did **not** block `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`.
  - Real monitor enumeration shows `Display 1 — Generic PnP Monitor (1920×1080) • Primary`.
  - Real `F8` global hotkey captures crisp `1920×1078 60fps` `h264_nvenc` MP4 clips with **2× AAC 48kHz stereo tracks** (verified real Valorant gameplay frames + `-25.4 dB` game audio + `-51.5 dB` mic audio).
  - Lossless remux on replay flush (`-map 0 -c copy -avoid_negative_ts make_zero -movflags +faststart`) fixes evicted-fragment PTS so saved clips start at `start_time = 0.000s` with true duration and instant seek.
  - Time-based + fragment-count eviction in `FragmentRingBuffer` prevents buffer growth past `buffer_seconds`.
  - Background `start_library_enrichment()` generates `.meta.json` and `.thumb.jpg` for clips without sidecars (already confirmed on all 3 clips in `C:\Users\PC\Videos\Metal TV\VALORANT\`).
  - Test/QA isolation: `MetalApp::new(Some(dir))` uses `<dir>/config.toml` + `BackgroundDaemonClient::disabled()` + `TrayHandle::disabled()` so `cargo test` never pollutes `config.toml` or talks to a live `metal-daemon.exe`.
  - Windows 11 system tray icon (`build_aperture_icon_rgba`), context menu, close-to-tray, and push-based `restore_main_window` wake fix.

### Current Saved Clips on Disk
`C:\Users\PC\Videos\Metal TV\VALORANT\`:
- `VALORANT_2026-12-22_03-23-27.mp4` (`102.3 MB`, `60.00s`, `start_time=0.000s`, + `.meta.json`, `.thumb.jpg`)
- `VALORANT_2026-12-22_03-26-39.mp4` (`102.0 MB`, `60.01s`, `start_time=0.000s`, + `.meta.json`, `.thumb.jpg`)
- `VALORANT_2026-12-22_05-00-56.mp4` (`26.6 MB`, `60.02s`, `start_time=0.000s`, + `.meta.json`, `.thumb.jpg`)

*(Note: 6 intermediate clips from `03:37`–`04:46` were lost earlier because an un-restarted pre-`eb84174` `metal-daemon.exe` PID was still pointed at an ACP temp folder that got cleaned up. The rebuilt `metal-daemon.exe` fixes this permanently.)*

---

## 4. Known Issues / Caveats to Watch First

1. **Capture source (fixed 2026-12-22):** A saved window is matched by handle + exe, then exe + title, then exe (`targets.rs::match_saved_window`). If it isn't open, the replay waits (`CaptureStatus.waiting_for`) and starts when it appears. It never falls back to the whole screen. The saved `hwnd` in `config.toml` may be stale; that no longer matters.
2. **Recorder behaviour to know about (2026-12-22):**
   - F9 records to a fragmented `<clip>.recording` file and remuxes it to `.mp4` on stop. Leftovers from a crash are recovered when the daemon starts.
   - Fragments are one second long. A replay save waits up to 2 s for the fragment holding the moment F8 was pressed.
   - Clips are filed under the game, or the app's name (`Discord`), not the window title. Displays use the game in front, else `Desktop`.
   - Auto-Detect records only games listed in `assets/games.json` (or `custom_game_exes`). With none open it waits; it never records the display. Turning off Auto-Capture stops it entirely.
   - A resized window is scaled to fit; after 3 s at a new size the replay restarts at that size.
   - Minimised windows hold their last frame.
   - The recorder's decisions live in `metal-daemon/src/engine.rs`, tested with a pretend window in `tests/engine_tests.rs`. `main.rs` only wires up hotkeys, IPC and threads.
   - `AudioPacer` drops or repeats single frames to follow the sound device's clock, so sound doesn't drift over long runs.
   - The storage limit only counts and deletes clips with `made_by_us` set. Clips recorded before 2026-12-22's hardening branch don't have it, so they're never deleted automatically.
   - Settings missing from `config.toml` take their defaults. An unreadable file is copied to `config.unreadable.toml` before defaults are used.
   - The library reloads on a background thread (`MetalApp::reload_library`). `refresh_library` is the blocking version, used at startup and in tests.
3. **Live interactive verification of the latest 2 fixes (`22c8ab5` & `7c9a44a`):**
   - Both passed `clippy`, `cargo test`, and code audit, and the release binaries were rebuilt at `05:20 AM`, but the owner has not yet confirmed hands-on after launch:
     - Full 60s playback + smooth click/drag scrubbing + real audio volume/mute on the 3 Valorant clips in the Clip Viewer.
     - Clicking **Open Metal TV** from the system tray after closing (`×`) to tray.
     - Clicking `F8` on the new `metal-daemon.exe` to confirm the new clip saves directly to `C:\Users\PC\Videos\Metal TV\VALORANT\` with `start_time = 0.000s` and `~30s` duration (matching `buffer_seconds = 30`).
4. **Clip Viewer editing polish (owner asked to keep v1 simple):**
   - Verify **Save Trim / Export** bakes in the per-track **Game Audio + Microphone volume/mute** sliders cleanly (no filters/effects wanted for v1).
   - `library.rs:53` (`get_or_load_thumbnail`) still calls synchronous `image::open` once per uncached thumbnail (minor; move off-thread for large libraries).
   - `settings.rs` `Save Settings` sits cleanly inside the active tab now, and `Capture & Video` auto-refreshes `ListTargets` on open — verify dropdown auto-refresh feels snappy when launching a game after Metal TV is already open.
5. **Monitor friendly name:** `EnumDisplayDevicesW` currently returns `"Generic PnP Monitor"` on this PC (consider EDID parsing via WMI/SetupAPI if actual model name like `DELL` / `ASUS` is desired).

---

## 5. Git History (`feat/metal-tv-v1`)

```
7c9a44a fix(metal-ui): push-based tray event handlers and Win32 ShowWindow/SetForegroundWindow restore from tray
22c8ab5 fix(metal-ui): background duration/thumbnail enrichment and immediate viewer probe to eliminate 00:00 and 0.5s loop
3223574 feat(metal-ui): real Windows system tray icon, context menu, and close-to-tray
eb84174 fix: isolate test IPC from live daemon, time-based ring eviction, and lossless remux timestamp rebase to 0.0s
ff2c3c3 feat(metal-ui): real FFmpeg video/audio playback, filmstrip timeline, hover tooltip, and click-to-seek
719b1f2 fix: wire real target enumeration, replay auto-start, F8 hotkey diagnostics, and Settings UI controls
5ea5aff fix(metal-ui): eliminate titlebar drag click hijack, move IPC/export off UI thread, wire dead controls, and add click hit-tests
287befc fix(metal-ui): wrap settings right-column ScrollArea in vertical layout
b1f80b5 fix: address Gauntlet QA blocking spec, security, WGC/WASAPI, and UI visual defects
0998341 feat(metal-ui): viewer, dual-track mixer, prep-share, settings, win_shell, tray, QA harness, and README
7b7377d feat(metal-ui): theme, icons, IPC client, titlebar, library, empty state, and storage modal
57c70c7 feat(metal-daemon): win_events hotkey/foreground loop, IPC server, and daemon main
ab25d5e feat(metal-daemon): capture backends, 3-pipe feeder, fMP4 ring buffer, and recorder
2f82cab feat(metal-toast): zero-gpu tiny-skia renderer and Win32 layered overlay
d9e0460 feat(metal-ffmpeg): capture pipeline, export, preview, and thumbnail
```

---

## 6. Out of Scope / Parked Feature Proposal

- **AI Agent Support & Scheduled Auto-Uploads (parked):** Owner brainstormed adding a watched `outbox/` queue folder with JSON sidecars, local Rust CLI + MCP server, local scheduler, Discord Webhook first, and generic outgoing webhook bridge for TikTok/IG/FB/YouTube (via n8n/Postiz/Buffer — avoiding brittle browser automation and TikTok/Meta OAuth app review). **Explicitly parked for later** (not in v1).
- Also out of scope for v1: cloud hosting/accounts/DB, telemetry, DLL/graphics hook injection, webcam/VR, OCR/speech/event auto-clipping, Discord per-app WASAPI audio isolation (v2), auto-updater.

---

## 7. Quick Start Commands for Claude

```powershell
# Working directory
Set-Location 'E:\orca\workspaces\metal-tv-v1'

# Check state & run all checks (safe: tests do NOT touch live daemon or config.toml)
git status --short
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release

# Deterministic UI QA harness (isolated; no tray icon, no daemon IPC, no real config.toml)
.\target\release\metal-ui.exe --clips-dir <dir> --qa-screen <empty|library|library-list|viewer|prep-share|storage|delete|settings|settings-audio|settings-hotkeys|settings-storage>
.\target\release\metal-toast.exe --dump-png <out.png>

# Enumerate live windows & monitors without launching UI
.\target\release\metal-daemon.exe --list-targets

# Normal launch (auto-starts sibling metal-daemon.exe + registers system tray icon)
.\target\release\metal-ui.exe
```

---

## 8. Suggested First Steps in Claude

1. Reset `capture_source` in `C:\Users\PC\AppData\Roaming\MetalTV\config.toml` to `kind = "auto"`, and fix stale `hwnd` fallback matching (`exe` + `title` → `Auto`) in `targets.rs`.
2. Launch `metal-ui.exe` and do a live hands-on pass over: **Library thumbnails/durations** → **Clip Viewer full 60s playback + seek + trim + Game/Mic volume export** → **Tray close + Open Metal TV restore** → **fresh `F8` save to `C:\Users\PC\Videos\Metal TV\`**.
3. Move `library.rs` `image::open` thumbnail decoding off the UI thread.
4. *(Optional)* Improve monitor friendly names (EDID lookup) and decide on final public name (replace `Metal TV` in `crates/metal-core/src/brand.rs`) + FFmpeg LGPL bundling before publishing.
