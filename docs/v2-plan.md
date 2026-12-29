# Metal TV v2 plan

Status: all six phases are built and merged into `v2`. What still has to be checked is in [HANDOFF.md](HANDOFF.md). The plan was approved on 2026-12-22 and revised after an audit the same day. Based on `main` at `6c06a67`, which already has the v1 fixes the audit asked for: storage limit, audio drift, settings, library freeze, Discord preset, and a testable recorder (`engine.rs`).

"Tested" below means tried on the owner's PC (Windows 11 build 26300, NVENC, FFmpeg 8.1.2) while writing this plan.

## What stays fixed

- Pure Rust: `metal-daemon`, native `egui` app, `metal-toast`. No Electron or WebView2.
- No accounts, telemetry or watermarks. The app makes a network request only for an upload the user starts or turned on, or an update check they can turn off.
- No injection, no graphics or keyboard hooks, no reading of game memory. This is what we can promise. Whether an anti-cheat accepts us is the vendor's decision, so each phase that touches a running game gets a check with real protected games.

## Phases

Each phase ends in something usable. Work happens on `v2`, which merges into `main` when the owner decides.

| # | Phase | Features | Size | Main risk |
|---|---|---|---|---|
| 1 | Foundations and separate voice track | 1, part of 10 | L | Audio sync across three live sources |
| 2 | Mic control and in-game tools | 8, 4, 5, screenshots (7) | L | Keys and overlay while a game has focus |
| 3 | Library and sharing | 6, 2 | M | Deleting the wrong clip; storing secrets |
| 4 | Editor and exports | 3, 9, GIF/WebP (7) | XL | Smooth preview across cuts |
| 5 | Public release | rest of 10 | M | Signing, FFmpeg licence, project name |
| 6 | Optional gallery or bot | 11 | M | Scope creep into the core app |

Why this order:

- Audio comes first because it changes the file format. Every clip recorded before it lacks the voice track for good.
- Bookmarks come before the editor, so there are marked sessions to edit.
- Sharing comes before the editor because it's useful with v1's exports already.
- The editor is the largest and least certain piece, and nothing else waits for it.

### Phase 1: Foundations and separate voice track

Foundations, only what later phases need:

- **Tracks as a list.** Replace `has_mic_track` and the game/mic pairs in `AudioMix` with a list of tracks, each with a kind, volume and mute. v1 clips load as game + mic.
- **Track names inside the file.** Each track's kind is stored as its `handler_name`, so a clip that loses its details file still gets the right controls. Tested: this survives our remux; the usual `title` tag doesn't.
- **App/recorder version check**, using the version the recorder already reports. A mismatched recorder is replaced, so a new app never talks to an old one.
- **CI**: lint and tests on every push.
- **Quick wins**: real monitor names through `DisplayConfigGetDeviceInfo`, and launch at startup.

Voice track:

- Voice is Windows process loopback *including* the voice app's process tree. Game is the same API *excluding* it.
- **While no voice app is running**, game sound uses v1's normal capture and the voice track is silent. When one opens or closes, both switch without restarting the recording, so the tracks in a file never change.
- Windows reports no error for a dead process ID (tested), it just records silence, so the recorder watches the process itself.
- Playback and export get three volume/mute rows. If process loopback isn't available, fall back to game + mic and say so.

Done when: game, voice and mic stay within 60 ms of each other over a 30-minute session; restarting Discord mid-recording loses only the restart itself; v1 clips and configs still open.

### Phase 2: Mic control and in-game tools

**First, before building push-to-talk:** test whether we can see a key press while a game running as administrator has focus. If not, push-to-talk would record silence there, and the design has to change.

- **Noise gate**: threshold with live meter, hold and release, applied before encoding.
- **Push-to-talk**: the key is *observed*, never registered, so Discord and the game still receive it.
- **Bookmarks**: a hotkey appends to `<recording>.events.jsonl`, which survives a crash and moves into the clip's details file when the recording ends. An event is `{ at_ms, kind, source, label }`. The hotkey is one event source; game integrations can become others later.
- **Status HUD**: a long-running mode of `metal-toast` showing recording, replay, mic and bookmark state. Click-through, off by default, hidden from recordings.
- **Screenshots**: PNG of the current captured frame, from the pipeline that's already running.

Done when: Discord PTT still works with the same key bound; the HUD never appears in a clip; frame rate and latency with the HUD on are measured and written down.

### Phase 3: Library and sharing

- **Library**: tags, favourites, and search over title, game and tags. JSON sidecars stay the source of truth, with no database. All clips are already in memory, so this extends the existing search.
- **Quota**: v1 already limits itself to clips Metal TV made. Add favourites, which are never deleted. If favourites alone exceed the limit, it stops and says so.
- **Job queue** for exports and uploads: progress, cancel, retry.
- **Extra files**: one list of the files that belong to a clip, used by delete and rename, so nothing is left behind.
- **Sharing**: a plain list of choices, not a plug-in system. Discord webhook first, then S3-compatible (R2, B2, MinIO) and a plain HTTP endpoint. Copies the link and shows a toast.
- **Secrets** go in Windows Credential Manager, never in `config.toml`.

Done when: quota tests cover every "must not delete" case; an interrupted upload can be retried; with sharing not set up, the app makes no network requests.

### Phase 4: Editor and exports

- **Waveforms** per track, scanned in the background. One method works for every clip. Writing them while recording is worth adding only if long sessions prove too slow.
- **Edit list**: `{ source, in, out }` segments saved beside the clip. Originals are never modified.
- **Render graph**: one place that builds FFmpeg filters, used for stitching, 9:16, blur and GIF/WebP.
- **9:16** with blurred background, **blur presets** per game with boxes stored as fractions of the frame, and **GIF/WebP** by hotkey or from the editor.

Done when: a 40-minute session opens in under 2 seconds; cuts are frame-accurate; preview crosses a cut without a visible stall; an export with blur never contains an unblurred frame.

### Phase 5: Public release

- Installer, updates from GitHub Releases, code signing, bundled FFmpeg, licence files.
- Updates never install during a recording.

### Phase 6: Optional gallery or bot

Lives in `gallery/` in this repository, as its own Cargo workspace (owner's decision, 2026-12-22). It receives uploads through Phase 3's HTTP endpoint. The desktop app never depends on it.

## Key trade-offs

**A mixed track first in every file (recommended).** Most players and websites play only the first audio track. Today that's game sound only. Once voice is split out, a raw clip dropped into Discord would lose your friends' voices too. Store `mix, game, voice, mic`: it costs about 192 kbps on 14 Mbps, and the app ignores the mix.

**What "Game" contains.** "Everything except voice" always has sound, but includes music and browser audio. "Only the game" is cleaner, but silent if the game plays sound from a process we don't expect. Recommended: the first as default, the second as an option. Windows can exclude only one app per stream, so only one voice app can be separated at a time.

**Discord links.** File links from a webhook are signed and expire, so they aren't permanent. We'd copy the link to the Discord *message* instead, which works for members of that server. A lasting public link needs a public bucket or your own domain. S3-style signed links last at most 7 days.

**HUD limits.** A layered window can't draw over exclusive fullscreen, only borderless and windowed modes. The v1 toast has the same limit. A window on top may also cost the game its fastest display path, hence off by default and measured.

**Noise gate and PTT are permanent.** Audio they remove is never recorded. For push-to-talk that's the point; for the gate, defaults must be gentle.

**Blur isn't redaction.** Light blur over text can sometimes be reversed. Use heavy blur and offer solid boxes. The original stays unblurred, so sharing must always go through an export when a preset is active.

**Velopack for installer and updates (recommended).** One tool produces Setup.exe, MSI and delta updates from GitHub Releases, with a Rust library. NSIS would mean writing our own updater.

## Constraints we've confirmed

| Topic | Finding | Source |
|---|---|---|
| Splitting audio by app | Works, including child processes: each tone was absent from the other stream | Tested |
| Minimum Windows for that | Build 20348 by the docs, so effectively Windows 11; older versions get two tracks | Microsoft |
| Hiding the HUD | `WDA_EXCLUDEFROMCAPTURE` works on a layered window with our capture | Tested |
| Discord upload limit | 20 MiB by default, more with Nitro or boosts. The preset is now 20 MB | Discord docs |
| 9:16 with blur | 20 s of clip in 6.6 s | Tested |
| GIF vs WebP | 6 s at 480p, 15 fps: 6.1 MB vs 0.76 MB | Tested |
| Waveform by scanning | 0.6 s per minute of clip, so roughly 25 s for a 40-minute session | Tested, extrapolated |
| "Original" exports | Start at the right moment. Only players that ignore MP4 edit lists would start up to a second early | Tested |
| Repository | Private, with no `LICENSE` file, though `Cargo.toml` says MIT | Checked |

Still to check when we get there:

- Whether key state is readable while an elevated game has focus.
- Which FFmpeg filters an LGPL build includes. `gblur` should be fine, `boxblur` needs GPL. That build also has no x264, so CPU encoding needs another fallback.

## Questions

Decided for Phase 1: a mixed track comes first in every file, and the game track is everything except voice by default.

Before Phase 5:

1. When does the repository become public, and is MIT final? Public updates and free open-source signing both depend on it.
2. What's the final name? Changing it after release is much harder.

## Sources

- [Process loopback parameters, Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/audioclientactivationparams/ne-audioclientactivationparams-process_loopback_mode)
- [SetWindowDisplayAffinity, Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity)
- [Uploading files and signed links, Discord](https://github.com/discord/discord-api-docs/blob/main/developers/reference.mdx)
- [Presigned URLs, Cloudflare R2](https://developers.cloudflare.com/r2/api/s3/presigned-urls/)
- [Windows installers, Velopack](https://docs.velopack.io/packaging/installer)
- [Open-source signing terms, SignPath Foundation](https://signpath.org/terms)
