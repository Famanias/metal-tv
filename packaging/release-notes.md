## Metal v0.5.1 (Windows)

A free, open-source clip recorder for games. It keeps the last moments ready, and F8 saves them.

Download **`MetalTV-App-win-Setup.exe`** to install it for your Windows account. It doesn't need an administrator, and it can update itself from here. `MetalTV-App-win-Portable.zip` runs without installing.

> This release isn't signed, so Windows may warn about an unknown publisher. Choose **More info**, then **Run anyway**.

### New in this version
- **Metal TV is now called Metal.** Only the name has changed. Your clips, settings and Google Drive connection stay as they are, and updates keep working.
- **Your folders stay where they are.** If you have a **Metal TV** folder with clips, on your PC or on Google Drive, Metal keeps using it. New installs make a folder called **Metal**.
- The installer file and this page's address still have the old name.

### New in 0.5.0
- **Moments on the timeline.** Kills, multikills, steals and bookmarks have their own icons on the timeline, in the Moments list and in full screen. Click one to jump there. Right-click it to make a clip around it.
- **Bookmarks in the app.** Click **Add bookmark** above the timeline or press **B**, then name it in the list.
- **Easier long recordings.** Choose which kinds of Moments to show, and zoom the timeline with Ctrl and the mouse wheel. Icons that would overlap become one with a number.
- **The map in Counter-Strike 2.** Clips say which map they were played on, and you can search for it. This works while automatic clips are on for that game.
- **Works with the new Metal app for Android.** If Google Drive is connected on both, your PC takes over what you do on the phone:
  - titles, notes, favorites, albums, tags and bookmarks
  - edits: cuts, crop, volumes and hidden areas. What you hid or muted on the PC stays that way.
  - videos you import or join on the phone, which are added to your library
  - deleted clips, only if you choose **Also delete from my PC**. They go to the Recycle Bin.

  This happens within a few minutes, and never during a game.

> Changing clips from the phone is new. Try it first with clips you can miss.

### Automatic clips
- They work in Counter-Strike 2, Dota 2, League of Legends, Valorant and Marvel Rivals, while a replay is running. They're off until you turn on **Save My Best Kills by Themselves** in Settings > Auto Clips.
- **Counter-Strike 2 and Dota 2:** restart the game once after turning it on. Metal adds a small file to the game's settings folder, so the game reports your kills to this PC. Turning it off removes the file. Dota 2 also needs `-gamestateintegration` in its launch options in Steam.
- **Valorant and Marvel Rivals:** Metal looks for your kills in the picture it records, so don't cover the kill list or the KO banner with an overlay.

### Not tried yet
- The Auto Clips page was tested automatically, but not by hand on a real PC with the games installed. The game pictures may be missing or wrong.
- Automatic clips haven't been confirmed in a live match. Other HUD, HDR or colour-blind settings may cause missed or wrong clips.
- Automatic Discord posting was only tested with a stand-in server, not the real Discord. Try it with a private channel first.

If something looks wrong, please report it with `daemon.log`.

If you already have Metal or Metal TV, it offers this update by itself. To get it now, use **Check Now** in Settings > Updates.

### What it does
- **Instant replay and full recording** with your graphics card's encoder where there is one. It finds games by itself.
- **Clip screen:** the video with its timeline below, and beside it the title, albums, sounds, bookmarks to jump to, and the export choices.
- **Separate sound tracks** for the game, voice chat and your microphone, so you can mute one later.
- **Editor:** trim, cut and join, hide parts of the picture, change the speed, and make GIFs.
- **Sharing:** exports in sizes that fit Discord, and optional uploads to your own Google Drive or a Discord channel.
- **Webcam (optional):** puts you anywhere on the picture. It's off until you turn it on, and the camera is only open while a replay or recording runs. You can't move or remove it in a saved clip.
- **"Metal, clip that":** saves a clip by voice, on your own computer. If it doesn't understand you, teach it your own voice in Settings. What you say isn't sent anywhere.
- **Games that run as administrator:** tells you when they block the hotkeys, and can restart itself to fix that.

No account, no watermark, no telemetry, and nothing is injected into your games.

### Good to know
- Metal is new. Please report problems under [Issues](https://github.com/Famanias/metal-tv/issues).
- The webcam and teaching your voice are new and haven't been tried on many computers yet.
- Keep some space free on drive C. When it's full, Windows runs out of memory sooner, and a replay can miss moments.
- Uninstalling keeps your clips and settings.

---

This software uses code of [FFmpeg](https://ffmpeg.org) licensed under the [LGPLv3](https://www.gnu.org/licenses/lgpl-3.0.html) and its source can be downloaded [here](https://github.com/Famanias/metal-tv/releases/download/v0.5.1/ffmpeg-source.zip).
