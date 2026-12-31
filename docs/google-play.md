# Google Play: texts and answers

What to paste and choose in [Play Console](https://play.google.com/console) for the phone app. The steps around it are in [release-android.md](release-android.md). Check the answers again when the app gets a new permission or sends something to a new place.

## Store page

**App name** (at most 30 characters)**:** Metal: Game Clips & Highlights

**Short description** (at most 80 characters)

```
Clip your mobile games, and watch, edit and share your Metal clips.
```

**Full description**

```
Metal saves the best moments of your games. Clip the games on your phone, and take the clips from your PC with you.

CLIP MOBILE GAMES
Start the recorder and play. Tap the floating button to save the last 15, 30 or 60 seconds. You can hide the button and save clips from the notification instead.

YOUR PC CLIPS ON YOUR PHONE
Metal on your Windows PC can upload its clips to your own Google Drive. Connect the same account on your phone to watch them, jump to kills and bookmarks, and download them for when you're offline.

EDIT
Trim, cut and join clips, crop them to vertical, change the sound, and hide a name or a chat. Your original video stays as it was.

AUTO MONTAGE
Choose a game and a length, and Metal puts your best kills together. Then change what you like.

SHARE
Send clips to other apps, post them to your Discord channel, or copy a link. What you hid or muted is left out of the shared video.

YOURS
No ads, no tracking and no account with us. Clips stay on your devices and in your own Google Drive. Metal is free and open source.

Metal for Windows is a separate, free download. You can record games on your phone without it. Some games don't let other apps record their sound.
```

**Category:** Video Players & Editors. **Contact:** Google shows the email address you enter here on the store page, so use one that may be public. Google also shows the legal name and country of a personal developer account.

## App content

| Question | Answer |
|---|---|
| Privacy policy | `https://github.com/Famanias/metal-tv/blob/main/docs/privacy.md` |
| Ads | No |
| App access | Some parts are restricted. See below |
| Target audience | 13 and older. Not made for children |
| Content rating | Category: all other app types. No violence, sex, drugs or gambling of its own, no chat or feed inside the app, no purchases, doesn't share the location |
| Advertising ID | No |
| News, government, financial features, health | No, none |

**App access.** Recording, editing and importing work without signing in. For the rest, make a spare Google account for the reviewers, connect it in Metal on a PC and let a few clips upload. Turn off 2-step verification for it, and enter its address and password with:

```
Games can be recorded without signing in: tap "Record a Game" on the first screen.
To see clips from a PC, tap "Connect Google Drive", choose the account above and allow access. The library then shows clips that Metal for Windows uploaded to this account's Google Drive.
```

## Data safety

- Does the app collect or share user data? **Yes**, because a clip can be posted to Discord from inside the app.
- Encrypted in transit? **Yes.** Can people make an account in the app? **No.**
- Data types: **Videos**, and **Voice or sound recordings** (the sound in them). For both: collected, not shared, not processed ephemerally, optional, for **App functionality**.

Leave out the rest. Uploading to someone's own Google Drive [doesn't have to be declared](https://support.google.com/googleplay/android-developer/answer/10787469), nor does what stays on the phone, such as the email address and the list of games. Posting to Discord doesn't count as sharing, because people start it themselves.

## Foreground services

Google wants a description and a [video](https://support.google.com/googleplay/android-developer/answer/13392821) of each kind, for example as unlisted videos on YouTube. Two videos are enough. Film the phone with another one, because the app can't record its own start.

**Video 1, for media projection and microphone:**

1. Open Metal, tap **+**, then **Record a game**. Turn on **Record microphone**.
2. Tap **Play** beside a game and accept Android's question about recording the screen.
3. Show the recorder's notification. Talk for a few seconds, then tap the floating button until it says that the clip was saved.
4. Tap **Stop** in the notification, open the clip and play it with sound.

**Video 2, for media processing and data sync:**

1. Open a clip that has an edit, tap **Share**, then **Save to this phone**.
2. Go to the home screen while it works, and show the notification with its progress.
3. Wait until it's done, and open the video in the gallery.

| Kind | What to choose | Description |
|---|---|---|
| Media projection | Recording the screen | The user starts the recorder and agrees to Android's screen recording question. The app keeps the last 15 to 60 seconds of the game in memory, and saves them as a clip when the user taps the Clip button. If it's interrupted, the user loses the moment they wanted to save. A notification with Stop shows the whole time. |
| Microphone | Recording audio | Only when the user turned on "Record microphone". Their voice is recorded into the clips while they play, so it has to go on while the game is in front. If it's interrupted, the voice is missing from the clip. |
| Media processing | Transcoding | The user shares or saves an edited clip, and the app makes a new video with the cuts, crop and hidden areas. That can take minutes, so it goes on while they use another app, with a notification that shows progress and Cancel. If it's interrupted, there's no video. |
| Data sync | Local processing | The same work as media processing, on phones before Android 15, which don't have that kind. |
