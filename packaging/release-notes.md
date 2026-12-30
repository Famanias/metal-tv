## Metal TV v0.4.8 (Windows)

A free, open-source clip recorder for games. It keeps the last moments ready, and F8 saves them.

Download **`MetalTV-App-win-Setup.exe`** to install it for your Windows account. It doesn't need an administrator, and it can update itself from here. `MetalTV-App-win-Portable.zip` runs without installing.

> This release isn't signed, so Windows may warn about an unknown publisher. Choose **More info**, then **Run anyway**.

### New in this version
- **An Auto Clips page in Settings.** Automatic kill clips have their own page now, with a switch for each game and a box for each kind of kill, such as Ace in Valorant, Rampage in Dota 2 or Baron Steal in League of Legends. The biggest kill of a fight decides whether it's saved. What you chose in 0.4.7 carries over.
- **New clips can go to Discord by themselves.** Turn on **Post New Clips by Themselves** in Settings > Sharing > Discord. It's off by default. After your game closes, Metal TV makes a copy of each new clip that fits in 20 MB and posts it to your channel, with your trims, hidden parts and muted sound applied. Long clips lose some quality. Full recordings aren't posted.
- **Automatic clips show what happened.** The library and the clip screen now say "VALORANT Triple Kill" instead of only "VALORANT", also for clips you already have.

### Automatic clips
- They work in Counter-Strike 2, Dota 2, League of Legends, Valorant and Marvel Rivals, while a replay is running. They're off until you turn on **Save My Best Kills by Themselves** in Settings > Auto Clips.
- **Counter-Strike 2 and Dota 2:** restart the game once after turning it on. Metal TV adds a small file to the game's settings folder, so the game reports your kills to this PC. Turning it off removes the file. Dota 2 also needs `-gamestateintegration` in its launch options in Steam.
- **Valorant and Marvel Rivals:** Metal TV looks for your kills in the picture it records, so don't cover the kill list or the KO banner with an overlay.

### Not tried yet
- The Auto Clips page was tested automatically, but not by hand on a real PC with the games installed. The game pictures may be missing or wrong.
- Automatic clips haven't been confirmed in a live match. Other HUD, HDR or colour-blind settings may cause missed or wrong clips.
- Automatic Discord posting was only tested with a stand-in server, not the real Discord. Try it with a private channel first.

If something looks wrong, please report it with `daemon.log`.

If you already have Metal TV, it offers this update by itself. To get it now, use **Check Now** in Settings > Updates.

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
- Metal TV is new. Please report problems under [Issues](https://github.com/Famanias/metal-tv/issues).
- The webcam and teaching your voice are new and haven't been tried on many computers yet.
- Keep some space free on drive C. When it's full, Windows runs out of memory sooner, and a replay can miss moments.
- Uninstalling keeps your clips and settings.

---

This software uses code of [FFmpeg](https://ffmpeg.org) licensed under the [LGPLv3](https://www.gnu.org/licenses/lgpl-3.0.html) and its source can be downloaded [here](https://github.com/Famanias/metal-tv/releases/download/v0.4.8/ffmpeg-source.zip).
