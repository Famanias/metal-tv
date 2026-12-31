# Releasing the Android app

The phone app has its own version, tags and releases, apart from the desktop app ([release.md](release.md)). A tag such as `android-v0.1.0` starts `.github/workflows/release-android.yml`, which makes a **draft** with the APK and, once that's set up, sends the same version to Google Play's internal testing.

Phone releases are marked as pre-releases and never as "Latest", so the desktop app stays the main download. The desktop updater skips them, but it only looks at the 10 newest releases, pre-releases included. Don't publish 10 phone releases in a row without a desktop one.

## Set up once: GitHub

### 1. Make the signing key

Android only updates an app if the new version has the same key. **If the key is lost, everyone has to uninstall the app before they can get a new version.** Whoever has it can make fake updates, so don't send it to anyone or put it in the repository.

You need Java for `keytool`. If you don't have it, run `winget install EclipseAdoptium.Temurin.21.JDK` and open a new PowerShell window. Then:

```powershell
cd $HOME\Documents
keytool -genkeypair -keystore metaltv-android.jks -alias metaltv -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Metal TV"
```

It asks for a new password. Keep the file and the password in two safe places, such as a password manager and a USB drive. The alias has to be `metaltv`.

### 2. Give the key to GitHub

This copies the key as text:

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes("$HOME\Documents\metaltv-android.jks")) | Set-Clipboard
```

In the repository, open Settings > Secrets and variables > Actions, and add two repository secrets:

| Name | Value |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | what you just copied |
| `ANDROID_KEYSTORE_PASSWORD` | the password of the key |

### 3. Let the app sign in to Google

Show the key's fingerprint, and copy the line that starts with `SHA1`:

```powershell
keytool -list -v -keystore metaltv-android.jks -alias metaltv
```

In [Google Cloud Console](https://console.cloud.google.com/auth/clients), choose **the project that the desktop app uses**, also if your Play Console belongs to another Google account. With another project, the phone wouldn't see the clips, or it says "Google Drive doesn't allow this (HTTP 403)". Create a client of the type **Android** with:

- Package name: `io.github.famanias.metaltv`
- SHA-1 fingerprint: the one you copied

There's nothing to download or to put in the app. Google accepts a name and fingerprint in one project only, so delete the client in the wrong project first. The [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com) has to be enabled in the project. Also check under **Audience** that the project is published ("In production"), or only the test users you listed can sign in.

## Set up once: Google Play

This can wait: without it, the workflow makes only the GitHub release.

1. Make a [Play Console](https://play.google.com/console/signup) developer account. Google asks for a one-time fee and checks who you are.
2. Create the app there: "Metal: Game Clips & Highlights", an app, free. On the phone it's just called Metal.
3. **Before the first open test or production release**, give Google the key from above, so that the app from Google Play and the APK from GitHub can update each other. In the app's Play app signing settings, choose **Change key**, then the option to provide a copy of your own key, and follow the steps there. If Google makes its own key instead, the two can't update each other, and sign-in needs a second Android client in Google Cloud with the fingerprint of Google's key.
4. Under Testing > Internal testing, add your testers and upload the first version by hand. Google doesn't accept the first one from a workflow. The file is `google-play` under **Artifacts**, on the page of the workflow's run.
5. Fill in what Play Console asks for: the store page, screenshots, content rating, data safety and the other forms. The texts and answers are in [google-play.md](google-play.md). It also wants the address of the privacy policy: `https://github.com/Famanias/metal-tv/blob/main/docs/privacy.md`. Put the same address in Google Cloud Console, under **Branding**. The name of your developer account can be anything, because the policy names the app.
6. A personal account made after 13 November 2023 first needs a [closed test with at least 12 testers for 14 days in a row](https://support.google.com/googleplay/android-developer/answer/14151465). After that you can ask for production access.

To let the workflow upload later versions:

1. In Google Cloud, turn on the [Google Play Android Developer API](https://console.cloud.google.com/apis/library/androidpublisher.googleapis.com), and create a service account without any roles. Under its **Keys**, add a JSON key.
2. In Play Console > Users and permissions, invite the service account's email address, and let it release this app to testing tracks only.
3. Put the contents of the JSON file in the repository secret `PLAY_SERVICE_ACCOUNT_JSON`, and delete the file.

Do this only when the app has left "Draft" in Play Console. Until then Google refuses the upload.

## Make a release

1. Set the new `appVersion` in `mobile/app/build.gradle.kts`, write what changed in `mobile/release-notes.md` (also the version in its first line and in the file name), and merge that.
2. On `main`, push a matching tag: `git tag android-v0.5.0`, then `git push origin android-v0.5.0`.
3. The workflow runs the tests, signs the app and makes a draft release. It stops if the version, the notes or the key don't fit.
4. Download the APK from the draft to your phone and go through section K of [test-before-release.md](test-before-release.md).
5. Publish the draft. Leave **Set as a pre-release** on and **Set as the latest release** off.
6. In Play Console, promote the version from internal testing when you're ready.

A bad release: publish a higher version. Android doesn't go back to a lower one, and Google Play never accepts the same version twice.

The app doesn't look for new versions itself. People who installed the APK have to come back to GitHub; Google Play updates by itself.

## Google's developer verification

Google is starting to ask developers of Android apps to [verify who they are and register their apps](https://developer.android.com/developer-verification/guides), also for apps outside Google Play. It applies in Brazil, Indonesia, Singapore and Thailand since 30 September 2026, and everywhere in 2027. Apps that aren't registered can still be installed there, but with extra steps.
