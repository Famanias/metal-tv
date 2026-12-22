# Metal TV: handoff

State on 2026-12-22, after the v2 phases were merged into the local branch `v2`. The plan and its trade-offs are in [v2-plan.md](v2-plan.md), releasing is in [release.md](release.md), and the web gallery has its own [README](../gallery/README.md).

## Where things are

| Item | Place |
|---|---|
| Repository | `Famanias/metal-tv` on GitHub, private, no `LICENSE` file yet |
| Main checkout | `E:\orca\workspaces\metal-tv`, branch `main` at `7765b23` (v1) |
| Work checkout | `E:\orca\workspaces\metal-tv-v1`, branch `v2`, never pushed |
| Settings and log | `%APPDATA%\MetalTV\config.toml`, `daemon.log` |
| Tools | Rust 1.97.1, FFmpeg 8.1.2 (a GPL build, fine for development only) |

Never commit to `main`; it's merged only when the owner says so. The programs the owner runs are the v1 build in `metal-tv-v1\target\release`. Build v2 with another `CARGO_TARGET_DIR` until they want it installed.

## Commits to go back to

| Commit | What was added |
|---|---|
| `258efc3` | Audio stored as a list of named tracks. Every phase starts here |
| `df3277e` | Phase 6: web gallery |
| `91cb062` | Phase 2: bookmarks, screenshots, noise gate, push-to-talk, HUD |
| `d2e37e3` | Plain F keys as default hotkeys |
| `1902ccf` | Phase 3: favourites, tags, storage limit, job queue, sharing |
| `48c5bfc` | Phase 1: separate voice track, start with Windows |
| `1f4c907` | Phase 5: encoder fallback, updates, packaging, CI |
| `5cd9cd4` | Phase 4: editor, blur, 9:16, GIF/WebP, all connected |

## Rules that must hold

- Pure Rust. No Electron, WebView2, accounts, telemetry or watermarks.
- No injection, graphics or keyboard hooks, and no reading of game memory.
- Never record the whole screen because a chosen window or game is missing.
- The app only makes a network request for an upload the user starts, or an update check they can turn off.
- Secrets go in Windows Credential Manager, never in `config.toml` or a log.
- The storage limit only deletes clips with `made_by_us`, and never favourites or the newest clip.

## How it fits together

- **Recorder** (`metal-daemon`): decisions are in `engine.rs`, tested with a pretend window. `main.rs` only connects hotkeys, IPC and threads.
- **Audio**: files hold mix, game, voice, mic. `Engine::audio_sources` picks the sources; the mic is wrapped in `GatedMic`, which applies the noise gate and push-to-talk. `AudioPacer` corrects clock drift.
- **Recording**: writes `<clip>.recording`, remuxed to `.mp4` on stop. Leftovers are recovered when the recorder starts.
- **Edits** (`metal-core/edit.rs`): cuts and blur are saved in `<clip>.mp4.edit.json`. The clip is never changed.
- **Pictures** (`metal-ffmpeg/render.rs`): the one place that builds filters, for preview, exports and GIFs. Boxes are hidden first.
- **Jobs** (`metal-ui/jobs.rs`): exports, GIFs and uploads run one at a time. FFmpeg writes `.part` files, renamed once complete.
- **Leaving the PC**: `check_may_leave` in `jobs.rs` runs before every copy or upload, and compares what the file hides with what the saved edits hide now. `MetalApp::shareable_file` does the same for "Reveal in Explorer".
- **Files of a clip**: `COMPANION_SUFFIXES` in `library.rs`. Rename and delete work from it, so add new kinds there.
- **Updates**: off until `UPDATE_REPO` in `brand.rs` is set. Refused while recording or while a job runs.

## Checks

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd gallery; cargo test
```

The last full run had 143 passes, no failures, and one test that's always ignored (it needs OpenSSL). Tests don't touch the real recorder, settings or clipboard. Three have failed once each on a busy PC and passed when repeated: `windows_encoder_can_run_the_replay_buffer`, `recording_survives_its_window_closing_and_a_crash`, and one in `capture_ring_tests`. They have time limits.

To try things without touching the real setup:

```powershell
metal-daemon.exe --pipe \\.\pipe\metal-tv-test --config C:\temp\test\config.toml
metal-ui.exe --clips-dir C:\temp\clips --qa-screen viewer
```

Screens: `empty`, `library`, `library-list`, `viewer`, `viewer-edit`, `viewer-blur`, `add-clip`, `prep-share`, `jobs`, `storage`, `delete`, `settings`, `settings-audio`, `settings-hotkeys`, `settings-storage`, `settings-share`, `settings-updates`.

Also run for real on this PC with everything merged: the recorder with a pretend game and voice app, all five hotkeys by real key presses, voice and game separated, and an 80-second export through the app with cuts, a joined clip and blur.

## Not checked yet

- A real game, including one running as administrator with push-to-talk and the HUD. Frame rate with the HUD on.
- Real Discord or TeamSpeak audio, and a 30-minute session (the longest was 7 minutes).
- Any upload to a real service.
- Setup.exe, an update, uninstalling, and both GitHub workflows. None has ever run.
- The LGPL FFmpeg that releases would ship. AMD and Intel encoders.
- The gallery in Docker or behind HTTPS.
- Starting with Windows through an actual sign-in.

## Known gaps

- The editor has no redo, and part edges can't be dragged.
- GIFs aren't listed in the library; they're in `exports`.
- Opening the app twice starts a second copy.
- Uninstalling, or running Setup over an installed copy, stops the recorder without warning. The recording can be recovered.

## For the owner to decide

1. Final name, and the installer ID `PACK_ID`. The ID can't change after the first release.
2. Licence. `Cargo.toml` and the app say MIT, but there's no `LICENSE` file.
3. Whether and when the repository goes public. `repository` in `Cargo.toml` points to one that isn't ours.
4. Whether a second launch should show the window that's already open (recommended).
5. Whether Discord's 20 MB limit should be adjustable for boosted servers.
6. Code signing and an app icon.
