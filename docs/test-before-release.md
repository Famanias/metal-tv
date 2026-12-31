# Test before release

A manual QA checklist for the owner, to go through before the first public release. Add a test here whenever something can only be checked by hand.

**How to use it:** do the numbered steps, then compare with **Expect**. Tick the box if it matches. If it doesn't, note the test's number and what happened instead.

**Finding your way around**

- **Library:** the first screen, with all your clips. The newest one is the big picture. From an open clip or Settings, click **Clips** at the top left to go back.
- **Clip screen:** click a clip in the library. The video is at the left, with the timeline and the play controls below it. At the right are its title, tags and note, then **Sound**, **Moments** (kills and bookmarks: click one to go there) and **Export**, where you pick the size of the file.
- **Settings:** the gear at the top right. Its pages are listed on the left. Click **Save Settings** after every change.
- **Status:** the text at the lower left, such as "Replay on". It shows in the library and in Settings.
- **Icons without a name:** hold the mouse over one to see what it's called.

The keys below are the defaults: F8 clip, F9 recording, F10 bookmark, F7 screenshot. Yours are in Settings > **Hotkeys**.

Use clips you can miss for tests that delete or rename.

## A. Library

- [ ] **A1. Right-click menu**
  1. In the library, right-click a clip.
  - **Expect:** a menu with **Open**, **Trim**, **Share**, **Copy**, **Show in folder**, **Rename**, **Add to album**, **Add to favorites** and **Delete**.
  2. Click **Open**, then go back with **Clips**. Do the same with **Trim** and **Share**.
  - **Expect:** Open shows the clip. Trim shows it with the **Split** and **Delete part** buttons. Share shows it with the **Share** panel open.
  3. Right-click it again and click **Show in folder**.
  - **Expect:** Explorer opens with the clip's file selected.

- [ ] **A2. Rename**
  1. Right-click a clip and click **Rename**. Type a new name and click **Rename**.
  - **Expect:** the library shows the new name, and the clip still opens and plays.

- [ ] **A3. Favorites**
  1. Right-click a clip and click **Add to favorites**.
  2. Click the star at the top of the library (**Show only favorites**).
  - **Expect:** only favorites are listed. Clicking the star again shows everything.

- [ ] **A4. Albums**
  1. Right-click a clip and click **Add to album**. Type a name under "New album" and click **Add**.
  2. At the top of the library, open **All albums** and pick that name.
  - **Expect:** only the clips in that album are listed.
  3. In File Explorer, open the clips folder, then **Albums**, then the album.
  - **Expect:** a shortcut with the clip's name. Double-clicking it plays the clip.
  4. Rename the clip in Metal TV, then take it out of the album on its page.
  - **Expect:** the shortcut gets the new name, and then goes away. The clip itself stays.

- [ ] **A4b. Import videos**
  1. In the library, click **+** (Import videos), beside the grid and list buttons, and pick a video from another folder. Then drag one from File Explorer into the window.
  - **Expect:** the strip at the bottom shows the progress. Both then appear in the library under the game **Imported** and play. The originals are still where they were.

- [ ] **A5. Copy into Discord**
  1. Right-click a clip that has nothing hidden or muted and is small enough for Discord, and click **Copy**.
  2. Click in a Discord chat and press Ctrl+V.
  - **Expect:** Discord attaches the video, and it plays after sending.

- [ ] **A6. Delete and get it back**
  1. Open a clip, add a tag and a note, and go back to the library.
  2. Right-click it, click **Delete**, then **Delete Clip**.
  - **Expect:** it's gone from the library.
  3. Open the Windows Recycle Bin, select all files with that clip's name, and restore them.
  4. Quit Metal TV from the tray and open it again.
  - **Expect:** the clip is back, with its tag, note and edits.

- [ ] **A7. Select several clips**
  1. In the library, hold the left button on an empty spot, such as the edge beside the clips or a date heading, and drag over some clips. Go on to the bottom edge of the window.
  - **Expect:** a box that selects every clip it touches, and the list scrolls along. The line above the clips says how many are selected and how big they are.
  2. Ctrl+click a clip, then Shift+click another. Press Ctrl+A, then Esc.
  - **Expect:** the same as in File Explorer. While something is selected, a plain click selects too. Esc ends it, and a click opens a clip again.
  3. Do step 1 in list view. Then drag the window by its title bar, and resize it at each edge.
  - **Expect:** all of that still works, and no box appears.

- [ ] **A8. Delete several and undo**
  1. Select three clips you can miss, one of them with a tag and a note. Press Delete, then click **Delete Clips**.
  - **Expect:** one question for all three. Then "3 clips deleted" with **Undo** for about 8 seconds.
  2. Click **Undo**, or press Ctrl+Z.
  - **Expect:** all three are back with their pictures, tags and notes, and nothing of them is left in the Recycle Bin.

- [ ] **A9. Copy several**
  1. Select three clips, one of them with a hidden part or muted sound. Click **Copy**, or press Ctrl+C, and press Ctrl+V in a folder in File Explorer.
  - **Expect:** two files appear, and Metal TV says that one wasn't copied and why.

- [ ] **A10. Drag clips out**
  1. Drag a clip out of the window into a Discord chat, then into a folder in File Explorer.
  - **Expect:** Discord attaches the video. The folder gets a copy, and the clip is still in the library.
  2. Select three clips and drag one of them into the folder.
  - **Expect:** all three are copied.
  3. Put a File Explorer window on top of part of Metal TV and drag a clip onto it.
  - **Expect:** the clip is copied there, too.
  4. Drag a clip out, back over Metal TV, and let go. Then drag one out and press Esc.
  - **Expect:** nothing happens, no "Drop to import" appears, and the next click in Metal TV works as usual.
  5. Drag a clip with a hidden part out of the window.
  - **Expect:** it can't be dropped anywhere, and Metal TV says why.
  6. Do step 1 again with Metal TV maximised, on to a second screen or the taskbar, and once while it runs as Administrator.

- [ ] **A11. Drag onto an album**
  1. Drag a clip a little way.
  - **Expect:** a strip with your albums appears, away from the mouse.
  2. Let go on one of them. Do it again on **New album**.
  - **Expect:** the clip is in that album. New album asks for a name.

- [ ] **A12. New clips**
  1. After updating Metal TV, open the library.
  - **Expect:** your old clips have no white dot.
  2. Press F8 in a game and look at the library.
  - **Expect:** the new clip has a white dot, which goes away once you've opened it.

- [ ] **A-Look. Your own clips in the new look**
  1. Open the library with your real clips, and scroll to the end and back quickly.
  - **Expect:** titles can be read on every picture, also on bright ones. The pictures come in while you scroll, without stuttering.
  2. Set Windows' display scaling to 150%, then maximise the window. Do it on a 4K screen if you have one.
  - **Expect:** everything is sharp, nothing overlaps, and the window can still be resized at all four edges once it isn't maximised.

- [ ] **A-Preview. A clip plays in its card**
  1. In the library's grid, rest the mouse on a clip below the big picture for a second. Take one with a trim and a hidden part, too.
  - **Expect:** it plays in its card without sound and starts over at the end. Only the part you kept plays, and what's hidden stays covered.
  2. Move to another card, scroll, right-click a card, and click another program.
  - **Expect:** the preview stops at once each time, and never plays while a menu is open or Metal TV isn't the window in use.
  3. Keep a preview playing while a game runs on another screen.
  - **Expect:** the game stays as smooth as before.

## B. Window and status

- [ ] **B1. Choose what to capture**
  1. In the library, click the status next to the logo.
  - **Expect:** a menu with **Auto-Detect Active Game Window**, a **DETECTED GAMES** section when a game is open, your other open windows, and your displays. Settings > **Capture** also shows a live **Status** row and **Auto-Detect • `<Game>`**.
  2. Pick another open window.
  - **Expect:** within a few seconds the status names that window.
  3. Wait ten seconds, press F8, and open the new clip.
  - **Expect:** it shows that window.
  4. Open the menu again and pick **Auto-Detect Active Game Window**, so your games are captured again.

- [ ] **B2. Close with the X**
  1. With a fresh install, click the X at the top right.
  - **Expect:** the window and its taskbar button go, the Metal TV icon stays in the tray, and a "Still running in the tray" notice shows. F8 still saves a clip.
  2. Click the tray icon, then the X again.
  - **Expect:** the click opens the window. The notice doesn't show a second time.
  3. Right-click the tray icon and click **Quit Metal TV**. Open Task Manager.
  - **Expect:** no question. The tray icon is gone, and `metal-ui.exe` and `metal-daemon.exe` aren't running.
  4. Open it again, start an export, and quit from the tray while it runs.
  - **Expect:** "Quit Metal TV?" says the export isn't finished, with **Keep Running** and **Quit Anyway**.
  5. Turn on Settings > **Capture** > **Quit With the X**, click **Save Settings**, and click the X.
  - **Expect:** it quits, as in step 3. Turn it off again afterwards.

- [ ] **B3. Quit during a recording**
  1. Press F9, wait 30 seconds, and quit from the tray.
  2. Open Metal TV again.
  - **Expect:** the recording is in the library and plays to the end.

- [ ] **B4. Window size**
  1. Drag each edge and corner of the window (top, bottom, left, right, and all four corners) to resize it, then check Library, Clip screen, and Settings at the smallest and largest sizes.
  - **Expect:** the cursor changes to a resize arrow on every edge and corner, dragging resizes smoothly, and controls stay readable and clickable without clipping.
  2. Make the window smaller, minimise it, and click it in the taskbar.
  3. Quit Metal TV from the tray and open it again.
  - **Expect:** it's the size you chose, both times. It never opens as a tiny window.

- [ ] **B5. Start with Windows**
  1. Go to Settings > **Capture**, turn on **Start With Windows**, and click **Save Settings**.
  2. Sign out of Windows and in again.
  - **Expect:** the Metal TV icon is in the tray, and clicking it opens the app.

- [ ] **B6. Shortcuts page**
  1. Press **?**, close the page with Esc, and press F1. Then go to Settings > **Hotkeys** and click **All shortcuts**.
  - **Expect:** the same page each time, with your own recorder keys under **While you play**. `?` also works on your keyboard's layout.
  2. Try every key on it once.
  - **Expect:** each does what the page says.

## C. In a real game

Set the capture target to **Auto-Detect Active Game Window** first (see B1).

- [ ] **C1. The four keys**
  1. Start a game and play for a minute. If the game runs as Administrator (e.g. Marvel Rivals), check for the amber **Hotkeys Blocked • `<Game>` (Admin)** pill and top banner, click **Restart as Administrator**, and approve UAC first. Press F8.
  - **Expect:** after restarting as Administrator (if needed), Settings > **Hotkeys** shows **Administrator** and F8 shows a "Clip Saved" message in the game.
  2. Press F7.
  - **Expect:** "Screenshot Saved", with the picture in the **Screenshots** folder inside your save folder.
  3. Press F9, play for 30 seconds, press F10, play on for 10 seconds, and press F9 again.
  - **Expect:** "Bookmark Added" after F10, and "Recording Saved" at the end.
  4. Open Metal TV.
  - **Expect:** the clip and the recording are in the library under the game's name. The recording has one orange diamond on its timeline.

- [ ] **C2. A bookmark without recording**
  1. In the game, without recording, press F10 at a moment you'll recognise.
  - **Expect:** "Bookmark Added", "Marked for your next clip".
  2. Press F8 within 30 seconds, and open the new clip.
  - **Expect:** a round bookmark icon on the timeline, at that moment.
  3. Right-click the icon, then click **Make a clip around this**.
  - **Expect:** the trim now runs from 20 seconds before it to 10 seconds after it, or to the end of the clip.

- [ ] **C2b. Automatic clips**
  1. In Settings > **Auto Clips**, turn on **Save My Best Kills by Themselves**, open each game you have, tick **Kill** (**KO** in Marvel Rivals) so that it says **Every Kill** or **Every KO**, and save. Then start Counter-Strike 2 (or restart it if it was open) and play a match against bots.
  - **Expect:** about 15 seconds after a kill, "Kill Saved" or "Double Kill Saved" shows in the game. Kills close together give one clip.
  2. Die, and watch a teammate get a kill.
  - **Expect:** no clip.
  3. Press F9, get a kill, and press F9 again.
  - **Expect:** no clip of its own, and the kill is marked on the recording's timeline.
  4. Do step 1 in League of Legends (Practice Tool) and in Dota 2 (with `-gamestateintegration` in its launch options), if you have them.
  5. Do step 1 in Valorant and in Marvel Rivals. Get two kills soon after each other, let a teammate get one, and die once.
  - **Expect:** one clip, named after your kills only: "Double Kill" in Valorant, "Double" in Marvel Rivals. The frame rate is the same as with automatic clips off.
  6. Look at the games in the list.
  - **Expect:** the covers of the Steam games in your library, and the icons of Valorant and League of Legends if they're installed. Other games show their initials.
  7. In one game, untick **Kill** and **Double Kill**, and save. Get a double kill, then a triple kill.
  - **Expect:** a clip of the triple kill only.
  8. Turn off Counter-Strike 2 only, and save.
  - **Expect:** `gamestate_integration_metaltv.cfg` is gone from `game\csgo\cfg` in the Counter-Strike folder.

- [ ] **C3. Separate sound**
  1. In Settings > **Sound**, turn on **Voice Chat** and **Microphone**, pick your **Voice App** (or leave **Auto-Detect**), pick your **Input Device** from your available microphones, click **Test Mic**, speak into your mic, and click **Stop & Play**, then click **Save Settings**.
  - **Expect:** the **Mic Test** meter moves as you speak, plays your recorded voice back through your speakers/headphones when you click **Stop & Play**, and lets you click **Play Again**.
  2. Play during a voice call (Discord, TeamSpeak, Zoom, or another app you chose). Talk, let a friend talk, and press F8.
  3. Open the clip. Under **Sound**, mute all but one track, and play. Do that for each track.
  - **Expect:** **Game Audio** has only the game, **Voice Chat** only your friend, and **Microphone** only the microphone you picked.

- [ ] **C4. A long recording**
  1. Press F9, play for at least 30 minutes, and press F9 again.
  2. Open the recording and play the last minute.
  - **Expect:** picture and sound still match, for example at a gunshot.

- [ ] **C4b. Clips and a recording together**
  1. With Replay on, press F9 in a game. After a minute press F10, then F8. Press F9 again 10 seconds later.
  - **Expect:** Task Manager > **Details** shows one `ffmpeg.exe` while both run, not two. The clip and the recording both play with picture and sound together, and the bookmark is at its moment in both.

- [ ] **C5. Push-to-talk**
  1. In Settings > **Sound**, turn on **Push-to-Talk**, enter your key at **Hold This Key**, and click **Save Settings**.
  2. In the game, talk without the key, then while holding it. Press F8 and listen to the clip.
  - **Expect:** only what you said while holding the key.
  3. Do the same in a game that runs as administrator.
  - **Expect:** the same. If your voice is missing, note which game it was.

- [ ] **C6. Status on screen**
  1. In Settings > **Sound**, turn on **Show Status While Playing**, pick a corner, and click **Save Settings**.
  2. Start a game in borderless or windowed mode.
  - **Expect:** a small box in that corner says REPLAY, with a microphone next to it.
  3. Press F9, then F10.
  - **Expect:** it says REC with the time, and counts the bookmark.
  4. Press F9 again and watch the recording.
  - **Expect:** the box isn't in the video.
  5. Do step 2 in a game that runs as administrator.
  - **Expect:** the box shows there too.

- [ ] **C7. "Metal, clip that"**
  1. In Settings > **Sound**, turn on **Say "Metal, clip that" to Save a Clip**, and click **Save Settings**.
  2. While replay is active in a game, let the mic sit through normal room noise and mouse/keyboard clicks for 30 seconds, then say `"Metal, clip that"` or `"Metal, clip it"` ten times with 15 seconds in between—calmly, quietly, and shouted—including with **Noise Gate** turned on. Do it once with sound on speakers and once with a headset.
  - **Expect:** "Clip Saved" each time. Write down how many of the ten worked.
  3. Play and talk for an hour without saying it.
  - **Expect:** no clips by themselves.
  4. Turn on **Push-to-Talk** and say it with the key held, then without.
  - **Expect:** it works only while the key is held.

- [ ] **C7b. Teach it your voice**
  1. In Settings > **Audio Tracks**, turn on **Say "Metal, clip that" to Save a Clip**, click **Save Settings**, and then **Teach It Your Voice**. Say it five times the way you would in a game, and then talk about something else until it's done.
  - **Expect:** it counts each time you say it, and ends with "It knows your voice now".
  2. In a game, say it ten times with 15 seconds in between, some calmly and some excitedly.
  - **Expect:** "Clip Saved" each time. Write down how many of the ten worked.
  3. Play and talk with friends for an hour without saying it.
  - **Expect:** no clips by themselves. Write down how many there were.
  4. Click **Forget My Voice**.
  - **Expect:** the button is **Teach It Your Voice** again.

- [ ] **C8. Frame rate**
  1. Note the game's frame rate at the same spot three times: with Metal TV closed, with it open, and with **Show Status While Playing** on.
  - **Expect:** hardly any difference. Write down the three numbers.
  2. To compare with Medal, follow [medal-benchmark.md](medal-benchmark.md). It also measures 1% lows, CPU, GPU, memory, saving time and clip quality.
  - **Expect:** a filled-in results page. That test needs an evening, so do it before a big release, not every time.

- [ ] **C9. Webcam in a clip and a recording**
  1. Go to Settings > **Capture** and find **WEBCAM**. Turn on **Record Webcam**, pick your **Camera**, drag the box to the top left, and click **Save Settings**.
  2. Start a game.
  - **Expect:** the camera's light is on, a small webcam icon shows next to the gear at the top right, and **Status** in the **WEBCAM** box says "On, and part of your clips".
  3. Wait a minute while you move and talk, and press F8. Then record for 30 seconds with F9.
  4. Open the clip and the recording.
  - **Expect:** you're at the top left in both, the size you chose, not stretched, and your lips match your voice.

- [ ] **C10. Move the webcam while the replay runs**
  1. While a game is open, drag the box to another corner in Settings, drag one of its corners to make it bigger, and click **Save Settings**. Wait 10 seconds and press F8.
  - **Expect:** in the clip, the webcam goes from the old place to the new one. The part from before you moved it is still there.

- [ ] **C11. Webcam hotkey**
  1. In Settings > **Hotkeys**, click the field at **Turn Webcam Off / On**, press F6, and click **Save Settings**.
  2. In the game, press it, wait 10 seconds, and press it again. Wait 10 seconds and press F8.
  - **Expect:** the camera's light and the webcam icon go off and on again. In the clip, you're gone for those 10 seconds and the game goes on.

- [ ] **C12. Webcam in screenshots**
  1. With **Show in Screenshots** off, press F7 in the game.
  - **Expect:** the screenshot shows the game without you, also where the webcam is in clips.
  2. Turn **Show in Screenshots** on, click **Save Settings**, and press F7 again.
  - **Expect:** you're in the screenshot.

- [ ] **C13. Webcam unplugged.** Only with a camera on a cable.
  1. During a recording, unplug the camera, wait 10 seconds, and plug it in again. Wait another 20 seconds and stop with F9.
  - **Expect:** while it's unplugged, the **WEBCAM** box says "Not working" and why. The recording goes on without a pause, and you're in it again after plugging in.
  2. Unplug it, and click the refresh button next to **Camera**.
  - **Expect:** if you picked that camera, it shows as "(Disconnected)". If it was the only one, the box says that no camera was found, and once **Record Webcam** is off you can't turn it on.

- [ ] **C14. Webcam used by another app**
  1. With Metal TV closed, open the Windows Camera app or a video call with your camera on. Then open Metal TV and start a game.
  - **Expect:** either both show you, or the **WEBCAM** box says why it isn't working. Clips are saved either way.
  2. Close the other app and wait a minute.
  - **Expect:** the webcam works in Metal TV by itself.

- [ ] **C15. The camera's light goes out**
  1. Set the capture target to **Auto-Detect Active Game Window**, with **Record Webcam** on, and close the game.
  - **Expect:** the light and the webcam icon go off within a few seconds.
  2. Start the game again, turn **Record Webcam** off, and click **Save Settings**.
  - **Expect:** the light goes off, and new clips don't show you.
  3. Turn it on again and save. Then quit from the tray.
  - **Expect:** the light goes off.

- [ ] **C16. The sounds**
  1. In Settings > **Sound** > **App Sounds**, click each style, then the play button of a few sounds.
  - **Expect:** you hear each one, and the three styles sound different.
  2. Drag the **Volume** slider, click the crossed-out speaker, then the full speaker.
  - **Expect:** a sample at the new volume when you let go, 0% without a sound, then 100% and a loud one.
  3. Click **Turn All Off**, turn on **Bookmark Added** only, and save. In a game, press F10, then F7.
  - **Expect:** a sound for the bookmark, none for the screenshot.
  4. Click **Turn All On** and save. In a game, press F8, F9, F9 and F7.
  - **Expect:** a sound for each: clip saved, recording started, recording stopped then saved, screenshot.
  5. Open the clip with **Game Audio** on **Only the Game**.
  - **Expect:** Metal TV's sounds aren't in it.

## D. Editing

- [ ] **D1. Simple trim**
  1. Open a clip and drag the orange handles at both ends of the timeline inwards. Click **Save trim**.
  - **Expect:** "Saved to your exports folder". The library shows a new clip marked **EXPORT**, with only the part you kept. The original is still whole.

- [ ] **D2. Cut, reorder and join**
  1. Open a clip and click the scissors under the video (**Split, reorder and join clips**).
  2. Click on the timeline and click **Split**. Do that at two places.
  - **Expect:** "3 parts" next to the timeline buttons.
  3. Click the middle part, then **Delete part**. Click the last part, then the arrow **Move this part earlier**.
  4. Click **Add clip** and pick another clip.
  5. Play it, then click **Save edit**.
  - **Expect:** the new file has the same parts in the same order, without a gap in the sound. Ctrl+Z takes back the last change.

- [ ] **D3. Hide part of the picture**
  1. Open a clip and click the crossed-out eye (**Hide parts of the picture**). Drag a box over a name in the picture and choose **Solid box**. Click **Done**.
  2. Click **Save trim** and open the new file from the library.
  - **Expect:** the name is covered during the whole video, also in the thumbnail.

- [ ] **D4. Playback speed**
  1. Open a clip with voices, and pick 0.25x, 0.5x, 1.5x and 2x in the speed list next to the play buttons.
  - **Expect:** it plays smoothly, the sound fits the picture, and voices don't get higher or lower.
  2. Set 0.5x and click **Save trim**. Open the new file.
  - **Expect:** it plays at normal speed.

- [ ] **D5. Thumbnail**
  1. Open a clip, stop at a frame you like, and click the picture icon (**Use as thumbnail**).
  - **Expect:** "Thumbnail changed", and the library shows that frame.
  2. Open it again and hide part of that frame (see D3). Go back to the library.
  - **Expect:** the same frame, with that part covered.

- [ ] **D6. Everything is remembered**
  1. Open a clip. Under **Sound**, mute the microphone and turn the game down. Drag a trim handle, and type something at "Add a note".
  2. Straight away quit from the tray.
  3. Open Metal TV and the same clip.
  - **Expect:** mute, volume, trim and note are as you left them.

- [ ] **D7. GIF**
  1. Open a clip, trim it to about 5 seconds, click **GIF**, then **Copy as GIF (works everywhere)**.
  - **Expect:** "GIF copied. Paste it with Ctrl+V."
  2. Paste it into Discord.
  - **Expect:** it moves by itself.

- [ ] **D8. Watch and trim with the keyboard**
  1. Open a clip with sound. Press Space, the arrow keys, comma and period. Hold an arrow key down.
  - **Expect:** play and pause, 5 seconds back or forward, and one frame at a time. Holding keeps skipping without the app getting stuck.
  2. While it plays, press I, and a bit later O.
  - **Expect:** the orange handles jump to those moments, and the part between them plays over and over.
  3. Click in the note and type a sentence with spaces, commas and the letters i, o, p, b and f.
  - **Expect:** the text appears, and nothing happens to the clip.

- [ ] **D8b. Moments on the timeline**
  1. Record a full match (F9) of a game with automatic clips turned on, and open the recording.
  - **Expect:** every kill and bookmark is in the **Moments** list and on the timeline. Icons that would overlap are one icon with a number.
  2. Hold the mouse over an icon, then click it. Do the same in the list. Click an icon with a number.
  - **Expect:** a label such as "3K 0:53". Each click jumps to that moment. The number opens a list to pick from.
  3. Hold Ctrl and turn the mouse wheel over the timeline, then turn it without Ctrl.
  - **Expect:** it zooms in around the mouse and the icons come apart, then it scrolls.
  4. Click **Add bookmark** above the timeline. In the list, click the pencil beside it and type a name. Quit Metal TV from the tray and open the recording again.
  - **Expect:** the bookmark is still there, with its name. The bin beside it deletes it.
  5. Click **All moments** above the timeline and turn off **Kills**.
  - **Expect:** single kills are gone from the timeline and the list. They're back when you open the recording again.
  6. Press F, move the mouse, and click an icon on the bar at the bottom.
  - **Expect:** the same icons as before, and the video jumps there.

- [ ] **D9. From clip to clip**
  1. In the library, pick a game at **All games** and open the second clip. Press Page Down and Page Up, and click the arrows next to **Clips**.
  - **Expect:** you go through the clips of that game in the library's order. At the first and last one, one arrow is grey and the key says so over the video.
  2. Hide a part in one clip, press Page Down straight away, and go back to the library.
  - **Expect:** the part is covered in that clip's picture.

- [ ] **D10. Full screen**
  1. Make the window a size of your own, not maximized. Open a clip and press F.
  - **Expect:** only the video, over the whole screen and the taskbar, without a border or round corners. The controls and the mouse pointer go after 2 seconds and come back when you move the mouse.
  2. Click once, then double-click.
  - **Expect:** one click pauses. The double-click leaves full screen without pausing or playing in between, and the window is exactly where and as large as it was.
  3. Maximize the window. Double-click the video, and press Esc.
  - **Expect:** the window is maximized again, the clip is still open, and **Restore** gives the size from step 1.
  4. Do step 3 on a second screen, if you have one, also with another display scaling.
  - **Expect:** full screen opens on the screen the window is on.
  5. Go into full screen, quit from the tray, and open Metal TV again.
  - **Expect:** a normal window, not full screen.

- [ ] **D11. Save a picture**
  1. Open a clip with a hidden part, pause, and press P.
  - **Expect:** a message at the bottom with the file's name. **Show in folder** opens **Screenshots** in your clips folder with the picture selected. It's as large as the video, shows the same moment, and the hidden part is covered.

## E. Sharing

- [ ] **E1. Small enough for Discord**
  1. Open a clip and click **Share**. Pick **Discord** and click **Make the file**.
  - **Expect:** "Video copied. Paste it with Ctrl+V."
  2. Paste it into Discord.
  - **Expect:** Discord takes it (under 20 MB), and it plays there.

- [ ] **E2. Muted sound stays private**
  1. Open a clip with your voice in it and mute **Microphone**. Go back to the library, right-click it, and click **Copy**.
  - **Expect:** it's refused: "Sound in this clip is muted, so the original can't be copied. Use Share instead."
  2. Right-click it, click **Share**, pick **Original** as the size, and click **Make the file**. Paste it into a folder and listen to all of it.
  3. Do the same with **20 MB**.
  - **Expect:** your voice is in neither file.

- [ ] **E3. Older exports follow**
  1. Open a clip with nothing hidden or muted, and click **Save trim**.
  2. In the original, mute a track or hide part of the picture.
  3. In the library, right-click the **EXPORT** and click **Copy**.
  - **Expect:** it's refused, because something in it was hidden or muted since it was made.

- [ ] **E4. Upload and link.** For each service you want to offer:
  1. In Settings > **Sharing**, pick the service, fill in its fields, and click **Save Settings**.
  - **Expect:** "Settings saved and synced."
  2. Open a clip, click **Share**, then the button that starts with **Upload to**.
  - **Expect:** progress, then "Link copied."
  3. Open the link on your phone. A Discord link only works for members of that server.
  - **Expect:** the clip plays.

- [ ] **E5. New clips go to Discord by themselves.** Use a channel of your own.
  1. In Settings > **Sharing**, pick **Discord**, paste the webhook URL, turn on **Post New Clips by Themselves**, and click **Save Settings**.
  2. Start a game and save two clips with F8. If you can, get an automatic clip too.
  - **Expect:** nothing is posted while the game is open. **Sharing** says it's waiting until the game closes, and how many clips are left.
  3. Hide a part of one clip and mute its microphone. Delete the other clip. Close the game.
  - **Expect:** within a minute or two, the remaining clips are in the channel, once each, with their titles. The part is hidden and the microphone can't be heard. The deleted clip isn't there.
  4. Make a full recording.
  - **Expect:** it isn't posted.
  5. Delete the webhook in Discord and save another clip.
  - **Expect:** one message that it wasn't posted, and the reason in **Sharing**. After you paste a new webhook and save, the clip is posted.
  6. Turn the switch off, save the settings, and save a clip.
  - **Expect:** it isn't posted.

## F. Installing

How to make the installer is in [release.md](release.md).

- [ ] **F1. Install**
  1. On a PC without developer tools, run `Setup.exe`.
  - **Expect:** no administrator prompt, and Metal TV opens. Windows may warn about an unknown publisher as long as it isn't signed.
  2. Save a clip, trim it and export it.
  - **Expect:** it all works, with the FFmpeg that came with the installer.

- [ ] **F2. Update**
  1. With an older version installed, go to Settings > **Updates** and click **Check Now**.
  - **Expect:** it downloads, and a bar at the bottom offers **Restart and Update**.
  2. Start a recording and look at that button. Then stop it, start an export, and look again.
  - **Expect:** it can't be clicked. It says "Stop the recording first", then "Wait for the export to finish".
  3. When both are done, click **Restart and Update**.
  - **Expect:** Metal TV comes back with the new version number, and your clips and settings are still there.

- [ ] **F3. Uninstall**
  1. Uninstall Metal TV in the Windows settings, and restart the PC.
  - **Expect:** Metal TV doesn't start. Your clips are still in their folder.
  2. Install it again.
  - **Expect:** your settings are back.

## G. Other PCs

- [ ] **G1. AMD graphics:** do C1, D1 and E1 on a PC with an AMD graphics card.
  - **Expect:** the same results, and Metal TV doesn't slow the game down much.
- [ ] **G2. Intel graphics:** the same on a PC with only Intel graphics.

## H. Web gallery

- [ ] **H1. Your own server**
  1. Set it up with Docker behind HTTPS, as [its guide](../gallery/README.md) says.
  2. In Settings > **Sharing**, pick **Web Server**. Enter the address, ending in `/upload`, and the token. Click **Save Settings**.
  3. Upload a clip as in E4, and open the link on a phone that isn't signed in.
  - **Expect:** the clip plays.
  4. On that phone, open the server's address without the rest of the link.
  - **Expect:** it asks for a password, and doesn't list any clips.

## I. Google Drive

Do I1 first; the others need it. Use a Google account you can sign in to on your phone too.

- [ ] **I1. Connect**
  1. Go to Settings > **Sharing** and read the **GOOGLE DRIVE** box.
  - **Expect:** it says new clips are uploaded in full quality, that only you can see them, and that the original still has the parts you've hidden.
  2. Click **Connect Google Drive**.
  - **Expect:** Google's page opens in your browser, and Metal TV shows **Cancel**.
  3. Click **Cancel**.
  - **Expect:** **Connect Google Drive** is back.
  4. Click it again, choose your account, and allow access.
  - **Expect:** the browser says to go back to Metal TV. The box shows your address and "Everything is uploaded."

- [ ] **I2. A new clip uploads by itself**
  1. With no game open, save a clip with F8, and go to Settings > **Sharing**.
  - **Expect:** "Uploading" with the clip's name and a percentage, then "Everything is uploaded."
  2. Open drive.google.com and look in the **Metal TV** folder.
  - **Expect:** the clip is there and plays.
  3. In the library, right-click the clip.
  - **Expect:** "On Google Drive" in grey, which can't be clicked.

- [ ] **I3. Older clips, exports and recordings**
  1. Record for 30 seconds with F9, and export a clip with **Save trim**.
  - **Expect:** neither uploads by itself.
  2. Right-click the recording and click **Upload to Google Drive**. Do the same with the export and with a clip from before I1.
  - **Expect:** "Added to your Google Drive uploads." each time, and all three arrive on Drive.

- [ ] **I4. It waits while you play**
  1. Start uploading a big recording as in I3. While it uploads, start a game.
  - **Expect:** Settings > **Sharing** says it's waiting until your game closes, with the number of clips left.
  2. Minimise the game.
  - **Expect:** it still waits.
  3. Close the game.
  - **Expect:** the upload goes on where it was, not from 0%.

- [ ] **I5. Losing the internet, and restarting**
  1. During a big upload, turn off the internet for a minute and turn it on again.
  - **Expect:** it goes on by itself where it was.
  2. During the upload, quit from the tray, restart the PC, and open Metal TV.
  - **Expect:** it goes on where it was. In the end the clip is on Drive once, not twice.

- [ ] **I6. Changed details**
  1. Rename a clip that's on Drive, and give it a tag.
  - **Expect:** within a few minutes, the clip's details file on Drive has a new "last modified" time. The video isn't uploaded again.

- [ ] **I7. Delete**
  1. Right-click a clip that's on Drive and click **Delete**.
  - **Expect:** the question says the copy on Google Drive stays there.
  2. Click **Delete Clip**.
  - **Expect:** it's gone from the library, and still on Drive.

- [ ] **I8. The sign-in stops working**
  1. At myaccount.google.com, under your connections to other apps, remove Metal TV. Then save a clip.
  - **Expect:** a message at the bottom says uploads stopped and that you should connect again. The **GOOGLE DRIVE** box shows **Connect Again**.
  2. Click **Connect Again** and sign in.
  - **Expect:** the clip uploads. Clips that were on Drive already aren't uploaded again.

- [ ] **I9. Disconnect**
  1. Click **Disconnect**.
  - **Expect:** it says what's on Google Drive stays there, and **Connect Google Drive** is back.
  2. Save a clip and wait a few minutes.
  - **Expect:** it isn't on Drive. Right-clicking a clip doesn't offer to upload it.

- [ ] **I10. Drive is almost full.** Only if you have an account with less than 2 GB left.
  1. Connect it and save a clip.
  - **Expect:** the box says uploads stopped because Drive is almost full, and nothing is uploaded.

- [ ] **I11. Only the videos**
  1. In Settings > **Sharing**, in the **GOOGLE DRIVE** box, turn on **Upload Only the Videos**. Save a clip with F8 and wait until it's uploaded.
  - **Expect:** in the **Metal TV** folder on Drive, the clip has only an `.mp4` file, with no `.jpg` or `.json` of the same name. Files that were there before stay.
  2. Add a note to that clip and wait a minute.
  - **Expect:** nothing is added on Drive.
  3. Turn the switch off and wait a minute.
  - **Expect:** the clip's `.jpg` and `.json` arrive. The video isn't uploaded again, so there's still one `.mp4`.

- [ ] **I12. Badges and the filter in the library**
  1. While Google Drive is connected and a game is open, save a clip with F8 and open the library.
  - **Expect:** the clip has a small clock at the bottom left of its picture.
  2. Close the game and watch the clip.
  - **Expect:** the clock becomes an arrow with a percentage, then a small drive. An export that you didn't upload has none of them. The list view shows the same.
  3. Click the drive button above the clips and choose **Not on Google Drive**, then **On Google Drive**.
  - **Expect:** only the clips that fit.
  4. Leave the filter on, and disconnect in Settings > **Sharing**.
  - **Expect:** the library shows every clip again, without badges and without the drive button.

- [ ] **I13. Only favorites**
  1. In the **GOOGLE DRIVE** box, turn on **Upload Favorites Only**. Save a clip with F8 and wait a minute.
  - **Expect:** it doesn't upload and has no badge.
  2. Give it a star.
  - **Expect:** it uploads within a minute.
  3. Take the star away.
  - **Expect:** it stays on Drive.
  4. Save another clip, and right-click it > **Upload to Google Drive**.
  - **Expect:** it uploads without a star.
  5. Save one more clip, then turn the switch off.
  - **Expect:** that clip uploads.

- [ ] **I14. How full Drive is**
  1. Compare **Storage** in the **GOOGLE DRIVE** box with one.google.com/storage.
  - **Expect:** about the same numbers.
  2. Only if you have an account with less than 3 GB left: connect it.
  - **Expect:** a warning that Google Drive is almost full, and what to do about it.

## J. Automatic clips

To be filled in per game as each one is built.

## K. Phone app

You need an Android phone (Android 8 or newer) and the Google account that's connected in Metal TV on your PC. At least three clips should be on Google Drive: one with a bookmark, tags and a note, and one that you don't mind hiding something in. Do K1 first.

- [ ] **K1. Install and connect**
  1. Open the APK file on your phone and tap **Install**. If Android asks, allow installing apps from there.
  - **Expect:** **Metal TV** is on your phone, with the cog icon.
  2. Open it, tap **Connect Google Drive**, then go back without choosing an account.
  - **Expect:** the start screen again, without an error.
  3. Tap **Connect Google Drive** and choose the same account as on your PC. Google may warn that the app isn't verified: continue, and allow access.
  - **Expect:** your clips, newest first, with their pictures, names and games.

- [ ] **K2. Find a clip**
  1. Tap the magnifying glass and type a game and a tag of the same clip.
  - **Expect:** the keyboard opens by itself, and the list gets shorter while you type.
  2. Go back.
  - **Expect:** the search closes and every clip is there again.
  3. Tap **All Games** and choose one. Then tap the star.
  - **Expect:** what you chose turns amber, and only matching clips show. If there are none, **Clear Filters** brings everything back.

- [ ] **K3. Watch**
  1. Tap a clip.
  - **Expect:** it starts within about 3 seconds on Wi-Fi, with sound. Your microphone is in it, if it was recorded.
  2. Drag the white dot on the timeline, tap an amber diamond, and tap both **10** buttons.
  - **Expect:** the video jumps there each time and goes on.
  3. Tap **1x** and choose **0.5x**, then **2x**.
  - **Expect:** slower, then faster. The sound follows.
  4. Tap the full-screen icon, turn the phone, then go back.
  - **Expect:** the video fills the screen without being stretched, and never starts over.
  5. Press the home button while it plays, wait a moment, and open the app again.
  - **Expect:** the sound stops as you leave. The video waits where it was.
  6. Go back to the library.
  - **Expect:** you're at the same place in the list.

- [ ] **K4. Hidden parts**
  1. On your PC, hide a part of a clip that's on Drive, and wait a minute. On the phone, pull the library down.
  - **Expect:** the clip's picture has that part covered.
  2. Open the clip, watch it from the start, and go in and out of full screen a few times.
  - **Expect:** a solid box covers that part all the time, also in the very first moment and while the phone turns.
  3. On your PC, also mute the microphone of the clip, and wait a minute. On the phone, tap **Share**, then **Save to this phone**.
  - **Expect:** it downloads, makes the video and says **Saved to your gallery.** In the gallery's video, the part is covered from the first to the last moment and the microphone can't be heard. The other sounds can.

- [ ] **K5. Share**

  Use the clip from K4, and check in every place that the part is covered and the microphone silent.
  1. Tap **Share**, then **More apps**, and send it to yourself.
  - **Expect:** the video arrives and plays with sound.
  2. Tap **Share**, then **TikTok**. Do the same with **YouTube**. You don't have to post it. An app you don't have isn't in the list.
  - **Expect:** the app opens with the video ready to post.
  3. Tap **Discord**, enter something that isn't a webhook address, then the real one.
  - **Expect:** the first is refused with how to find the right one. After the second, the clip is in the channel, and the next one is posted without asking.
  4. Tap **Copy link**, and open the link in a private browser window, or on a device that isn't signed in.
  - **Expect:** the video plays, perhaps after a few minutes. The clip isn't twice in the library on your phone or PC.
  5. Tap **Turn off link**, and load the link again.
  - **Expect:** it doesn't work anymore.
  6. Tap **Copy link**, then hide something else on your PC, wait a minute, and tap **Copy link** again.
  - **Expect:** the new link has it covered. The old one doesn't work.
  7. Start sharing again and tap **Cancel**.
  - **Expect:** it stops at once, and sharing works afterwards.

- [ ] **K6. Download**
  1. Tap **Download** on a clip, and turn Wi-Fi off halfway.
  - **Expect:** it stops, and says that downloads wait for Wi-Fi.
  2. Turn Wi-Fi on and tap **Download** again.
  - **Expect:** it goes on from where it was.
  3. Turn on flight mode, close the app completely, and open it again.
  - **Expect:** the library is there at once. The downloaded clip plays, others say that there's no internet connection.
  4. Turn flight mode off. In Settings, tap **On this phone** and remove the downloads.
  - **Expect:** it asks first, then says **No clips**. They're still on Drive.

- [ ] **K7. Account**
  1. Open Settings on the phone.
  - **Expect:** the same address as on your PC, and about the same storage.
  2. Tap **Disconnect**, then **Cancel**. Do it again and confirm.
  - **Expect:** first nothing changes. Then the start screen comes back.
  3. Check that your PC still says it's connected, then connect the phone again.
  - **Expect:** the PC wasn't signed out. Google asks which account to use.
  4. Leave the app open for more than an hour, then play a clip.
  - **Expect:** it plays without signing in again.

- [ ] **K8. Your phone's settings**
  1. Set the largest text size in Android, and open each screen.
  - **Expect:** every button can be read and reached.
  2. Fling through the whole library.
  - **Expect:** it doesn't stutter, and every picture belongs to its clip.

- [ ] **K9. Import**
  1. In the library, tap **+**, then **Import videos**, and pick two videos. One should be recorded upright.
  - **Expect:** both are there with a picture, length and size.
  2. Change a title, choose a game, add a tag, and tap **Import**. Close the app completely while they upload.
  - **Expect:** they go on uploading. That can take a while, because Android decides when.
  3. Wait until your PC has them. No game should run.
  - **Expect:** both are in the library on your PC and on the phone, once each, with the title, game and tag. They play, and the upright one is upright.
  4. Import another one with Wi-Fi off.
  - **Expect:** it waits for Wi-Fi, and goes on by itself once it's back.

- [ ] **K10. Clip a game**

  Install a game first, such as Mobile Legends: Bang Bang.
  1. Tap **+**, then **Record a game**. Tap **Play** beside the game, and allow what Android asks for: sound, notifications, and showing over other apps. If it asks what to share, choose the whole screen.
  - **Expect:** the game opens by itself, with a small round button at the side.
  2. Play for at least a minute, then tap the button once.
  - **Expect:** the ring turns for a moment, then **Clip saved • 30 s** shows at the top. The game goes on.
  3. Drag the button to the other side, near the top.
  - **Expect:** it stays where you let go, at the nearer side, and dragging saves nothing.
  4. Open the notification and tap **Stop**.
  - **Expect:** the button is gone, and so is the notification.
  5. Open the clip in the library.
  - **Expect:** it has the last 30 seconds before the tap, with the game's name, and sound that fits the picture. Without sound, try another game: some don't allow it.
  6. With **Record microphone** on, record again and talk.
  - **Expect:** you hear the game and yourself. If the game's voice chat is on, your voice may be missing.
  7. Record again. Drag the button onto the **X** that shows at the bottom.
  - **Expect:** the button is gone and the recording goes on. **Save Clip** in the notification saves a clip and then says so, and **Show Button** brings the button back.
  8. Stop, turn **Show Clip button** off, and record again.
  - **Expect:** no button, and the notification still saves clips. Turn it on again afterwards.
  9. Record again and lock the phone, then unlock it.
  - **Expect:** either it still records, or a notification says that it stopped. It never pretends to record.

- [ ] **K11. The recorder's memory**

  Needs a PC with `adb`, and USB debugging on the phone. The test app is called `io.github.famanias.metaltv.test`.
  1. Start recording at 30 s, 720p and 30 fps. After 2 minutes in a game, run `adb shell dumpsys meminfo io.github.famanias.metaltv.test:recorder`.
  - **Expect:** `TOTAL PSS` is under 100,000 (KB).
  2. Run it again after 30 minutes in the game.
  - **Expect:** about the same number.
  3. Stop the recorder and run it again.
  - **Expect:** `No process found`.

- [ ] **K12. Phone clips on the PC**
  1. Without internet, record a clip. Connect to Wi-Fi and open Metal TV on the phone.
  - **Expect:** the clip goes to Google Drive by itself, and is in the library once, not twice.
  2. Look in Metal TV on your PC a few minutes later.
  - **Expect:** the clip is there, with the same name and game.

## L. Changing clips on the phone

Use a clip on both the phone and the PC that you can miss, and a second one for the last test.

- [ ] **L1. Changes made while the PC is off**
  1. Close Metal TV on the PC, also from the icon by the clock.
  2. On the phone, open the clip. Under the three dots, tap **Edit details**, change the title and tap **Save**. Then put it in a new album, and tap **Add Bookmark**.
  - **Expect:** the phone shows it all at once, and "Your changes wait for your PC."
  3. Start Metal TV on the PC and wait two minutes.
  - **Expect:** the clip has the new title, the album and the bookmark. After pulling down the library on the phone, the line about waiting is gone.

- [ ] **L2. Changes on both sides**
  1. Turn on flight mode and mark the clip as a favorite on the phone. Rename it on the PC. Then turn flight mode off and pull down the library.
  - **Expect:** after two minutes, both the phone and the PC show the PC's title and the star.

- [ ] **L3. Delete**
  1. Delete the first clip on the phone, without **Also delete from my PC**.
  - **Expect:** it's gone from the phone, and its files are in Google Drive's trash. The PC still has it, and doesn't upload it again.
  2. Delete the second clip with **Also delete from my PC**.
  - **Expect:** within two minutes it's gone from the PC's library, and its file is in the Recycle Bin.

## M. Editing on the phone

Use your slowest phone, and clips that are on both the phone and the PC.

- [ ] **M1. Edit a clip**
  1. Mute the microphone of a clip on the PC and hide a part of its picture. Wait a minute, open it on the phone and tap **Edit**.
  - **Expect:** the preview plays with that part covered. Under **Sound** and **Hide**, neither can be undone.
  2. Trim both ends, split it and remove a piece from the middle. Go through **Undo** and **Redo**. Choose the vertical crop and move it. Hide something for a few seconds, then tap **Save**.
  - **Expect:** the preview shows each step. Nothing stutters for long or closes the app.
  3. Open the clip on the PC two minutes later, and play it.
  - **Expect:** the same cuts, crop and hidden areas, and what the PC hid and muted is still hidden and muted. An export looks the same.
  4. Share the clip from the phone and look at the video.
  - **Expect:** it has the edit too.

- [ ] **M2. Join five clips**
  1. Choose five clips in the library and join them. Trim each, crop to vertical, and make about a minute of video. While it's being made, open another app.
  - **Expect:** a notification shows how far it is, and says when it's done. The app doesn't crash.
  2. Add the video to your clips, and wait until the PC has it. No game should run.
  - **Expect:** it's in the library on the PC and on the phone, and plays without gaps between the parts. The five clips haven't changed.

- [ ] **M3. Edited on both**
  1. Turn on flight mode, trim a clip on the phone and save it. Then trim it in another way on the PC. Turn flight mode off.
  - **Expect:** the PC's edit stays, and the phone shows it after a refresh.

- [ ] **M4. Add a clip while editing**
  1. Record a clip on the phone. Edit another clip there, one that the PC has. Hide something in it for a few seconds, then tap **Add Clip** under **Cut** and pick the new one. Move it to the front, and tap **Save**.
  - **Expect:** a line says that what you hid is hidden all the time now. After saving, the clip plays with the added one in it.
  2. Do this while Metal TV on the PC is closed. Start it, and look at the clip once the new one has arrived.
  - **Expect:** it has the same parts in the same order. The two original videos haven't changed.

## N. Auto montage and stats

You need clips with kills on Google Drive, uploaded by this version of Metal TV, and a few with a tag.

- [ ] **N1. Auto montage**
  1. On the phone, tap **+**, then **Auto montage**. Choose a game, an album and a period, and go through the lengths.
  - **Expect:** the picked clips change with it. The biggest multi-kills come first, and nothing is in it twice.
  2. Tap **Make Montage**.
  - **Expect:** the clips download if they have to, and the editor opens with short parts around the kills. It's about as long as you chose, or shorter if there aren't enough clips.
  3. Hide a part of one of these clips on the PC first, and cut a kill out of another. Make the montage again after a minute.
  - **Expect:** the hidden part is covered, and the kill that you cut out isn't in it.
  4. Change something, go through it to the end and save it to the phone.
  - **Expect:** the video is as in the preview.

- [ ] **N2. Stats**
  1. Tap the stats icon in the library, and choose a game. On the PC, choose the same game and **Clips**.
  - **Expect:** for the weeks shown, the phone counts the same clips as the PC, if all of them are on Google Drive.
  2. Tap **Timeline**, open a clip and go back.
  - **Expect:** all clips by day, also sessions and exports. You're back at the same place with the same game.

- [ ] **N3. Map in Counter-Strike 2**
  1. Turn on automatic clips for Counter-Strike 2 and restart the game. Save a clip in a match, and one in the main menu a few minutes later.
  - **Expect:** the first has the map beside the game's name in the clip's details, on the PC and on the phone, and searching for the map finds it. The second has none.
