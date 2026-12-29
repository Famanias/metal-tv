<img src="assets/metal-tv.png" width="96" alt="">

# Metal TV

Open-source, local-first, pure-Rust Windows desktop game clipping and recording tool.

## Workspace Architecture

- `crates/metal-core` — Brand constants (`brand.rs`), filename sanitization, models, atomic TOML config, NDJSON IPC protocol, embedded 150+ game detector (`assets/games.json`), target-size bitrate math, and filesystem library store.
- `crates/metal-ffmpeg` — Out-of-process FFmpeg/ffprobe discovery, Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), hardware encoder probing (`NVENC`/`AMF`/`QSV`/`libx264`/Media Foundation), incremental fMP4 parser, 3-pipe capture args, trim/compress exporter, 4-channel `amerge` audio preview, and thumbnail generator.
- `crates/metal-daemon` — Headless background capture daemon with single-instance Win32 mutex, 3-pipe FFmpeg feeder with drop-oldest video queue, bounded fMP4 RAM ring buffer, shared Win32 `SetWinEventHook` + `RegisterHotKey` + `SetTimer` message loop, and NDJSON named-pipe IPC server.
- `crates/metal-toast` — Zero-GPU in-game corner toast overlay (`tiny-skia` + `fontdue` -> Win32 `UpdateLayeredWindow` click-through window) with `--dump-png <path>` support.
- `crates/metal-cloud` — HTTP client, secrets in Windows Credential Manager, uploads to where the user shares clips, and the optional upload to their own Google Drive.
- `crates/metal-ui` — Frameless `egui`/`eframe` (`glow` backend) desktop UI with Library, Empty State, Clip Viewer + Quick Trim + Dual-Track Audio Mixer (`DualTrackMixer`), Prep & Share (`OUTPUT SUMMARY`, `CF_HDROP` clipboard copy, Explorer reveal, web uploader), Settings, Storage Management modal, and system tray icon.

## Build & Verification

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace --release
```

## QA Harness Flags

- `metal-toast.exe --dump-png <path>` — Renders the corner toast headlessly to a PNG file.
- `metal-ui.exe --clips-dir <path> --qa-screen <empty|library|viewer|prep-share|settings>` — Launches directly into any screen with deterministic seeded clips.
- `metal-daemon.exe --pipe <named-pipe> --config <config.toml>` — Runs an isolated daemon on its own pipe with its own settings. Its log goes beside the settings file.
- `metal-daemon.exe --time-capture` — Logs the time and data rate of each step from the graphics card to FFmpeg. See [docs/capture-timing.md](docs/capture-timing.md).
- `metal-toast.exe --hud <named-pipe> --corner <top_left|top_right|bottom_left|bottom_right>` — Shows the status HUD for the recorder on that pipe until it goes away.

## Frame Counts

The recorder's `daemon.log` has one line for each saved clip and finished recording:

```
Clip frames: 1800 written, 3 dropped, 2 repeated: C:\Clips\Game\Game 2026-01-01.mp4
Recording frames: 36000 written, 0 dropped, 0 repeated: C:\Clips\Game\Game 2026-01-01 (2).mp4
```

`dropped` frames were captured but came too fast for FFmpeg. `repeated` frames were written twice to make up for those, and are part of `written`. A clip counts only its own part of the replay. Late or unchanged pictures from Windows aren't counted, and neither are recordings recovered after a crash.

## Releases

See [docs/release.md](docs/release.md) for the installer, updates, signing and licences.
