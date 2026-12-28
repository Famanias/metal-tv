# Metal TV against Medal

A repeatable test on one Windows gaming PC. It answers one question: with the same recording settings, what does each app cost while you play, and what do you get for it?

It extends test C8 in [test-before-release.md](test-before-release.md). Nothing here has been measured yet: every result is blank until you fill it in.

**Lines marked GUESS** weren't checked on your PC. Correct them before you start.

| What | Assumed | Yours |
|---|---|---|
| Graphics card | GUESS: one NVIDIA, AMD or Intel card with an H.264 encoder | |
| Windows | GUESS: Windows 11 | |
| Screen | GUESS: one screen, 1080p or higher | |
| Time needed | GUESS: 5 hours for both games, can be split after any part | |

### The games

Chosen by the owner: **Marvel Rivals** and **VALORANT**. Metal TV knows both. Do parts 4 and 6 once for each game, and part 5 only in Marvel Rivals.

| | Marvel Rivals | VALORANT |
|---|---|---|
| Program | `Marvel-Win64-Shipping.exe` | `VALORANT-Win64-Shipping.exe` |
| Scene to repeat | The built-in **Performance Test**, in Settings > [Display](https://dotesports.com/marvel/guides/marvel-rivals-optimized-client) | A [replay](https://www.thespike.gg/valorant/beginner-guides/valorant-replay-system-guide) of one of your matches: Career > the match > Replay |
| Do it the same way each time | Start the test, and press F11 when its picture appears | Same round, same player's view, normal speed. Pause at the start of the round, press F11 and play |
| Check first | GUESS: it runs for 60 seconds or longer. If not, add `-Seconds` with a shorter time to **every** run | Replays stop working after a game update, so finish all nine blocks before the next one |

A live match differs every time, so it can't show a difference of a few percent. A replay may load the PC differently from playing, so its frame rate isn't what you get in a match. The comparison is still fair, because all three watch the same one.

**Anti-cheat.** Both games have one, and VALORANT's runs all the time. PresentMon and the script only read what Windows reports, and don't put anything into the game. Neither Riot nor NetEase was found saying that this is allowed, so the choice is yours. Never measure in a ranked match, and if either game complains, stop and note it. Don't use CapFrameX or another tool with an overlay here: [CapFrameX puts code into the game](https://github.com/CXWorld/CapFrameX/issues/466) even with its overlay hidden.

## 1. What is measured

| Measure | How | Better |
|---|---|---|
| Average frame rate | Frames in 60 seconds, counted by PresentMon | Higher |
| 1% low | The average of the slowest 1% of frames, as a frame rate. Shows stutter | Higher |
| CPU | Share of the whole processor used by the recorder's programs | Lower |
| GPU | Share of **3D** and of **video encoding** used by the recorder's programs, and 3D for the whole PC | Lower |
| Memory | Private working set of the recorder's programs, the same as **Memory** in Task Manager | Lower |
| Time to save | From pressing F8 until the clip's file stops changing | Lower |
| Clip quality | The file's facts, and a blind comparison by eye | Higher |
| Opening time | From starting the app until its first window | Lower |

Every measurement in a game is also done with **no recorder**. That baseline shows what the game does by itself.

### Metal TV's own targets, from [spec.md](spec.md)

| Target | Limit | Where in the spec |
|---|---|---|
| Window opens | under 300 ms | Goals |
| Memory of `metal-ui.exe`, idle | 45 MB at most, 15 to 35 MB intended | Section 4, and Goals |
| Memory of `metal-daemon.exe`, idle | 25 MB at most | Section 4 |

The spec calls the first program `metal-tv.exe`; the one that ships is `metal-ui.exe`. It also names a 2-minute replay, but the default in `config.rs` is 60 seconds, and this test follows `config.rs`. These limits are for Metal TV only. Medal's numbers go beside them for comparison.

## 2. Prepare, once

1. **Install** the newest [Metal TV release](https://github.com/Famanias/metal-tv/releases) and the newest [Medal](https://medal.tv). Sign in to Medal. Don't use a build from `target\debug`.
2. **Make folders:** `C:\Bench`, `C:\Bench\MetalTV`, `C:\Bench\Medal`. Copy [medal-benchmark.ps1](medal-benchmark.ps1) into `C:\Bench`.
3. **Get PresentMon,** Intel's free frame counter. Download the console program (`PresentMon-<version>-x64.exe`) from its [releases page](https://github.com/GameTechDev/PresentMon/releases) and save it as `C:\Bench\PresentMon.exe`.
4. **Turn off other recorders and overlays:** Xbox Game Bar background recording, NVIDIA or AMD instant replay, Steam recording, Discord's overlay, OBS. Close Discord, browsers and launchers you don't need.
5. **Quiet the PC:** plug in a laptop, choose one Windows power mode and keep it, pause Windows Update and cloud syncing, and close Phone Link and RGB tools if you can.
6. **Set each game** and don't touch it again: borderless or windowed full screen, your screen's own resolution, V-Sync off, and no frame limit, also not in menus or in the graphics driver. In Marvel Rivals, also turn **Frame Generation Mode** off. Write the settings down.
7. **Administrator:** Marvel Rivals may run as administrator, and then F8 only reaches apps that do too. If Metal TV shows **Hotkeys Blocked**, click **Restart as Administrator**. Start Medal with right-click > **Run as administrator**. Do the same for both apps, in all blocks of that game.

### Same settings in both apps

Metal TV's defaults come from `crates/metal-core/src/config.rs`. Medal's names come from its help pages, read in December 2026: [settings](https://support.medal.tv/support/solutions/articles/48001271487-getting-to-know-medal-s-settings), [video quality](https://support.medal.tv/support/solutions/articles/48001159618-video-quality-settings-guide), [overlay](https://support.medal.tv/support/solutions/articles/48001271094-medal-overlay-faq). They don't say what Medal's defaults are, so set each one by hand. Medal may have renamed something since.

| Setting | Metal TV | Medal: gear at the lower left |
|---|---|---|
| Resolution | **1080p** | Recording > Quality > **Custom** > 1080p |
| Frame rate | **60 fps** | 60 |
| Video bitrate | **14 Mbps** (`video_bitrate_kbps = 14000`) | **14M**, see below |
| Codec | H.264, the only one | **H.264** |
| Encoder | Auto, which prefers the graphics card | Video Encoder: **GPU** |
| Clip length | Replay Length **1 min** | Recording > Clip Settings > Clipping Hotkeys: **1 minute** |
| Clip key | **F8** | **F8**, and no second hotkey |
| Sound | Everything, plus microphone | Recording > Audio: **all PC audio**, plus the same microphone |
| Noise removal, push-to-talk | Off | Off |
| Webcam | Off | Video Overlays: camera off |
| Overlay | **Show Status While Playing** off | Overlay > Enable Overlay: **Off** |
| Automatic clips, voice clips, full recordings | Off | Off: Auto Clipping, Voice Clipping, **Automatically Record Entire Game Session** |
| Starts with Windows | Off | Off |
| Uploads | Google Drive not connected | Auto upload **Never**, Cloud Sync off |
| Clips folder | Settings > Storage > Save Folder: `C:\Bench\MetalTV` | Cloud & Storage > PC Storage: `C:\Bench\Medal` |

1. **Metal TV:** if Google Drive is connected, disconnect it in Settings, or the test clips get uploaded. Connect it again at the end. Then close Metal TV with the X and **Confirm**. In File Explorer, open `%APPDATA%\MetalTV` and rename `config.toml` to `config.mine.toml`. Metal TV now starts with its defaults. Open it, set the clips folder, and click **Save Settings**.
2. **Medal:** set everything in the table. Also look at **Custom Game Settings**: a preset for your game would override it.
3. **If Medal won't take 14M,** pick the nearest value it offers and give Metal TV the same one. Metal TV has no switch for this: close it, and change `video_bitrate_kbps` in `%APPDATA%\MetalTV\config.toml`, such as `15000` for 15M. Write down which value you used.

### Check the measuring script

Every part of the script was tried on GitHub's Windows machine, with a test video as the game and a stand-in for Medal. That machine has no graphics card, so it **hasn't been tried with a real game, Medal, or hardware encoding**. Do that before relying on it.

1. Right-click Start, open **Terminal (Admin)** and type:

   ```powershell
   cd C:\Bench
   powershell -ExecutionPolicy Bypass -File .\medal-benchmark.ps1 -Mode Run -App Baseline -Game Marvel-Win64-Shipping.exe -Seconds 20 -Note "warm-up"
   ```

2. Go to the game and press **F11**. Wait for the beep. If F11 does something in your game, clear that key there.
3. **Expect:** a list with `AvgFps`, `Low1Fps` and more, and a new line in `C:\Bench\results\runs.csv`. The frame rate is close to what the game itself shows.
4. Open Metal TV, wait until its status says **Replay on**, and do it again with `-App MetalTV`.
   - **Expect:** `AppMemoryMB` is close to the total of `metal-ui.exe`, `metal-daemon.exe` and `ffmpeg.exe` in Task Manager. `AppGpuVideoPct` is above 0, which shows that the graphics card does the encoding.
5. Quit Metal TV, open Medal, and do it with `-App Medal`. Compare with Task Manager in the same way.

If something doesn't match or the script stops with an error, use [Measuring by hand](#measuring-by-hand).

From here on, `bench` means `powershell -ExecutionPolicy Bypass -File .\medal-benchmark.ps1`. To type it that way, enter this once in each new window:

```powershell
cd C:\Bench; function bench { powershell -ExecutionPolicy Bypass -File .\medal-benchmark.ps1 @args }
```

## 3. Opening time and idle memory

No game is open in this part. Use a **normal** Terminal window here, not an administrator one, so the apps start as they usually do.

1. Find each app's program: right-click its Start menu entry > **Open file location**, then right-click the shortcut > **Properties** > **Target**. GUESS: `%LOCALAPPDATA%\MetalTV-App\current\metal-ui.exe` and `%LOCALAPPDATA%\Medal\Medal.exe`.
2. Restart Windows, wait 3 minutes, and measure the first opening. Use the paths you found:

   ```powershell
   bench -Mode Open -App MetalTV -Exe "$env:LOCALAPPDATA\MetalTV-App\current\metal-ui.exe" -Note "after restart"
   ```

3. Close Metal TV completely (X, **Confirm**) and measure 5 more with `-Note "again"`, closing it each time.
4. Do steps 2 and 3 for Medal, with `-App Medal`. To close it completely, right-click its tray icon > **Quit Medal**, and end what's left in Task Manager. If its first window is only a loading picture, write that down: the time is to that picture, not to a usable app.
   - **Expect:** Metal TV is under 300 ms in the "again" openings. The script is accurate to a few hundredths of a second.
5. Open Metal TV on its library, leave it alone for 5 minutes, and measure:

   ```powershell
   bench -Mode Idle -App MetalTV -Note "window open"
   ```

6. Minimise it, wait 5 minutes, and measure with `-Note "minimised"`. Do both for Medal, too.
   - **Expect:** `MemoryEachMB` shows `metal-ui` at 45 or less and `metal-daemon` at 25 or less.
7. Close Metal TV completely and look in Task Manager > **Details**.
   - **Expect:** no `ffmpeg.exe` left from it.

## 4. Frame rate, CPU, GPU and memory

Nine blocks for each game, in this order. Finish one game before the other. Changing the order each round keeps a PC that warms up from favouring one app.

| Round | First | Second | Third |
|---|---|---|---|
| 1 | Baseline | Metal TV | Medal |
| 2 | Metal TV | Medal | Baseline |
| 3 | Medal | Baseline | Metal TV |

Use the **administrator** Terminal. For each block:

1. Close the game, Metal TV and Medal completely.
2. Open the app of this block, or none for Baseline. Minimise its window.
3. Start the game. With an app, press F8 after 90 seconds and check that a clip appears in its folder. This proves it's recording, and its replay is full by now.
4. **Warm-up:** play the scene once without measuring.
5. **Measure twice.** Start this, go to the game, start the scene, and press **F11** at the same moment each time. Don't touch anything until the beep.

   ```powershell
   bench -Mode Run -App MetalTV -Game Marvel-Win64-Shipping.exe -Note "round 1"
   ```

That gives 6 runs for each of Baseline, MetalTV and Medal in each game. Don't press F8 during a run. If something disturbed one, such as a notification, open `runs.csv`, start its note with `bad`, and do that run again. Decide that before you look at the numbers.

## 5. Time to save a clip

1. Open only Metal TV, start Marvel Rivals, and play in the practice range for 90 seconds.
2. In the administrator Terminal, start this and go back to the game:

   ```powershell
   bench -Mode Save -App MetalTV -Folder C:\Bench\MetalTV
   ```

3. Press **F8**, keep playing until the beep, and press F8 again, 10 times in all. The minute in between fills the replay again.
4. Do the same with Medal, `-App Medal` and `-Folder C:\Bench\Medal`.
   - **Expect:** 10 clips in each folder and 10 times in `saves.csv`. No time means that no clip came within 60 seconds. Count those as failed saves.

The time includes what an app does on purpose before writing, because you wait for that too. Medal may keep a clip elsewhere before it appears in the folder; the script counts until the last change in the folder.

## 6. Clip quality

1. In each game and with each app, save **2 clips** of the scene from part 4, pressing F8 at the same moments. Choose one fast moment, and one with small text and thin lines, such as the score, names and the crosshair.
2. Read the facts of each clip. `ffprobe.exe` is in the same folder as `metal-ui.exe`:

   ```powershell
   & "$env:LOCALAPPDATA\MetalTV-App\current\ffprobe.exe" -v error -show_entries "stream=codec_type,codec_name,width,height,avg_frame_rate,bit_rate:format=duration,size" -of default=nw=1 "C:\Bench\Medal\clip.mp4"
   ```

   - **Expect:** 1920 x 1080 (less high on a wide screen), `h264`, about 60 frames a second, about 60 seconds, and a video `bit_rate` near 14000000. If the two bitrates differ by more than 10%, say so next to the scores, because the higher one has an advantage.
3. **Compare blind.** Ask someone to copy each pair into a folder as `A.mp4` and `B.mp4` in an order you don't know, and to write it down. Alone, let a coin decide, and score a day later.
4. Watch both at full screen, then pause at the same frame. Give 1 (bad) to 5 (like the game) for each line of the template. Uncover the order after all scores are in.

Don't watch the clips on Medal's website for this: Medal may compress uploads. Compare the files in the folders.

## 7. Finish and read the results

1. Get the medians, with the lowest and highest value:

   ```powershell
   bench -Mode Summary
   ```

2. Copy the template below to `docs/medal-benchmark-results-<date>.md` and fill it in. Keep `C:\Bench\results` too.
3. Put your own settings back: close Metal TV, delete `config.toml` in `%APPDATA%\MetalTV`, and rename `config.mine.toml` to `config.toml`. Then restore Medal's settings and whatever you turned off.

**How to decide**

- Compare medians, never the best run.
- **Cost in frame rate** = (Baseline - app) / Baseline x 100%.
- **Noise** = (highest - lowest) / median x 100% of the Baseline runs. A difference between the apps that's smaller than the noise is a **tie**.
- If the noise is above 5%, the scene isn't repeatable enough. Choose another and redo part 4.
- If the game is held back by a frame limit, all three are the same and the test says nothing. Remove the limit.
- One PC and two games don't speak for all. Name them whenever you quote a result.

## Measuring by hand

If the script doesn't work, use the same order, scenes and number of runs.

- **Frame rate:** start PresentMon by itself in an administrator Terminal, and open the file it makes in a spreadsheet:

  ```powershell
  C:\Bench\PresentMon.exe --process_name Marvel-Win64-Shipping.exe --output_file C:\Bench\run1.csv --delay 10 --timed 60 --terminate_after_timed --no_track_gpu --no_track_input --no_track_display
  ```

  The average frame rate is 1000 divided by the average of the `MsBetweenPresents` column. The 1% low is 1000 divided by the average of its largest 1%.
- **CPU, GPU, memory:** Task Manager > **Processes**. Expand the app and read it at 20, 40 and 60 seconds. For Metal TV, add up `metal-ui`, `metal-daemon` and `ffmpeg`. In **Details**, right-click a column > **Select columns** to add **GPU** and **GPU engine**.
- **Time to save, opening time:** film the screen and keyboard with a phone at 60 frames a second or more, and count the frames.

## Results template

```markdown
# Metal TV against Medal: results of <date>

## Setup

| | |
|---|---|
| Processor | |
| Graphics card and driver | |
| Memory | |
| Clips are on (SSD / hard disk) | |
| Windows version and power mode | |
| Screen resolution and refresh rate | |
| Marvel Rivals: version, settings, scene | |
| VALORANT: version, settings, replay and round | |
| Apps run as administrator (yes / no) | |
| Metal TV version | |
| Medal version, free or Premium | |
| Bitrate used in both | |
| Settings that couldn't be matched | |
| Measured with (script / by hand) | |

## While playing: Marvel Rivals (median of 6 runs, lowest to highest in brackets)

| | Baseline | Metal TV | Medal |
|---|---|---|---|
| Average frame rate | | | |
| 1% low | | | |
| Cost in average frame rate | - | % | % |
| Cost in 1% low | - | % | % |
| CPU, app | - | % | % |
| CPU, whole PC | % | % | % |
| GPU 3D, app | - | % | % |
| GPU video encoding, app | - | % | % |
| GPU 3D, whole PC | % | % | % |
| Memory, app | - | MB | MB |
| Highest memory, app | - | MB | MB |

Noise of the Baseline: average __ %, 1% low __ %
Runs thrown out, and why:

## While playing: VALORANT (median of 6 runs, lowest to highest in brackets)

| | Baseline | Metal TV | Medal |
|---|---|---|---|
| Average frame rate | | | |
| 1% low | | | |
| Cost in average frame rate | - | % | % |
| Cost in 1% low | - | % | % |
| CPU, app | - | % | % |
| CPU, whole PC | % | % | % |
| GPU 3D, app | - | % | % |
| GPU video encoding, app | - | % | % |
| GPU 3D, whole PC | % | % | % |
| Memory, app | - | MB | MB |
| Highest memory, app | - | MB | MB |

Noise of the Baseline: average __ %, 1% low __ %
Runs thrown out, and why:

## Saving a clip (10 each)

| | Metal TV | Medal |
|---|---|---|
| Median time | s | s |
| Lowest to highest | | |
| Failed saves | of 10 | of 10 |

## Opening and idle

| | Target | Metal TV | Met? | Medal |
|---|---|---|---|---|
| Opens after a restart | - | ms | - | ms |
| Opens again (median of 5) | under 300 ms | ms | | ms |
| Idle memory, window open: `metal-ui.exe` | 45 MB at most | MB | | - |
| Idle memory, window open: `metal-daemon.exe` | 25 MB at most | MB | | - |
| Idle memory, window open: whole app | - | MB | - | MB |
| Idle memory, minimised: `metal-ui.exe` | 45 MB at most | MB | | - |
| Idle memory, minimised: `metal-daemon.exe` | 25 MB at most | MB | | - |
| Idle memory, minimised: whole app | - | MB | - | MB |
| Idle CPU, minimised | - | % | - | % |
| No `ffmpeg.exe` left after closing | none | | | - |

Medal's first window was (the app / a loading picture):

## Clip files

| | Rivals fast: Metal TV | Medal | Rivals detail: Metal TV | Medal | VALORANT fast: Metal TV | Medal | VALORANT detail: Metal TV | Medal |
|---|---|---|---|---|---|---|---|---|
| Width x height | | | | | | | | |
| Frames a second | | | | | | | | |
| Video bitrate | | | | | | | | |
| Length | | | | | | | | |
| File size | | | | | | | | |

## Clip quality, scored blind (1 to 5)

| | Rivals fast A | B | Rivals detail A | B | VALORANT fast A | B | VALORANT detail A | B |
|---|---|---|---|---|---|---|---|---|
| Sharp while moving | | | | | | | | |
| No blocks or bands | | | | | | | | |
| Text and thin lines | | | | | | | | |
| Colours like the game | | | | | | | | |
| Smooth, no stutter | | | | | | | | |
| Sound fits the picture | | | | | | | | |
| **Which app it was** | | | | | | | | |

## Conclusion

| | Marvel Rivals: winner, or tie, and by how much | VALORANT: winner, or tie, and by how much |
|---|---|---|
| Average frame rate | | |
| 1% low | | |
| CPU | | |
| GPU | | |
| Memory | | |
| Time to save | | not tested |
| Clip quality | | |

Metal TV's own targets that were missed:
What to look at next:
```
