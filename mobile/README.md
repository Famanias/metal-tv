# Metal TV on your phone

Watch, download, edit, share, organize and delete the clips that Metal TV on your PC uploads to your own Google Drive, and join them into new videos, by hand or as an automatic montage. It also clips games on the phone itself. Android 8 or newer.

The app talks to Google Drive and nothing else, and there only sees the files that Metal TV made. There's no server of ours, no account of ours and no tracking.

## How it fits together

- `ClipDetails.kt` reads the details file beside each video, as `crates/metal-cloud/src/details.rs` writes it. What can't be read is never guessed: it may say what has to stay hidden.
- `ClipStore.kt` is what the screens know and can do. `DriveStore.kt` is the real one. Tests use the made-up clips of `SampleStore.kt`.
- `Change.kt` is a change to a clip's details, or a deletion. It waits on the phone until there's internet, and then as a small file on Drive until the PC has made the same change (`crates/metal-core/src/changes.rs`). Only the PC writes the details files. The newest change of each detail wins.
- `Project.kt` is what the editor changes, and `Editor.kt` changes it, with undo. `EditRoute.kt` gets the clips onto the phone first, and `EditPlayer.kt` shows the preview. `PreviewLimits` there says how much a phone has to do for it. The original video never changes: an edit is saved with its clip as a change for the PC, also with parts of other clips in it, and what's made with Join is a new video.
- `Movie.kt` works out what goes into a video, `MovieMaker.kt` makes it, and `ExportService.kt` keeps the app going meanwhile.
- Watching a clip follows its cuts and crop, but not its sound, which needs a new video. `playedCuts` says what plays.
- What the PC hides or mutes can't be shown or heard on the phone. Only what has `phone` in the details file can be changed here.
- `Theme.kt`, `Parts.kt` and `Controls.kt` have the desktop app's colours, fonts and controls. `Moments.kt` has the same Moment icons as `crates/metal-ui/src/moment_icons.rs`.
- Screens only show state and call back. `Routes.kt` connects them to what's behind them, and `Places.kt` says which one is open.
- `RecorderService.kt` records games, in a process of its own that ends with the recording. `ScreenRecorder.kt` and `SoundRecorder.kt` put compressed picture and sound in the one fixed block of `ReplayBuffer.kt`, and `PhoneClips.kt` writes a part of it into a file without compressing it again. Nothing in that process may use Compose or keep pictures, so that it stays small. `PhoneRecorder.kt` is the app's side of it.
- `PhoneClipStore.kt` puts this phone's own clips in the library beside those on Drive, and sends them there.
- `Montage.kt` picks the clips and parts for an automatic montage and finds the multi-kills in clips, and `Stats.kt` counts them. A montage is only a list of `Cut`s, and the editor does the rest.
- `Features.kt` has what's still being built. Only debug builds can reach a feature that isn't `ready`.
- Hidden parts are covered while you watch, and a clip with something hidden, muted or cut can't be shared from here, because the file on Drive is the original.

## Build and test

You need JDK 21 and the Android SDK with platform 36.

```sh
./gradlew :app:testDebugUnitTest :app:lintDebug   # tests; pictures of the screens go to app/build/shots
./gradlew :app:assembleTrial                      # app/build/outputs/apk/trial/app-trial.apk
```

Google only lets an app sign in if its name and signing key are registered in the Google project (an "Android" client). The `trial` and `debug` builds are called `io.github.famanias.metaltv.test`, and are signed with the key in the Gradle property `metaltv.testKeystore`, or else with your own debug key. Nothing secret is built into the app.

To put a new version on GitHub and Google Play, see [release-android.md](../docs/release-android.md).
