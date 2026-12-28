# Benchmark: instant replay and recording together

`tools/bench-replay-recording.ps1` measures CPU, GPU, memory and the game's frame rate on your PC in four states: neither on, replay only, recording only, and both on.

## Why

Instant replay and full recording don't share anything today:

- `Engine::start_replay` and `Engine::start_recording` (`crates/metal-daemon/src/engine.rs`) each call `open_real_session`.
- `open_real_session` makes a new `WgcCapture` and new audio captures every time.
- `CaptureSession::start` (`crates/metal-daemon/src/recorder.rs`) then starts a new `ffmpeg.exe` with its own encoder.

So with both on, the game is captured twice and encoded twice. That this costs about twice as much is **a guess until this has been run**. The code only shows that the work is done twice, not what it costs on your PC.

## Before you start

1. Install Metal TV, or build it with `cargo build --workspace --release`. The installed copy is used first. To test another one, add `-AppDir <folder with metal-daemon.exe>`.
2. Download **PresentMon** from [its releases](https://github.com/GameTechDev/PresentMon/releases). Take the single file named like `PresentMon-2.6.1-x64.exe`, not the installer. It must be version 2.3.1 or newer.
3. Quit Metal TV: right-click its tray icon and click **Quit Metal TV**.
4. Start the game, in a place you can repeat: a built-in benchmark on a loop, a replay, or standing still in the same spot. If the game has a frame rate limit or V-Sync, turn it off, or a cost may not show in the frame rate.

## Run it

Right-click Start, open **Terminal (Admin)**, and go to the folder of this repository. PresentMon needs the administrator rights. Then:

```powershell
powershell -ExecutionPolicy Bypass -File tools\bench-replay-recording.ps1 -PresentMon C:\path\to\PresentMon-2.6.1-x64.exe
```

Switch to the game within 15 seconds and stay in it until you hear a beep. With the default settings this takes about 30 minutes. A run in which the game wasn't in front is left out of the results.

| Option | What it does |
|---|---|
| `-Rounds 1` | A quick try. The default is 3 rounds of all four states. |
| `-MeasureSeconds 120` | Measures longer in each state. The default is 60. |
| `-SettleSeconds 30` | Waits a fixed time before measuring. By default it waits until the replay buffer is full. |
| `-Game cs2.exe` | Picks the game by name instead of by what's in front. |
| `-NoFps` | Goes without PresentMon, the frame rate and administrator rights. |
| `-OutDir D:\bench` | Puts results, and the temporary videos, somewhere else. |

It uses your resolution, frame rate, bitrate, buffer length, encoder and sound settings. The webcam, notifications, HUD, hotkeys and voice command are off. Your settings and clips aren't touched. The videos it records, including your microphone if that's on, are deleted after each run.

## Results

They go to a new folder in `%USERPROFILE%\metal-tv-benchmark`:

- `summary.md`: the four states side by side. Start here.
- `runs.csv`: one line per run, with the reason if it was left out.
- `samples.csv`: the readings of about every 2 seconds.
- `environment.json`: your hardware, Windows version and capture settings.
- A folder per run, with the recorder's log and PresentMon's frame times.

## Reading them

- **Encoders running** should be 0, 1, 1 and 2. Any other number makes the run invalid.
- To see what a state costs, subtract **neither**. If **both** minus **neither** is about the sum of **replay only** and **recording only** (each minus **neither**), the two don't share any cost.
- Compare the difference with the range in brackets. If the ranges overlap, run more rounds before concluding anything.
- An empty value or `n/a` means it couldn't be measured, not zero.
- The measuring itself uses a little CPU, equally in all four states.
- It doesn't count frames that Metal TV had to repeat in its own videos.
