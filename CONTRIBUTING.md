# Contributing to Metal

Bug reports, ideas and pull requests are all welcome. [ARCHITECTURE.md](ARCHITECTURE.md) is a map of the code.

## Report a bug

[Open an issue](https://github.com/Famanias/metal-tv/issues/new) and say:

- what you did, what you expected, and what happened instead
- the version, shown at the bottom left of Settings
- your Windows version and graphics card
- the lines from around that time in the recorder's log, `%APPDATA%\MetalTV\daemon.log`

Issues are public, and the log has file paths with your Windows user name in them. Look through it before you post it.

For a new feature, please open an issue before you write a lot of code, so we can agree on it first.

## Build the Windows app

You need Windows 10 or 11 (64-bit) and:

- [Rust](https://rustup.rs) with the Visual Studio C++ build tools, which its installer offers to set up. CI uses Rust 1.97.1.
- [FFmpeg](https://ffmpeg.org/download.html), with `ffmpeg.exe` and `ffprobe.exe` on your `PATH`. The tests need a build with x264, such as `choco install ffmpeg`. Installed copies of Metal come with their own FFmpeg, without x264.

```powershell
git clone https://github.com/Famanias/metal-tv
cd metal-tv
cargo build --workspace
```

Build the whole workspace, not only the window: `metal-ui.exe` starts the `metal-daemon.exe` beside it, and that one starts `metal-toast.exe`.

Your build uses the same settings and clips as an installed Metal. Quit that one first, with **Quit Metal** in the tray menu, and then start yours:

```powershell
target\debug\metal-ui.exe
```

Your build can't connect to Google Drive, unless you set `GOOGLE_PC_CLIENT_ID` and `GOOGLE_PC_CLIENT_SECRET` while building, from a Google project of your own.

### Try things without touching your own clips

```powershell
target\debug\metal-ui.exe --clips-dir C:\temp\clips --qa-screen library
target\debug\metal-daemon.exe --pipe \\.\pipe\metal-test --config C:\temp\test\config.toml
target\debug\metal-toast.exe --title "Clip Saved" --hotkey F8 --dump-png C:\temp\toast.png
```

- `--qa-screen` opens a screen directly, with made-up clips if the folder is empty. It never starts the recorder. Useful ones are `empty`, `library`, `library-list`, `library-selected`, `viewer`, `viewer-edit`, `viewer-blur`, `full-screen`, `prep-share`, `jobs`, `shortcuts`, `settings`, `settings-auto-clips`, `settings-audio`, `settings-hotkeys`, `settings-storage`, `settings-share`, `settings-webcam`, `settings-updates` and `drive-idle`. The full list is in `crates/metal-ui/src/main.rs`.
- The recorder with `--pipe` and `--config` runs beside your normal one, with its own settings. Its log goes beside that settings file. Set `clips_dir` in that file too, or it saves into your normal clips folder.
- `metal-daemon.exe --list-targets` prints the windows and displays it could record.
- `metal-daemon.exe --time-capture` logs how long each step of capturing takes. See [capture-timing.md](docs/capture-timing.md).

## Build the Android app

You need JDK 21 and the Android SDK with platform 36. In the `mobile` folder:

```sh
./gradlew :app:assembleTrial
```

The APK is in `app/build/outputs/apk/trial`. It's called `io.github.famanias.metaltv.test`, so it installs beside the real app. Google Drive only accepts keys that it knows, as [mobile/README.md](mobile/README.md) explains. Recording games works without it.

## Check your change

Run what fits what you changed. CI runs the first two on every pull request, but not the gallery's tests.

| Changed | Run |
|---|---|
| `crates` | `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` |
| `mobile` | `./gradlew :app:testDebugUnitTest :app:lintDebug` in `mobile` |
| `gallery` | `cargo test` in `gallery` |

- The tests don't touch your real recorder, settings or clipboard.
- A test that can't run on your PC, for want of a sound device or graphics card, prints `SKIPPED:` and why.
- A few recorder tests have time limits and can fail on a busy PC. Run a failed one again by itself.
- What only a person can check, such as recording a real game, is in [test-before-release.md](docs/test-before-release.md). Add a test there if your change needs one.

`daemon.log` also says how well recording went. Each saved clip and recording gets a line:

```
Clip frames: 1800 written, 3 dropped, 2 repeated: C:\Clips\Game\Game 2026-01-01.mp4
```

`dropped` frames came too fast for FFmpeg. `repeated` ones were written twice to make up for that, and are part of `written`.

## Send a pull request

1. Make a branch from `main`, and keep to one topic per pull request.
2. Follow the [rules that must hold](ARCHITECTURE.md#rules-that-must-hold): no telemetry, nothing injected into games, no reading of game memory, and nothing sent anywhere that the user didn't ask for.
3. Add a test when you fix a bug or add behavior.
4. For a change people can see, add a screenshot. Write text in the app in short, plain sentences.
5. Say what you tried by hand, and on which hardware.

Some things have to change together:

| If you change | Also change |
|---|---|
| The label or kind of a moment in `highlights.rs` | `moments.rs` in `metal-core`, and `Moments.kt` on the phone |
| The details file in `metal-cloud/src/details.rs` | `ClipDetails.kt` on the phone |
| The files kept beside a clip | `COMPANION_SUFFIXES` in `library.rs` |
| The FFmpeg features we use | `packaging/check-ffmpeg.ps1`. They have to be in an LGPL build |

### Add a game

- **To the games Metal recognizes:** add its `.exe` and name to `assets/games.json`.
- **To automatic clips:** the game needs an official way to report kills on the same PC, or a clear sign in the picture. [auto-clipping.md](docs/auto-clipping.md) explains both. The code is in `highlights.rs` and `sight.rs` in `metal-core`, and `game_events.rs` in `metal-daemon`.

Making releases is described in [release.md](docs/release.md) for Windows and [release-android.md](docs/release-android.md) for Android.

By contributing, you agree that your work is released under the [MIT License](LICENSE).
