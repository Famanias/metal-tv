# Architecture

A map of Metal's code: which programs there are, how they talk to each other, and what to know before you change something. How to build and test is in [CONTRIBUTING.md](CONTRIBUTING.md).

The app was called Metal TV up to version 0.5.0. Names that installed copies depend on, such as `%APPDATA%\MetalTV`, the pipe and the installer ID, keep the old name. They're all in `crates/metal-core/src/brand.rs`.

## Overview

```mermaid
flowchart LR
    subgraph PC["Your PC"]
        UI["metal-ui.exe<br/>library, editor, settings"]
        Daemon["metal-daemon.exe<br/>recorder"]
        Toast["metal-toast.exe<br/>messages and HUD"]
        FF["ffmpeg.exe"]
        Clips[("Clips folder")]
    end
    Drive[("Your Google Drive<br/>optional")]
    Phone["Android app"]
    UI <-->|named pipe| Daemon
    Daemon -->|starts| Toast
    Daemon --> FF
    UI --> FF
    Daemon --> Clips
    UI <--> Clips
    Daemon <--> Drive
    Drive <--> Phone
```

- **The recorder runs by itself.** Closing or crashing the window doesn't stop a replay. The app starts the recorder if it isn't running, and the two talk in lines of JSON over a named pipe (`metal-core/src/ipc.rs`).
- **FFmpeg is a separate program**, never linked in. Windows closes it together with the program that started it (`job_object.rs`).
- **Clips are ordinary files.** There's no database: everything Metal knows about a clip is in small files beside the video.

## Where things are

| Folder | What's in it |
|---|---|
| `crates/metal-core` | What everything shares: settings, clip details, the library on disk, edits, moments, the rules for automatic clips, the pipe's messages, and the list of games (`assets/games.json`). Shows nothing and sends nothing |
| `crates/metal-ffmpeg` | Everything that runs FFmpeg: finding it, choosing an encoder, capture arguments, filters, exports, previews, thumbnails and waveforms |
| `crates/metal-cloud` | Everything that goes onto the internet, except the update check: the HTTP client, sign-in, Google Drive, sharing, and secrets in Windows Credential Manager |
| `crates/metal-daemon` | The recorder: screen and sound capture, the replay in memory, hotkeys, game events, the webcam, the voice command, and uploads to Google Drive and Discord |
| `crates/metal-toast` | The small messages in the corner of the screen, and the status HUD. Drawn without the graphics card, and clicks go through them |
| `crates/metal-ui` | The window: library, player, editor, sharing, settings, tray icon and updates. Made with [egui](https://github.com/emilk/egui) |
| `mobile` | The Android app in Kotlin and Compose, a Gradle project of its own ([README](mobile/README.md)) |
| `gallery` | An optional web page for a group's clips, a Cargo project of its own ([README](gallery/README.md)) |
| `packaging` | Icon, licences, release notes and the scripts that make the installer ([how releases work](docs/release.md)) |

## Files on the PC

| Place | What's there |
|---|---|
| `Videos\Metal\<game>\` | The clips. `Videos\Metal TV` is used if it was there first |
| `<clip>.mp4.meta.json` | Title, game, tags, note, favorite, moments and sound tracks |
| `<clip>.mp4.edit.json` | Cuts, hidden parts and volumes. The video itself never changes |
| `<clip>.mp4.thumb.jpg` | The picture in the library |
| `%APPDATA%\MetalTV\config.toml` | Settings |
| `%APPDATA%\MetalTV\daemon.log` | The recorder's log |
| `%APPDATA%\MetalTV\cloud.json`, `discord.json` | What's on Google Drive, and what still has to be posted to Discord |

A clip can have more files. `COMPANION_SUFFIXES` in `library.rs` lists them all.

## From the game to a clip

1. `engine.rs` finds a running game from the list and starts the replay.
2. Windows Graphics Capture delivers the picture (`wgc.rs`, or `gpu_video.rs` with NVENC), and WASAPI the sound (`wasapi.rs`).
3. FFmpeg turns them into fragmented MP4 and sends it back to the recorder.
4. `ring_buffer.rs` keeps the last part in memory and drops the oldest fragments. Nothing is written to disk.
5. On F8, the voice command or an automatic clip, the fragments become an MP4 in the clips folder, with its details beside it.

A full recording (F9) of the same thing shares that capture, but goes straight to disk.

## Rules that must hold

A change that breaks one of these won't be merged.

- The desktop app is pure Rust. No Electron, WebView2, telemetry or watermarks. No accounts of our own: the only sign-in is to the user's own Google Drive, and it's optional.
- No injection, graphics or keyboard hooks, and no reading of game memory.
- Never record the whole screen because a chosen window or game is missing.
- Network requests are only made for an upload the user starts, for posting new clips to their Discord channel once they've turned that on, for signing in to Google Drive and keeping clips and the phone's changes in step with it, and for an update check they can turn off. While Google Drive isn't connected, neither program contacts Google. The app itself does so only while the user signs in.
- Automatic clips only talk to games on this PC, over the interfaces that those games offer officially, or look at the picture that's being recorded anyway.
- Secrets go in Windows Credential Manager, never in `config.toml` or a log. The address of an unfinished Drive upload works like a password too, but has to survive a restart, so it's in `cloud.json`. It and the user's email address are never logged.
- The storage limit only deletes clips with `made_by_us`, and never favourites or the newest clip.

## The recorder

- **Recorder** (`metal-daemon`): decisions are in `engine.rs`, tested with a pretend window. `main.rs` only connects hotkeys, IPC and threads.
- **Video**: with NVENC on an NVIDIA card, `gpu_video.rs` converts and encodes frames on the card through Media Foundation, and FFmpeg only packs the result with the sound. Other cards and encoders take the old way, `wgc.rs` to FFmpeg through normal memory, and so does NVIDIA if the first way can't start. If it fails while running, it isn't used again until the recorder restarts.
- **Audio**: files hold mix, game, voice, mic. `Engine::audio_sources` picks the sources; the mic is wrapped in `GatedMic`, which applies the noise gate and push-to-talk. `AudioPacer` corrects clock drift.
- **Webcam** (off by default): drawn onto each frame before encoding (`Overlay` in `webcam.rs`), so it's part of the clip and can't be moved or removed afterwards. The replay and a recording share one reader, because many cameras allow only one user. It opens with the first of them and closes with the last, and never opens while the switch is off.
  - `metal-daemon/src/camera.rs` lists and reads cameras through Media Foundation. `WebcamSpot::place` in `metal-core/webcam.rs` decides where the picture goes, for the recorder and for the settings (`metal-ui/views/webcam_card.rs`) alike. `x` and `y` are parts of the room left over, not of the picture.
  - A camera problem never stops or delays capture: the clip has no webcam in it, `CaptureStatus::webcam` says why, and it's tried again. The hotkey only pauses it, and doesn't change the settings.
  - Screenshots leave it out unless `webcam_in_screenshots` is on. Webcam pictures are never logged, or saved outside a clip, recording or screenshot.
- **Voice command** (`voice_clip.rs`, off by default): Windows' own speech recognition (SAPI) listens to the replay's `GatedMic` for "Metal, clip that", then does what the clip hotkey does. The `measure` test shows what changing its decoy phrases does.
  - It only understands an American accent, so players can teach it their own voice (Settings > Audio Tracks). `metal-core/voice_match.rs` then compares sound with sound (mel cepstra and dynamic time warping) and knows no words at all, and Windows' recognition isn't loaded. The app learns it with `Teacher` and saves `voice.json` beside the settings: numbers that describe the sound, from which no speech can be played. The recorder looks at that file's date once a second.
  - If listening fails, it's tried again after 15 seconds.
- **Automatic clips** (off by default; background in [auto-clipping.md](docs/auto-clipping.md)): `metal-core/highlights.rs` decides, `metal-daemon/game_events.rs` listens.
  - Counter-Strike 2 and Dota 2 post their state to `127.0.0.1:31985`, because of a file that `install_configs` puts into their settings folders. League of Legends is asked at `127.0.0.1:2999` while its match runs. `ask_local_game` in `http.rs` is the only request that accepts any certificate, and it refuses every address but this PC.
  - Valorant and Marvel Rivals report nothing, so `metal-core/sight.rs` looks for the player's kills in the recorded picture ten times a second: rows with a yellow frame in Valorant, and the KO banner starting over in Marvel Rivals. `Engine::point_eyes` says which capture to look at, and `watch_screen` does it. With NVENC, `next_glimpse` in `gpu_video.rs` takes the copy that the call before it started, so the video never waits.
  - `Highlighter` waits 15 seconds after a kill (25 in Counter-Strike 2 and Valorant), so a fight is one clip. `Engine::take_highlights` hands out what's ready once a second. These saves don't set `saving`, so the clip hotkey isn't blocked by one. `ReplayHandle::flush_part` saves only that part of the replay.
  - If the replay ends first, `keep_highlight` asks for the clip then. During a recording, kills are only marked.
- **Recording**: writes `<clip>.recording`, remuxed to `.mp4` on stop. Leftovers are recovered when the recorder starts.
- **Markers**: F10 goes to the recording and to the replay. The replay keeps its marks in `FragmentRingBuffer`, so they leave with their fragment and when the replay restarts. A clip's markers are counted back from when its newest fragment arrived.

## Clips and editing

- **Moments** (`metal-core/moments.rs`): a marked moment is a `SessionEvent` in the clip's details. `MomentKind::of` picks its icon from `kind` and `label` alone, and the phone has the same rule, so a new label in `highlights.rs` has to be added in both. Only bookmarks can be renamed and deleted. They go by `at_ms`, so a clip never has two at the same one. Every change goes through `update_clip`. `metal-ui/views/moments.rs` shows them on the timeline, in the list and in full screen; the filter is only for the open clip and isn't saved.
- **Edits** (`metal-core/edit.rs`): cuts, blur, volumes and trim are saved in `<clip>.mp4.edit.json`. The clip is never changed. While a clip is open, the current volumes and trim are in `ViewerState` (`tracks`, `trim_*`), so Undo leaves them alone; `edit_to_save` puts them in the saved form. They're saved when the mouse button is released, and `keep_edit` saves them however the clip is left.
- **Notes and albums**: notes are `note` in the details file. `MetalApp::keep_note` saves the box however it's left, and exported copies start without one. An album is a tag: `details.rs` has the spelling rules, and the library filter and `album_modal.rs` use them. `albums.rs` keeps a folder of shortcuts for each album in `<library>\Albums`. It only follows: nothing is read back from there, and it only removes shortcuts with its own description.
- **Files of a clip**: `COMPANION_SUFFIXES` in `library.rs`. Rename and delete work from it, so add new kinds there. Deleting moves them to the Recycle Bin, or refuses if Windows can't (`metal-ui/recycle.rs`); only the storage limit deletes for good. The edit file of a clip with hidden parts or muted sound stays behind, so a restored video keeps them.
- **New clips**: `is_new` in the details file, set by the recorder and by importing, and left out once a clip was opened. Files from older versions don't have it, so those clips aren't new.
- **Importing** (`metal-ffmpeg/import.rs`): a job like an export, `Then::Import`. It copies a video into `Imported` as MP4 and only converts what can't be in one. A clip with something hidden or muted is refused, because the note of that wouldn't come along.
- **Pictures** (`metal-ffmpeg/render.rs`): the one place that builds filters, for preview, exports and GIFs. Boxes are hidden first.
- **Saved pictures** (`save_frame.rs`): the player's own timeline at the video's full size, so they show what's on screen. They go into `Screenshots`, named like the recorder's.
- **Thumbnails** (`metal-ffmpeg/thumbnail.rs`): `generate_thumbnail` reads the edit file itself, for the chosen moment and the hidden parts. A thumbnail gets the edit file's date, so one with another date is out of date if that file hides something or names a moment. The scan deletes those and makes new ones. `MetalApp::keep_thumbnail` does it for the open clip, once hiding is finished.
- **Jobs** (`metal-ui/jobs.rs`): exports, GIFs and uploads run one at a time. FFmpeg writes `.part` files, renamed once complete.

## The window

- **Look** (`metal-ui/theme.rs`, `widgets.rs`): "Poster". Clip pictures fill the window, titles are in Anton capitals (`poster`; Inter for scripts Anton lacks, and Windows' own font for Japanese, Korean or Chinese, loaded only when a title needs it). Amber is only for the main action, what's selected or playing, and favorites. The title bar lies over the pictures, so whatever touches an edge of the window keeps `EDGE_CLEARANCE` free for resizing it.
- **Settings page**: `config` is what the page shows, `saved_config` what was last saved. While they differ the page says so, and so do the library and the quit dialog. Whatever saves outside of Save Settings goes through `change_setting`, which leaves the waiting changes alone.
- **Library pictures**: `BigPicture` makes the newest clip's large picture with `large_picture` in `thumbnail.rs`, which covers what's hidden, and keeps only one. Small ones are read three per frame and let go of once they've scrolled away. A clip whose new thumbnail isn't made yet (`MetalApp::uncovered`) shows no picture at all.
- **Preview in a card** (`hover.rs`): `SilentLoop` in `playback.rs` plays the clip's saved edit through the usual filters, in one FFmpeg with one thread, a low priority and 30 pictures a second. It ends with the job when the mouse leaves. FFmpeg has the video open, so call `HoverPreview::stop` before renaming or deleting one from the library without a dialog.
- **Selecting clips** (`views/selection.rs`): by file, and only what's shown stays selected, so nobody deletes what they can't see. The same file knows what the mouse is dragging: a box, or clips. `views/clip_rows.rs` decides where clips and date headings go, and lays out only the rows in view. `app/clips.rs` does things with several clips: Copy, Favorite, albums, Delete and Undo.
- **Undoing a delete**: `recycle` says where each file went in the Recycle Bin, and `put_back` moves them back, the video last. It never replaces a file. Albums and Google Drive need nothing extra: tags are in the details file, and `cloud.json` goes by the clip's ID, which is in there too.
- **Dragging out** (`drag_out.rs`): while the mouse is in the window, letting go over an album adds to it. Once it leaves, or is over another program's window, Windows takes over with `SHDoDragDrop`, always as a copy. That runs its own message loop until the drop, so it's started from a timer, outside egui and winit. What may not leave the PC is left out, as with Copy (`files_to_send`).
- **From clip to clip**: `shown_clips` in `library.rs` is the one list of what the library shows, in its order. `MetalApp::order` remembers it for Page Up and Page Down, so a clip that no longer fits the filter keeps its place. `open_other_clip` deletes the thumbnail of the clip that's left if it may show what was just hidden.
- **Full screen** (`views/full_screen.rs`): the same viewer and player, without the page around the video. winit makes the window borderless and puts it back. eframe's saved window is left alone meanwhile, or the next start would open in full screen.
- **Playback speed**: only in the player. `ViewerState::speed` goes to `Playback`, where `at` is clip time and `due` and the clock are playing time. `spawn_video_preview` changes the timing before the filters, so hidden parts stay covered and exports don't change. It starts at 1x for every clip.
- **Keys**: `views/viewer_keys.rs` has the ones for watching and trimming, `views/shortcuts.rs` the table that the user sees (`?` or F1). Every shortcut asks `keys_are_free` in `widgets.rs` first, so it never acts while a field or button has the keyboard, or a menu or dialog is open.

## What leaves the PC

- **Leaving the PC**: hidden parts and muted sound (muted or at 0%) never do.
  - `original_is_shareable` in `edit.rs` is the rule for a clip's own file. Any muted sound counts, because the file's full mix holds all of it. The library's Copy and Show in folder ask `MetalApp::private_in`, which also looks at the open clip, saved or not.
  - `check_may_leave` in `jobs.rs` runs before every copy or upload of an export. It compares what was hidden and could be heard when the file was made with what the saved edits of the clip and every joined clip say now. If that doesn't fit, or a clip was renamed or deleted, the file stays here and Try Again makes a new one. `MetalApp::shareable_file` does the same for "Reveal in Explorer".
  - `Sources::load` in `render.rs` applies what each clip's own edit hides and mutes. FFmpeg is always told which sound tracks to use: by itself it takes the full mix.
  - An export's details list every clip in it (`made_from`), with what was hidden and could be heard. `FsLibraryStore::private_since` compares that with what those clips hide and mute now, for the library's Copy, sharing an export, and exporting it again. The list follows a rename, and a deleted clip's edit file stays behind, also when the storage limit deletes it.
  - Exports from before that are linked by title in the library scan (`link_old_exports`). Not covered: those that were renamed, or whose original was, and other clips joined into them.
- **Google Drive** (off until connected): the app signs in, the recorder uploads, and both use the crate `metal-cloud`.
  - `signin.rs` opens Google's page in the browser and asks only for `drive.file`: the files Metal made. The app keeps the refresh token in Credential Manager and sends `DriveChanged`. Disconnecting deletes it, but doesn't revoke it at Google, because that would sign the phone out too.
  - Signing in needs `GOOGLE_PC_CLIENT_ID` and `GOOGLE_PC_CLIENT_SECRET` in the environment when building. Without them the card says that this copy can't connect.
  - The recorder's `uploader.rs` has one thread in Windows' background mode, which never holds the engine's lock while it uses the network, a file or the database. It uploads clips made after connecting; right-click sends `UploadClip` for any other. It waits for a full recording, a listed game or a full-screen program, and stops with 2 GB left on Drive.
  - Each clip is three files: the details and the preview picture first, then the unchanged video in pieces of 8 MB. File IDs are saved before uploading, so trying again never makes a second copy, and a clip is `done` once size and MD5 match. Changed details are sent again, also during a game.
  - `cloud.json`, beside `config.toml`, has what's on Drive per account. Only the recorder writes it. The app (`metal-ui/drive.rs`) reads it at the start and whenever `DriveStatus::version` changes.
  - `drive_videos_only` in the settings leaves out the details and the picture. Files already on Drive stay, and turning it off sends what's missing. The phone must treat a clip without a details file as one that may have hidden parts: not share it, and say so.
  - `drive_favorites_only` lets a new clip upload by itself only once it has a star. The recorder copies it to `favorites_only` in `cloud.json`, so the uploader, the storage limit and the library's badges follow one rule: `CloudState::is_wanted`. A clip that was asked for or whose upload has started (`upload_size` isn't 0) goes on without a star. If a clip stops waiting after its details went to Drive, they stay there and are kept up to date, but name a video that may never come.
  - The library's badges come from `DriveLink::badge`, and `DriveActivity::Uploading` has the clip's ID. The toolbar's Google Drive filter turns itself off on disconnecting.
  - How full Drive is goes out in `DriveStatus` with every look at the account: before each video, and every half hour with nothing to upload and no game open.
  - The details file has a `kind` (`clip`, `session` or `export`, the library's label), which older files don't have. The details file names joined parts by clip ID, because Windows paths have user names in them.
  - Deleting a clip here leaves its copy on Drive. The storage limit skips clips that are waiting to upload, unless uploads have stopped.
- **Posting new clips to Discord** (`metal-daemon/discord.rs`, off by default): `ShareConfig::discord_new_clips`, which only counts while Discord is the service. Every `SaveJob` hands its clip to `NewClips`, except full recordings.
  - It waits like the Google Drive uploads: for a full recording, a listed game or a full-screen program. If one of those starts in the middle, the clip starts over later.
  - What's sent is always a new 20 MB file, made from the clip's saved edit at that moment and deleted afterwards. The edits are read again before sending, and if one changed, the file is made again. `check_may_leave` in `jobs.rs` isn't used, because this file never gets into the library.
  - `discord.json`, beside `config.toml`, has the clips that wait. A clip is taken out before its upload starts, so a crash can't post it twice. `SendError::Unconfirmed` means that everything was sent but no answer came: that isn't tried again either. Other failures are, up to 10 times.
  - Turning it off forgets the clips that wait. The storage limit doesn't know about them, so it may delete one first.
- **Phone app** (`mobile/`, Android, its own Gradle project): reads the files that the recorder uploads and adds its own, marked `by=phone`. `uploader/arrivals.rs` downloads those into the library and marks them `by=pc`; from then on they're clips like any other. Links are files marked `by=link`, which neither side lists as clips. `MovieMaker.kt` makes videos with everything hidden or muted left out, by the same rules as `render.rs`, and `MovieMakerTest.kt` checks real ones on an emulator in CI. `ClipDetails.kt` there has to follow `metal-cloud/src/details.rs`: a new field is fine, but anything that an older phone app would get wrong needs a higher `DETAILS_VERSION`. PC and phone share one Google project, so neither may revoke the access at Google.
- **Updates** (`metal-ui/updates.rs`): through Velopack, from the GitHub releases of `UPDATE_REPO` in `brand.rs`. `None` there turns them off completely. Installing is refused while recording or while a job runs.

## Known gaps

- The desktop editor has no redo, and part edges can't be dragged.
- GIFs aren't listed in the library; they're in `exports`.
- Velopack is a preview version, because the stable one uses a `zip` crate with known security holes.
- Uninstalling, or running Setup over an installed copy, stops the recorder without warning. The recording can be recovered.
