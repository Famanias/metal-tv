# Timing screen capture

`metal-daemon.exe --time-capture` logs how long each step from the graphics card to FFmpeg takes, and how much data it moves. It's off by default and changes nothing about how frames are captured.

**No results yet.** This hasn't been run on a real PC with a game. The only figures so far are arithmetic (width × height × 4 bytes × fps): 498 MB/s at 1080p60 and 885 MB/s at 1440p60, for each step that handles every frame.

## What happens to a frame

**With NVENC, on an NVIDIA card**, frames stay on the graphics card (`gpu_video.rs`). They're converted and resized there and encoded by the card, and only the finished video goes to FFmpeg. The log says "Frames stay on the graphics card".

| Step in the log | What it is |
|---|---|
| `wait for encoder` | Wait until the encoder has room for a frame. No data is moved, so it shows 0 MB/s |
| `convert and encode` | Hand the frame to the graphics card. The card does the work later, so this isn't how long it takes. Also 0 MB/s |
| `pipe to FFmpeg` | Write the finished video to FFmpeg's pipe |

**Otherwise**, the log says "Frames go through normal memory" and why. Every frame is copied to normal memory at the full size of the game, and FFmpeg shrinks it afterwards if the chosen resolution is lower.

| Step in the log | What it is | Where |
|---|---|---|
| `GPU to memory` | Copy to a texture the processor can read, and the wait for it | `poll_wgc` in `wgc.rs` |
| `copy or resize` | Copy from there to our own memory. Resizes on the processor only if the window changed size since capture started | `fit_bgra` in `wgc.rs` |
| `copy to queue` | Second copy, into the frame that waits for FFmpeg | `next_bgra_frame` in `wgc.rs` |
| `pipe to FFmpeg` | Write to FFmpeg's pipe, including the wait for FFmpeg to read it | `recorder.rs` |

`GDI screen copy` replaces the first two when Windows Graphics Capture isn't available for the main display.

## Run it

1. Right-click Metal TV's tray icon and click **Quit Metal TV**. A recorder that's still running makes the new one exit at once.
2. In PowerShell, in a checkout that has this change, build the recorder into its own folder. The copy you normally use stays as it is.

   ```powershell
   $env:CARGO_TARGET_DIR = "$env:TEMP\metal-timing"
   cargo build --release -p metal-daemon
   ```

3. Start your game at the size you want to measure, then start the recorder. It uses your normal settings and starts the replay by itself.

   ```powershell
   $rec = Start-Process "$env:TEMP\metal-timing\release\metal-daemon.exe" --time-capture -PassThru
   ```

4. Play for a minute with the game in front. A recording uses the same capture as the replay, so pressing F9 adds no lines.
5. Stop the recorder and show the results. Then open Metal TV as usual.

   ```powershell
   Stop-Process $rec
   Select-String "Capture timing" "$env:APPDATA\MetalTV\daemon.log" | Select-Object -Last 12 -ExpandProperty Line
   ```

No lines? Look at the end of `daemon.log`. "Replay is waiting for" means it didn't find the game, and "ffmpeg.exe not found" means FFmpeg isn't on the `PATH`.

## Read it

Every ten seconds there's one line for the capture steps and one for the pipe. They look like this, with made-up numbers:

```text
Capture timing, 1920x1080 at 60 fps, over 10.0 s | GPU to memory: 600 frames, avg 1.00 ms, max 2.00 ms, 497.7 MB/s | copy or resize: ... | copy to queue: ...
Capture timing, 1920x1080 at 60 fps, over 10.0 s | pipe to FFmpeg: 600 frames, avg 1.00 ms, max 2.00 ms, 497.7 MB/s
```

- **MB/s** is data moved per second of real time (1 MB = 1,000,000 bytes), not the top speed of the step.
- **At 60 fps there are 16.7 ms per frame.** The capture steps share one thread, so add up their averages. The pipe has its own thread, so compare it by itself. Above 16.7 ms, frames are dropped.
- The first two steps only run when the game has drawn something new, so they can have fewer frames than the others.
- Leave out the first line of each kind, which includes starting up.

Not measured: resizing and encoding inside FFmpeg, drawing the webcam, total processor or graphics card load, and what capture costs the game in fps.
