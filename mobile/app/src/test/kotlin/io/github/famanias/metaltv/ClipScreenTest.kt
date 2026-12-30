package io.github.famanias.metaltv

import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.activity.ComponentActivity
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

private const val SMALL = "w360dp-h640dp-xhdpi"
private const val LYING = "w891dp-h411dp-land-xxhdpi"

@UnstableApi
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = PHONE)
class ClipScreenTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val store = SampleStore()
    private val shared = mutableListOf<ShareEnd.Ready>()
    private var player = SamplePlayer()
    private var made = 0
    private var open by mutableStateOf(true)
    private val ascent = sampleClips[0]
    private val baron = sampleClips[2]

    private fun open(clip: Clip = ascent) {
        store.state.value = store.state.value.copy(clips = store.state.value.clips.map { if (it.id == clip.id) clip else it })
        compose.show {
            val state by store.state.collectAsState()
            if (open) ClipScreen(
                store, state, state.clips.first { it.id == clip.id }, { open = false },
                newPlayer = { made++; player }, handOver = { _, ready -> shared += ready },
            )
        }
        compose.waitForIdle()
    }

    private fun update(clip: Clip) {
        store.state.value = store.state.value.copy(clips = store.state.value.clips.map { if (it.id == clip.id) clip else it })
        compose.waitForIdle()
    }

    private fun at(ms: Long) = compose.runOnIdle { player.seekTo(ms) }
    private fun tap(says: String) = compose.onNodeWithContentDescription(says).performClick()
    private fun says(text: String) = compose.onNodeWithText(text, substring = true).assertExists()

    @Test fun plays_when_opened() {
        open()
        at(41_000)
        compose.shot("clip")
        assertTrue(player.playWhenReady)
        says("00:41 / 02:00")
        says("210 MB")
        tap("Pause")
        assertFalse(player.playWhenReady)
        tap("Forward 10 seconds")
        assertEquals(51_000, player.currentPosition)
        tap("Back 10 seconds")
        tap("Video")
        assertTrue(player.playWhenReady)
        compose.onNodeWithContentDescription("Speed, 1x").performClick()
        compose.shot("clip-speed")
        compose.onNodeWithText("0.25x").performClick()
        assertEquals(0.25f, player.playbackParameters.speed)
        compose.onNodeWithContentDescription("Speed, 0.25x").assertExists()
    }

    @Test fun skips_along_the_timeline() {
        open()
        val line = compose.onNodeWithContentDescription("Timeline")
        // Close to the bookmark at 01:15, which is 5/8 of the way.
        line.performTouchInput { click(Offset(16.dp.toPx() + (width - 32.dp.toPx()) * 0.64f, centerY)) }
        compose.waitForIdle()
        assertEquals(75_000f, player.currentPosition.toFloat(), 60f) // It plays on.
        line.performTouchInput { down(center); moveTo(centerLeft); }
        compose.waitForIdle()
        says("00:00 / 02:00")
        line.performTouchInput { moveTo(centerRight); up() }
        compose.waitForIdle()
        assertEquals(120_000f, player.currentPosition.toFloat(), 60f)
    }

    @Test fun plays_again_from_the_start() {
        open()
        at(120_000)
        compose.runOnIdle { player.become(Player.STATE_ENDED) }
        tap("Play")
        assertEquals(0, player.currentPosition)
        assertTrue(player.playWhenReady)
    }

    @Test fun says_what_is_wrong_and_tries_again() {
        open()
        at(30_000)
        compose.runOnIdle { player.become(Player.STATE_BUFFERING) }
        compose.onNodeWithContentDescription("Loading").assertDoesNotExist()
        compose.mainClock.advanceTimeBy(1_000)
        compose.onNodeWithContentDescription("Loading").assertExists()
        compose.runOnIdle {
            player.become(Player.STATE_IDLE, PlaybackException("", java.net.UnknownHostException(), PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED))
        }
        says("There's no internet connection.")
        compose.shot("clip-error")
        compose.onNodeWithText("Try Again").performClick()
        compose.waitForIdle()
        assertEquals(30_000L, player.loaded.last().second)
        assertTrue(player.playWhenReady)
        compose.onNodeWithText("Try Again").assertDoesNotExist()
    }

    @Test fun one_player_in_and_out_of_full_screen() {
        open()
        tap("Full screen")
        compose.waitForIdle()
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE, compose.activity.requestedOrientation)
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED, compose.activity.requestedOrientation)
        assertTrue(open)
        assertEquals(1, made)
        assertEquals(1, player.loaded.size)
        val view = player.video
        tap("Full screen")
        compose.waitForIdle()
        assertTrue(view === player.video && view!!.isAttachedToWindow)
        compose.runOnIdle { open = false }
        compose.waitForIdle()
        assertTrue(player.released)
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED, compose.activity.requestedOrientation)
    }

    @Test @Config(qualifiers = LYING) fun full_screen() {
        open(baron.copy(details = baron.details!!.copy(bookmarks = listOf(Bookmark(75_000)))))
        at(41_000)
        compose.shot("clip-lying")
        tap("Full screen")
        compose.shot("clip-full")
        // They go away by themselves while it plays, and a tap brings them back.
        compose.mainClock.advanceTimeBy(5_000)
        compose.onNodeWithContentDescription("Timeline").assertDoesNotExist()
        compose.shot("clip-full-plain")
        covered(baron)
        tap("Video")
        compose.onNodeWithContentDescription("Timeline").assertExists()
        assertTrue(player.playWhenReady)
        tap("Pause")
        compose.mainClock.advanceTimeBy(10_000)
        compose.onNodeWithContentDescription("Timeline").assertExists()
    }

    @Test fun pauses_in_the_background() {
        open()
        compose.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        assertFalse(player.playWhenReady)
        assertFalse(player.released)
    }

    /** In what's really on the screen, the boxes are black and just outside them is the video: a hole without a real screen. */
    private fun covered(clip: Clip) {
        compose.waitForIdle()
        val root = compose.activity.window.decorView
        val picture = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(picture))
        val at = IntArray(2).also { player.video!!.getLocationInWindow(it) }
        val video = player.video!!
        val boxes = clip.details!!.edit!!.blur
        assertTrue(boxes.isNotEmpty())
        for (box in boxes.map { it.on(video.width.toFloat(), video.height.toFloat()) }) {
            val (left, top, right, bottom) = listOf(box.left, box.top, box.right, box.bottom).map { it.toInt() }
            for (x in listOf(left, (left + right) / 2, right - 1)) for (y in listOf(top, (top + bottom) / 2, bottom - 1)) {
                assertEquals("$x,$y", android.graphics.Color.BLACK, picture.getPixel(at[0] + x, at[1] + y))
            }
            for ((x, y) in listOf(left - 1 to top, right to top, left to top - 1, left to bottom)) {
                assertEquals("$x,$y", android.graphics.Color.TRANSPARENT, picture.getPixel(at[0] + x, at[1] + y))
            }
        }
    }

    @Test fun covers_what_is_hidden_and_follows_changes() {
        open(baron)
        compose.shot("clip-hidden")
        covered(baron)
        val more = sampleEdit(blur = listOf(HiddenBox(0.6f, 0.7f, 0.3f, 0.2f), HiddenBox(0.1f, 0.1f, 0.2f, 0.1f)))
        val changed = baron.copy(details = baron.details!!.copy(edit = more))
        update(changed)
        covered(changed)
        assertEquals(1, player.loaded.size)
        // The PC can't tell any more: it stops at once.
        update(baron.copy(details = null, noDetails = NoDetails.Unreadable))
        assertTrue(player.released)
        compose.onNodeWithText("Play Anyway").assertExists()
    }

    @Test fun a_tall_video_keeps_its_own_shape() {
        player = SamplePlayer(size = VideoSize(1080, 1920))
        open(baron)
        val video = player.video!!
        assertEquals(9 / 16f, video.width.toFloat() / video.height, 0.01f)
        covered(baron)
        compose.shot("clip-tall")
    }

    @Test fun a_square_video_keeps_its_own_shape() {
        player = SamplePlayer(size = VideoSize(1000, 1000))
        open(baron)
        assertEquals(player.video!!.width, player.video!!.height)
        covered(baron)
    }

    @Test fun asks_first_when_something_may_be_hidden() {
        for ((clip, sentence) in listOf(
            ascent.copy(details = null, noDetails = NoDetails.Unreadable) to "can't read what you hid",
            ascent.copy(details = null) to "can't read what you hid",
            ascent.copy(details = ascent.details!!.copy(edit = null)) to "can't read what you hid",
            ascent.copy(details = ascent.details.copy(editUnreadable = true)) to "can't read what you hid",
            ascent.copy(details = ascent.details.copy(outdatedExport = true)) to "after this export was made",
            ascent.copy(details = null, noDetails = NoDetails.NeedsUpdate) to "Update Metal TV",
        )) assertTrue(whyWait(clip)!!.contains(sentence))
        assertNull(whyWait(ascent))
        assertNull(whyWait(sampleClips.last()))

        open(ascent.copy(details = null, noDetails = NoDetails.NeedsUpdate))
        compose.shot("clip-update")
        assertEquals(0, made)
        compose.onNodeWithText("Play Anyway").performClick()
        compose.waitForIdle()
        assertTrue(player.playWhenReady)
        // Now something else is wrong, so it asks again.
        update(ascent.copy(details = null, noDetails = NoDetails.Unreadable))
        compose.onNodeWithText("Play Anyway").assertExists()
    }

    @Test fun a_clip_without_details_plays() {
        open(sampleClips.last())
        compose.shot("clip-bare")
        assertTrue(player.playWhenReady)
    }

    @Test fun plays_the_clips_that_were_added_to_it() {
        val tall = baron.copy(details = baron.details!!.copy(width = 1080, height = 1920, edit = sampleEdit(blur = listOf(HiddenBox(0.2f, 0.2f, 0.3f, 0.1f)))))
        store.state.value = store.state.value.copy(clips = store.state.value.clips.map { if (it.id == tall.id) tall else it })
        open(ascent.copy(details = ascent.details!!.copy(edit = sampleEdit(parts = listOf(Part(ascent.id, 0.0, 10.0), Part(tall.id, 5.0, 15.0))))))
        says("00:00 / 00:20")
        assertEquals(listOf(ascent, tall).map(store::videoUri), player.items.map { it.localConfiguration!!.uri })
        compose.onNodeWithText("This clip has parts of other clips", substring = true).assertDoesNotExist()
        compose.onNodeWithText("Add Bookmark").assertDoesNotExist()
        compose.runOnIdle { player.seekTo(1, 4_000) }
        says("00:14 / 00:20")
        compose.shot("clip-joined")
    }

    @Test fun says_what_is_different_here() {
        val edit = sampleEdit(parts = listOf(Part(null, 0.0, 3.0)), trim = listOf(1.0, 2.0))
        open(ascent.copy(details = ascent.details!!.copy(edit = edit, tracks = listOf(Track("game", 0), Track("mic", 1)))))
        says("The microphone isn't in this clip's sound.")
        says("This clip has parts of other clips in it. One of them can't be shown on this phone, so here it plays whole and without them.")
        compose.shot("clip-remarks")
        update(ascent.copy(details = ascent.details.copy(edit = sampleEdit(volumes = listOf(Volume("game", 0.5f, false, phone = true))))))
        says("You changed the sound of this clip.")
        compose.onNodeWithText("The microphone isn't in this clip's sound.").assertDoesNotExist()
    }

    @Test fun plays_the_clip_as_it_was_edited() {
        // Two parts of it, with the bookmark at 01:15 in the second, and cropped to its right side.
        val edit = sampleEdit(parts = listOf(Part(ascent.id, 10.0, 20.0), Part(ascent.id, 70.0, 90.0))).copy(crop = Crop(CropTo.Tall, 1f))
        open(ascent.copy(details = ascent.details!!.copy(edit = edit)))
        says("00:00 / 00:30")
        assertEquals(listOf(10_000L to 20_000L, 70_000L to 90_000L), player.items.map { it.clippingConfiguration.startPositionMs to it.clippingConfiguration.endPositionMs })
        tap("Pause")
        compose.runOnIdle { player.seekTo(1, 4_000) }
        says("00:14 / 00:30")
        compose.shot("clip-edited")
        tap("Back 10 seconds")
        assertEquals(0 to 4_000L, player.currentMediaItemIndex to player.currentPosition)
        tap("Forward 10 seconds")
        assertEquals(1 to 4_000L, player.currentMediaItemIndex to player.currentPosition)
        // Changed on the PC meanwhile.
        update(ascent.copy(details = ascent.details.copy(edit = sampleEdit(trim = listOf(1.0, 26.0)))))
        says("00:00 / 00:25")
        // Another player beside this one could be one too many for the phone.
        assertFalse(player.released)
        assertEquals(1, made)
    }

    @Test fun downloads_and_removes() {
        open()
        compose.onNodeWithText("Download").performClick()
        store.set(ascent, Download.Running(0.42f))
        compose.shot("clip-downloading")
        compose.onNodeWithText("Cancel • 42%").performClick()
        store.set(ascent, Download.Failed("There's not enough room on this phone."))
        says("There's not enough room on this phone.")
        compose.shot("clip-download-failed")
        store.set(ascent, Download.Done(1))
        compose.onNodeWithText("Downloaded").performClick()
        compose.shot("clip-remove")
        compose.onNodeWithText("Remove").performClick()
        compose.waitForIdle()
        assertEquals(listOf("download ascent", "cancel ascent", "remove ascent"), store.calls)
        assertEquals("one place, one start", 1, player.loaded.size)
    }

    /** Gone from Drive, and then its download is removed too. */
    @Test fun closes_by_itself_when_the_clip_is_gone() {
        store.set(ascent, Download.Done(1))
        compose.show { MetalApp(store, emptySet()) {} }
        compose.onNodeWithText(ascent.heading).performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Downloaded").performClick()
        compose.onNodeWithText("Remove").performClick()
        store.state.value = store.state.value.let { it.copy(clips = it.clips - ascent, downloads = emptyMap()) }
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Timeline").assertDoesNotExist()
        compose.onNodeWithText(baron.heading).assertExists()
    }

    @Test fun shares_once_it_is_downloaded() {
        open()
        compose.onNodeWithText("Share").performClick()
        compose.waitForIdle()
        store.set(ascent, Download.Running(0.1f))
        compose.onNodeWithText("Preparing…").assertIsNotEnabled()
        compose.shot("clip-preparing")
        assertTrue(shared.isEmpty())
        store.set(ascent, Download.Done(1))
        compose.waitForIdle()
        assertEquals(listOf(ascent), shared.map { it.clip })
        assertFalse(player.playWhenReady)
        compose.onNodeWithText("Share").assertExists()
    }

    @Test fun opens_nothing_once_the_user_has_left() {
        open()
        compose.onNodeWithText("Share").performClick()
        compose.waitForIdle()
        store.set(ascent, Download.Running(0.1f))
        compose.waitForIdle()
        // In another app.
        compose.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        store.set(ascent, Download.Done(1))
        compose.waitForIdle()
        compose.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        compose.waitForIdle()
        assertTrue(shared.isEmpty())
        // In the library.
        store.set(ascent, null)
        compose.onNodeWithText("Share").performClick()
        compose.waitForIdle()
        store.set(ascent, Download.Running(0.1f))
        compose.runOnIdle { open = false }
        compose.waitForIdle()
        store.set(ascent, Download.Done(1))
        compose.waitForIdle()
        assertTrue(shared.isEmpty())
    }

    @Test fun says_why_it_cannot_be_shared() {
        open(baron)
        compose.onNodeWithText("Share").performClick()
        says("Parts of this clip are hidden")
        compose.shot("clip-refused")
        compose.onNodeWithText("OK").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("OK").assertDoesNotExist()
        store.now = null
        compose.onNodeWithText("Share").performClick()
        says("The connection to Google Drive broke off. Try again.")
        assertTrue(shared.isEmpty())
    }

    @Test fun asks_before_sharing_all_of_a_trimmed_clip() {
        open(ascent.copy(details = ascent.details!!.copy(edit = sampleEdit(trim = listOf(1.0, 2.0)))))
        compose.onNodeWithText("Share").performClick()
        compose.shot("clip-trimmed")
        compose.onNode(hasText("Cancel")).performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Share").assertExists()
        assertTrue(store.calls.none { it.startsWith("download") })
        compose.onNodeWithText("Share").performClick()
        compose.onNode(hasText("Share") and hasAnyAncestor(isDialog())).performClick()
        compose.waitForIdle()
        assertEquals(listOf("download ascent"), store.calls)
    }

    @Test @Config(qualifiers = SMALL, fontScale = 1.5f) fun fits_a_small_phone_with_large_text() {
        open()
        store.set(ascent, Download.Running(0.42f))
        compose.shot("clip-small")
        says("Last round")
        compose.onNodeWithText("Last round", substring = true).performScrollTo()
        compose.shot("clip-small-end")
        compose.onNodeWithText("Share").performScrollTo().performClick()
    }

    @Test @Config(qualifiers = SMALL, fontScale = 1.5f) fun a_long_refusal_fits_a_small_phone() {
        open(baron)
        compose.onNodeWithText("Share").performScrollTo().performClick()
        compose.shot("clip-small-refused")
    }

    @Test fun a_downloaded_video_that_does_not_start_gets_another_player_and_then_a_sentence() {
        val made = mutableListOf<SamplePlayer>()
        lateinit var playback: Playback
        compose.mainClock.autoAdvance = false
        compose.setContent { playback = rememberPlayback({ SamplePlayer().also { new -> made += new; new.stalls = true } }, android.net.Uri.parse("file:///a.mp4"), 60_000) }
        fun wait(ms: Long) = repeat((ms / 100).toInt()) {
            org.robolectric.shadows.ShadowSystemClock.advanceBy(java.time.Duration.ofMillis(100))
            compose.mainClock.advanceTimeBy(100)
            org.robolectric.shadows.ShadowLooper.idleMainLooper()
            compose.waitForIdle()
        }
        wait(3_000)
        assertEquals(1, made.size)
        wait(10_000)
        assertEquals(listOf(true, false), made.map { it.released })
        assertEquals("The video couldn't be played.", playback.problem)
        playback.retry(android.net.Uri.parse("file:///a.mp4"))
        org.robolectric.shadows.ShadowLooper.idleMainLooper()
        assertEquals(null, playback.problem)
    }
}
