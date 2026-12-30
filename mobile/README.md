# Metal TV on your phone

Watch, download and share the clips that Metal TV on your PC uploads to your own Google Drive. It also clips games on the phone itself. Android 8 or newer.

The app talks to Google Drive and nothing else, and there only sees the files that Metal TV made. There's no server of ours, no account of ours and no tracking.

## How it fits together

- `ClipDetails.kt` reads the details file beside each video, as `crates/metal-cloud/src/details.rs` writes it. What can't be read is never guessed: it may say what has to stay hidden.
- `ClipStore.kt` is what the screens know and can do. `DriveStore.kt` is the real one. Tests use the made-up clips of `SampleStore.kt`.
- `Theme.kt`, `Parts.kt` and `Controls.kt` have the desktop app's colours, fonts and controls. `Moments.kt` has the same Moment icons as `crates/metal-ui/src/moment_icons.rs`.
- Screens only show state and call back. `Routes.kt` connects them to what's behind them, and `Places.kt` says which one is open.
- `RecorderService.kt` records games, in a process of its own that ends with the recording. `ScreenRecorder.kt` and `SoundRecorder.kt` put compressed picture and sound in the one fixed block of `ReplayBuffer.kt`, and `PhoneClips.kt` writes a part of it into a file without compressing it again. Nothing in that process may use Compose or keep pictures, so that it stays small. `PhoneRecorder.kt` is the app's side of it.
- `PhoneClipStore.kt` puts this phone's own clips in the library beside those on Drive, and sends them there.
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
