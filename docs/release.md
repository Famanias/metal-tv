# Making a public release

This is about the desktop app. The phone app is in [release-android.md](release-android.md).

Nothing here has run for real yet: no release has been made, and the workflows have never run. Plan for one private trial first (below).

## Decide first

| Decision | Where it goes | Why it can't wait |
|---|---|---|
| **Install identity** | `PACK_ID` in `brand.rs` (now `MetalTV-App`) | Installed copies only find updates under the same ID, so it's fixed from the first release |
| **Licence.** `Cargo.toml` and the Settings screen say MIT | Add a `LICENSE` file; change both if it isn't MIT | Packaging refuses to run without one |
| **Turn updates on** | `UPDATE_REPO` in `brand.rs` | Update checks stay off until `UPDATE_REPO` is set. Installed copies can't see a private repository |
| **Signing** | See "Signing" | Without it, Windows SmartScreen warns people who install |

## Make a release

Before the first release with Google Drive: add `GOOGLE_PC_CLIENT_ID` and `GOOGLE_PC_CLIENT_SECRET` to the repository's Actions secrets, and publish the Google project. In test mode, every sign-in stops working after 7 days.

1. Set the new `version` in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, write what changed in `packaging/release-notes.md`, and commit.
2. Push a matching tag by hand: `git tag v0.2.0`, then `git push origin v0.2.0`. Nothing else starts a release.
3. The Release workflow runs the tests, builds, packs, and uploads a **draft** release with those notes. It stops if their first line names another version.
4. Download `...Setup.exe` from the draft and go through "Try it" below.
5. Publish it. From then on, installed copies offer the update within a day.

A bad release: publish a higher version. Copies never go back to a lower one.

Actions minutes on a private repository are limited, and Windows minutes count double. Public repositories are free.

### Try it before the first public release

Push tags `v0.1.0` and later `v0.1.1` while the repository is still private, and use the drafts. For the update check, set `UPDATE_REPO` to a folder in both versions, such as `C:\metal-feed`, and copy the second draft's files there. That tests everything except reading them from GitHub.

- Setup.exe installs without asking for an administrator, on a PC without developer tools.
- Recording works on a PC without an NVIDIA, AMD or Intel encoder.
- An update from one version to the next: recorder stops, files are replaced, app and recorder come back.
- "Restart and Update" is refused while recording and while exporting.
- Uninstalling leaves clips and settings, and removes the startup entry.

## What users get

- `Setup.exe` installs for the current user in `%LOCALAPPDATA%\MetalTV-App`. No MSI: it can install for everyone, and then each update needs an administrator.
- Updates come from GitHub Releases through [Velopack](https://docs.velopack.io). The app checks once a day, downloads in the background, and installs when the user clicks. The check can be turned off in Settings.
- Downloads are checked against the checksum in the release. Anyone who can publish releases can update every user, so protect the GitHub account with two-factor sign-in.
- Uninstalling, and running Setup.exe over an installed copy, close the recorder without warning. A recording in progress is left as a `.recording` file in the clips folder. The recorder repairs it at its next start; without the app, renaming it to `.mp4` makes it playable.

## Signing

| Option | Cost | What to know |
|---|---|---|
| [SignPath Foundation](https://signpath.org/terms) | Free | For public projects under an OSI licence that are maintained and **already released**, so the first release is unsigned. Every maintainer needs two-factor sign-in, each release is approved by hand, and the home page needs a "Code signing policy" section that names the team and includes a privacy statement. The certificate is in SignPath's name |
| Azure Artifact Signing (formerly Trusted Signing) | Paid monthly | Built into Velopack (`--azureTrustedSignFile`). Check its current price and which countries it accepts |
| Certificate from a certificate authority | Paid yearly | The key is on a hardware token or in a cloud service. `--signTemplate` runs any signing command |

Signing isn't wired up, because it depends on this choice. Our three programs have to be signed before `vpk pack`, and `Setup.exe` after it. SignPath signs only what we build ourselves, so FFmpeg stays unsigned.

## FFmpeg

We ship an unmodified **LGPL** build with DLLs from [FFmpeg-Builds](https://github.com/FFmpeg-Builds/FFmpeg-Builds) (`win64-lgpl-shared`), pinned by checksum in `.github/workflows/release.yml`. The builds from gyan.dev are GPL, so they can't be used. `packaging/check-ffmpeg.ps1` stops a release if the build is GPL or lacks something we use. The copy beside the app is used before any other on the PC.

**What needs `--enable-gpl`**, from `configure` and `LICENSE.md` of FFmpeg 8.1.2:

| | Used now | Used by other v2 work | GPL, don't use |
|---|---|---|---|
| Encoders | `h264_nvenc`, `h264_amf`, `h264_qsv`, `h264_mf`, `aac`, `mjpeg`, `rawvideo`, `pcm_f32le` | `gif`, `libwebp_anim`, `pcm_s16le` | `libx264`, `libx265` |
| Formats | `mp4`, `mov`, `rawvideo`, `f32le`, `image2`, `null`, `lavfi` | `gif`, `webp`, `concat`, `s16le` | |
| Filters | `scale`, `pad`, `fps`, `volume`, `amix`, `amerge`, `aformat`, `aresample`, `anull`, `color` | `gblur`, `overlay`, `crop`, `concat`, `palettegen`, `paletteuse`, `split`, `trim`, `atrim`, `setpts`, `asetpts`, `setsar`, `tpad`, `apad`, `drawbox` | `boxblur`, `smartblur`, `delogo`, `eq`, `cropdetect`, `hqdn3d`, `mpdecimate`, `perspective` and [the rest of the list](https://github.com/FFmpeg/FFmpeg/blob/n8.1.2/LICENSE.md) |

Nothing in the first two columns needs GPL. `libwebp_anim` needs `--enable-libwebp`, which this build has.

**Without x264**, a PC with no graphics encoder uses Windows' own (`h264_mf`). Its picture is somewhat worse for its size, and exports with a size limit are capped at 720p, because it ignores low bitrates at 1080p60. Windows "N" editions need the free Media Feature Pack for it.

**To change the build**, update the values at the top of `release.yml` and `packaging/ffmpeg-notice.txt` together.

**What the LGPL asks**, following [FFmpeg's checklist](https://www.ffmpeg.org/legal.html):

- [x] Built without GPL and non-free parts, using DLLs that users can replace.
- [x] The licence and `packaging/ffmpeg-notice.txt` are in the app's `licenses` folder.
- [x] The workflow attaches the matching FFmpeg source and build scripts to the release as `ffmpeg-source.zip`.
- [ ] The source of the libraries inside that build isn't in the zip; the scripts only name each one's address and commit. Decide whether that's enough, or attach those too.
- [ ] Put this on the download page: "This software uses code of [FFmpeg](https://ffmpeg.org) licensed under the [LGPLv3](https://www.gnu.org/licenses/lgpl-3.0.html) and its source can be downloaded here", linking to `ffmpeg-source.zip`.
- [x] The app credits FFmpeg, under Settings > Updates.

The licence doesn't cover patents. H.264 and AAC may need a patent licence in some countries, mostly for commercial products.

## Other notices

`packaging/package.ps1` puts all of these in the `licenses` folder:

- **Fonts**: Anton, Inter and JetBrains Mono (OFL), from `crates/metal-ui/assets/fonts`.
- **Rust crates**: `packaging/notices.ps1` collects their licence texts using only `cargo`. It fails if a new crate has none; add the text to `packaging/licenses`. All are permissive, except `option-ext` (MPL-2.0), which we use unchanged, so the link in the list is enough.

To try packaging without `vpk`: `packaging/package.ps1 -FfmpegDir <folder with ffmpeg.exe> -SkipPack`. Making the installer itself needs the .NET SDK and `dotnet tool install vpk`.
