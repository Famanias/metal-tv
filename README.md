<h1 align="center">
  <img src="assets/metal-tv.png" alt="" width="64" valign="middle" /> Metal
</h1>

<p align="center">
  <a href="https://github.com/Famanias/metal-tv/releases/latest"><img src="https://img.shields.io/github/v/release/Famanias/metal-tv?style=flat&label=release&color=F59E0B" alt="Latest release" /></a>
  <!-- <a href="https://github.com/Famanias/metal-tv/releases"><img src="https://img.shields.io/github/downloads/Famanias/metal-tv/total?style=flat&color=F59E0B" alt="Total downloads" /></a> -->
  <!-- <a href="https://github.com/Famanias/metal-tv/actions/workflows/ci.yml"><img src="https://github.com/Famanias/metal-tv/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status" /></a> -->
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-F59E0B?style=flat" alt="License: MIT" /></a>
</p>

<h2 align="center">The clip recorder for your games</h2>

<p align="center">
  Something great just happened? Press F8, and Metal saves the last minute.<br />
  Free and open source, with no account, no watermark and no tracking. Your clips stay on your PC.
</p>

<h3 align="center"><a href="https://github.com/Famanias/metal-tv/releases/latest/download/MetalTV-App-win-Setup.exe"><ins>Download for Windows</ins></a> &nbsp;·&nbsp; <a href="#install"><ins>Installation guide</ins></a></h3>

<p align="center">
  <img src="docs/images/library.webp" alt="Metal's library: the newest clip as a large picture, and more clips below it. The top bar says that the replay is on and that F8 saves the last minute" width="960" />
</p>

## Features

<table>
<tr>
<td width="50%" valign="middle">

### Your best kills, saved for you

In Counter-Strike 2, Dota 2, League of Legends, Valorant and Marvel Rivals, Metal can save multi-kills by itself. You choose which ones count, for each game. Kills close together become one clip, named after the biggest, such as "Ace".

This is new and off by default. [How it works →](docs/auto-clipping.md)

</td>
<td width="50%">
  <img src="docs/images/auto-clips.webp" alt="The Auto Clips page in Settings, with a switch for each game and boxes for Double Kill, Triple Kill, 4 Kills and Ace in Valorant" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Jump to every moment

Bookmarks, and the kills that Metal noticed, have their own icons on the timeline. Click one to go there. Press F10 to bookmark something while you play, or B while you watch.

</td>
<td width="50%">
  <img src="docs/images/moments.webp" alt="A clip playing in Metal, with icons for bookmarks and kills on its timeline and in the Moments list" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Cut, join and mix

Trim a clip, cut out the boring part or add another clip. The game, your voice chat and your microphone are separate tracks, so you can still mute one afterwards. The original video never changes.

</td>
<td width="50%">
  <img src="docs/images/cut.webp" alt="A clip split into three parts on the timeline, with separate volumes for game, voice chat and microphone" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Hide what nobody should see

Draw a box over a name or a chat, and blur it or cover it. Every video, GIF and picture you make in Metal leaves it out, and so does every sound you muted.

</td>
<td width="50%">
  <img src="docs/images/hide.webp" alt="A blurred box over part of the picture, with the choice between heavy blur and a solid box" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Share it at the right size

Pick Discord, TikTok, YouTube, X or Facebook, and Metal makes a file that fits, wide or vertical. Then paste it into the chat. Metal can also upload for you, to your own Discord channel, storage or server.

</td>
<td width="50%">
  <img src="docs/images/share.webp" alt="The Share panel with Discord, TikTok, YouTube, X and Facebook, and file sizes from 10 MB to the original" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Your clips on your phone

With Metal for Android, you watch, edit and share the clips from your PC, and make a montage of the best ones. They come through your own Google Drive, and what you change on the phone also changes on the PC.

The Android app isn't released yet. [More →](#android)

</td>
<td width="50%">
  <img src="docs/images/phone.webp" alt="Three screens of the Android app: the library, a clip with its moments, and Auto montage" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Clip mobile games

The Android app also records the games on your phone. Tap the floating button to save the last 15, 30 or 60 seconds, then cut, crop or hide parts of it right there. This works without a PC or Google Drive.

</td>
<td width="50%">
  <img src="docs/images/phone-record-edit.webp" alt="Three screens of the Android app: recording a game, cutting a clip, and hiding part of the picture" width="100%" />
</td>
</tr>
</table>

**Also in the box:**

- **Light on your PC:** your graphics card makes the video where it can (NVIDIA, AMD or Intel). The replay is kept in memory, not on your disk.
- **Full recordings:** press F9 to record a whole match.
- **Finds your games:** it knows more than 200 of them, and you can choose any other window.
- **"Metal, clip that":** save a clip by voice. It's understood on your PC, and what you say isn't sent anywhere.
- **Webcam:** put yourself in a corner of the picture.
- **Albums, tags and search:** find a clip by game, name, tag or map.
- **GIFs and screenshots:** make them from a clip, or with a key while you play.
- **Google Drive backup:** new clips upload to your own Drive after you play, if you connect it. They upload as recorded, with the parts you hid.
- **Storage limit:** when your clips reach 50 GB, the oldest are deleted to make room. You can change the limit or turn it off, and favorites always stay.
- **A page for your group:** [Metal gallery](gallery/README.md) is a small website for clips that you run yourself.

_The clips in these pictures are from made-up games._

## Install

### Windows

You need Windows 10 or 11, 64-bit. Recording voice chat as a separate track needs Windows 11.

1. Download **[MetalTV-App-win-Setup.exe](https://github.com/Famanias/metal-tv/releases/latest/download/MetalTV-App-win-Setup.exe)**. The file still has the app's old name, Metal TV, and so does the app itself up to version 0.5.0.
2. Open it. Metal isn't signed yet, so Windows may warn about an unknown publisher. Choose **More info**, then **Run anyway**.
3. Metal installs for your Windows account and opens. It doesn't need an administrator, and it comes with everything it uses.

If you'd rather not install it, unpack **[MetalTV-App-win-Portable.zip](https://github.com/Famanias/metal-tv/releases/latest/download/MetalTV-App-win-Portable.zip)** and start Metal from there. All versions, with what's new in each, are on the [releases page](https://github.com/Famanias/metal-tv/releases).

**Updates:** Metal looks for a new version once a day and installs it when you say so. You can turn this off in **Settings > Updates**.

**Uninstall:** use the Windows settings, like for any other app. Your clips and settings stay.

### Save your first clip

1. Leave Metal open or in the tray, and start a game. The top of the library says **Replay on** when it's ready.
2. When something happens, press **F8**.
3. The clip is in the library, and in the **Metal** folder of your Videos (**Metal TV** if version 0.5.0 or older made it).

| While you play | Key |
|---|---|
| Save the last minute | F8 |
| Start or stop a full recording | F9 |
| Add a bookmark | F10 |
| Take a screenshot | F7 |

You can change the keys in **Settings > Hotkeys**, and the length of the replay in **Settings > Capture**, from 10 seconds to 20 minutes. Press **?** in Metal to see all other shortcuts.

**Keys don't work in a game?** Some games run as administrator and block them. Metal tells you, and can restart itself as administrator to fix it.

### Turn on automatic clips

1. Open **Settings > Auto Clips**, turn on **Save My Best Kills by Themselves**, and click **Save Settings**.
2. **Counter-Strike 2 and Dota 2:** restart the game once. For Dota 2, also add `-gamestateintegration` to its launch options in Steam.
3. **Valorant and Marvel Rivals:** don't cover the kill list or the KO banner with an overlay. Metal finds your kills in the picture it records.

It has been tested with recordings and made-up match data, but not confirmed in live matches yet. If it misses a kill, please [tell us](https://github.com/Famanias/metal-tv/issues).

### Android

The Android app isn't released yet. Once it is, its APK will be on the [releases page](https://github.com/Famanias/metal-tv/releases). Until then, you can [build it yourself](CONTRIBUTING.md#build-the-android-app). It needs Android 8 or newer.

To see your PC's clips on the phone, connect Google Drive in Metal on your PC, under **Settings > Sharing**, and use the same Google account on the phone.

## Privacy

Metal has no servers, accounts, ads or tracking. It only goes online to look for updates, and for what you set up yourself, such as Google Drive or Discord. It doesn't inject anything into your games or read their memory. The [privacy policy](docs/privacy.md) has the details.

## Help and ideas

Found a bug, or missing something? [Open an issue](https://github.com/Famanias/metal-tv/issues).

## Developing

Metal for Windows is written in Rust, and the Android app in Kotlin. [CONTRIBUTING.md](CONTRIBUTING.md) explains how to build and test it, and [ARCHITECTURE.md](ARCHITECTURE.md) is a map of the code.

## License

Metal is free and open source under the [MIT License](LICENSE). The Windows app comes with [FFmpeg](https://ffmpeg.org), which is licensed under the [LGPLv3](https://www.gnu.org/licenses/lgpl-3.0.html). Its source code is attached to each release as `ffmpeg-source.zip`.
