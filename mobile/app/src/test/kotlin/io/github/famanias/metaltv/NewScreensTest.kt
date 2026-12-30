package io.github.famanias.metaltv

import android.view.View
import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.unit.dp
import androidx.media3.common.util.UnstableApi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.time.LocalDate

/** The size of the design's pictures. */
private const val DESIGN = "w411dp-h731dp-xxhdpi"

@UnstableApi
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = DESIGN)
class NewScreensTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val clutch = sampleClips[0].let {
        val moments = listOf(
            Moment(18_000, "kill", label = "Kill"), Moment(37_000, "kill", label = "Double Kill"),
            Moment(55_000, "bookmark"), Moment(92_000, "kill", label = "Triple Kill"),
        )
        it.copy(details = it.details!!.copy(moments = moments))
    }
    private val store = SampleStore(StoreState(Account.Connected("player@example.com"), listOf(clutch) + sampleClips.drop(1), downloads = mapOf("ascent" to Download.Done(1))))
    private val calls = mutableListOf<String>()
    private val before = recentPictures.putCount()

    private fun shot(name: String, pictures: Int = 0) {
        compose.waitUntil(10_000) { recentPictures.putCount() >= before + pictures }
        compose.shot("new/$name")
    }
    private fun tap(text: String) = compose.onNodeWithText(text).performClick()
    private fun tapIcon(says: String) = compose.onNodeWithContentDescription(says).performClick()
    private fun app(features: Set<Feature> = Feature.entries.toSet()) = compose.show { MetalApp(store, features) { calls += "connect" } }

    @Test fun library_new_menu() {
        app()
        tapIcon("New")
        shot("01", 2)
        for (row in listOf("Record a game", "Import videos", "Join clips", "Auto montage")) compose.onNodeWithText(row).assertIsDisplayed()
        tap("Record a game")
        compose.onNodeWithText("Start Recorder").assertIsDisplayed()
        tapIcon("Back")
        tapIcon("Stats")
        tap("Timeline")
        shot("18")
        tap("Final Ring Wipe")
        compose.onNodeWithText("Share").assertExists()
    }

    @Test fun a_release_without_the_features_shows_none_of_them() {
        app(emptySet())
        for (icon in listOf("New", "Stats")) compose.onNodeWithContentDescription(icon).assertDoesNotExist()
        compose.onNodeWithText("Ascent 1v4 Clutch").performTouchInput { longClick() }
        // Holding a card only opens it, as before.
        compose.onNodeWithText("1 selected").assertDoesNotExist()
        assertEquals(emptySet<Feature>(), Feature.entries.toSet() - Feature.here) // this is a debug build
    }

    @Test fun selects_and_deletes_clips() {
        app()
        compose.onNodeWithText("Ascent 1v4 Clutch").performTouchInput { longClick() }
        compose.onNodeWithText("1 selected").assertIsDisplayed()
        compose.onNodeWithText("Join").assertIsNotEnabled()
        tap("Final Ring Wipe")
        shot("02", 2)
        compose.onNodeWithText("2 selected").assertIsDisplayed()
        tap("Favorite")
        assertTrue("favorite ascent,ring true" in store.calls)

        compose.onNodeWithText("Final Ring Wipe").performTouchInput { longClick() }
        tap("Ascent 1v4 Clutch")
        tap("Delete")
        shot("05")
        tap("Also delete from my PC")
        compose.onAllNodesWithText("Delete").onLast().performClick()
        assertTrue("delete ring,ascent and from the PC" in store.calls)
        compose.onNodeWithText("Final Ring Wipe").assertDoesNotExist()
        compose.onNodeWithText("METAL TV").assertIsDisplayed()
    }

    @Test fun makes_an_album() {
        app()
        compose.onNodeWithText("Ascent 1v4 Clutch").performTouchInput { longClick() }
        tap("Album")
        shot("02-album")
        tap("New album")
        compose.onNodeWithText("Create Album").assertIsNotEnabled()
        compose.onNode(hasSetTextAction()).performTextInput("ranked")
        compose.onNodeWithText("There's already an album with this name.").assertIsDisplayed()
        compose.onNode(hasSetTextAction()).performTextReplacement("Best clutches")
        tapIcon("Final Ring Wipe")
        shot("04", 4)
        tap("Create Album")
        assertTrue("add ascent,ring to Best clutches" in store.calls)
        tap("All Albums")
        compose.onAllNodesWithText("Best clutches").onLast().performClick()
        tap("Best clutches")
        shot("04-menu")
        tap("Edit album")
        compose.onNode(hasSetTextAction()).performTextReplacement("Wins")
        tapIcon("Final Ring Wipe")
        tap("Save")
        assertEquals(listOf("take ring from Best clutches", "rename Best clutches to Wins"), store.calls.takeLast(2))
    }

    @Test fun edits_the_details() {
        app()
        tap("Ascent 1v4 Clutch")
        tapIcon("More")
        shot("06-more")
        tap("Edit details")
        compose.onNodeWithContentDescription("Title").performClick()
        shot("03")
        tap("clutch")
        tap("Add tag")
        shot("03-tag")
        compose.onNodeWithContentDescription("New tag").performTextInput("#Ace")
        tap("Add")
        compose.onNodeWithContentDescription("Title").performTextReplacement(" ")
        compose.onNodeWithText("Save").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Title").performTextReplacement("Ace on Ascent")
        tapIcon("Back")
        compose.onNodeWithText("Discard your changes?").assertIsDisplayed()
        tap("Cancel")
        tap("Save")
        assertTrue(store.calls.any { it == "edit ascent: Ace on Ascent, [ranked, Ace], Last round, everyone was quiet on the call., true" })
        compose.onNodeWithText("Ace on Ascent").assertIsDisplayed()
    }

    @Test fun shows_moments_in_the_player() {
        var player: SamplePlayer? = null
        compose.show {
            val state by store.state.collectAsState()
            ClipScreen(
                store, state, state.clips.first(), {}, ClipActions({ calls += "details" }, { calls += "album" }, { calls += "edit" }, { close -> ShareRoute(store, ShareWhat.Saved(clutch), close) }),
                newPlayer = { SamplePlayer().also { player = it } },
            )
        }
        compose.waitForIdle()
        val bar = compose.onNodeWithContentDescription("Timeline")
        bar.performTouchInput { click(Offset(92 / 120f * (width - 32.dp.toPx()) + 16.dp.toPx(), centerY)) }
        assertEquals(92_000, player!!.currentPosition)
        compose.onNodeWithText("3K").assertIsDisplayed()
        shot("06")
        compose.onNodeWithText("Add Bookmark").performScrollTo().performClick()
        // It plays on meanwhile.
        assertTrue(store.calls.last(), store.calls.last().startsWith("bookmark ascent 92"))
        // Tapped again, a badge for several goes on to the next one. Held, it opens the bookmark.
        bar.performTouchInput { longClick(Offset(55 / 120f * (width - 32.dp.toPx()) + 16.dp.toPx(), centerY)) }
        shot("06-bookmark")
        compose.onNodeWithContentDescription("Name").performTextInput("Nice")
        tap("Save")
        assertTrue("name ascent 55000 Nice" in store.calls)
        compose.onNodeWithText("Edit").performScrollTo().performClick()
        assertEquals(listOf("edit"), calls)
        tap("Share")
        shot("08")
    }

    @Test fun shares() {
        var state by mutableStateOf(ShareState(linkOn = true, message = "Link copied.", qualities = listOf(Quality(), Quality(1080, 60)), available = ShareTo.entries.toSet() - ShareTo.TikTok))
        compose.show { ShareSheet(state, { calls += "$it" }, { calls += "$it" }, { calls += "cancel" }, { calls += it }, { calls += "off" }, {}) }
        shot("08-done")
        compose.onNodeWithText("TikTok").assertDoesNotExist()
        tap("Turn off link")
        tap("1080p • 30 fps")
        tap("1080p • 60 fps")
        tap("YouTube")
        state = state.copy(work = Work("Making the video", 0.42f))
        shot("08-work")
        tap("Cancel")
        state = ShareState(asksWebhook = true, problem = "Discord doesn't know this address.")
        shot("08-webhook")
        compose.onNodeWithText("Save").assertIsNotEnabled()
        compose.onNode(hasSetTextAction()).performTextInput(" https://discord.com/api/webhooks/1/a ")
        tap("Save")
        assertEquals(listOf("off", "1080p • 60 fps", "YouTube", "cancel", "https://discord.com/api/webhooks/1/a"), calls)
    }

    @Test fun imports() {
        var items by mutableStateOf(
            listOf(
                ImportItem("a", null, 38.0, 64L shl 20, "Triple at the lord", "Mobile Legends", listOf("ranked")),
                ImportItem("b", null, 65.0, 112L shl 20, "Last push", "", listOf("ranked")),
            ),
        )
        compose.show {
            ImportScreen(items, listOf("Mobile Legends", "VALORANT"), listOf("clutch"), { new -> items = items.map { if (it.id == new.id) new else it } }, { id -> items = items.filter { it.id != id } }, { calls += "import" }, {})
        }
        shot("07")
        compose.onNodeWithText("Choose a game").performScrollTo().performClick()
        tap("Another game")
        compose.onNodeWithContentDescription("Game").performTextInput("Wild Rift")
        assertEquals("Wild Rift", items[1].game)
        tapIcon("Leave out Triple at the lord")
        compose.onNodeWithText("Import 1 video").assertIsDisplayed()
        tap("Import")
        assertEquals(listOf("import"), calls)
        store.state.value = store.state.value.copy(uploads = listOf(Upload("a", "Triple at the lord", "", UploadState.Running(0.4f)), Upload("b", "Last push", "", UploadState.Failed("Google Drive is full."))))
    }

    @Test fun shows_uploads_in_the_library() {
        store.state.value = store.state.value.copy(
            uploads = listOf(Upload("a", "Triple at the lord", "", UploadState.Running(0.4f)), Upload("b", "Last push", "", UploadState.Failed("Google Drive is full."))),
        )
        compose.show {
            val state by store.state.collectAsState()
            LibraryScreen(store, state, {}, {}, {}, LibraryActions(onCancelUpload = { calls += "cancel ${it.id}" }, onRetryUpload = { calls += "retry ${it.id}" }))
        }
        shot("07-uploads", 1)
        tapIcon("Try again")
        compose.onAllNodesWithContentDescription("Cancel the upload").onFirst().performClick()
        assertEquals(listOf("retry b", "cancel a"), calls)
    }

    @Test fun records_a_game() {
        var state by mutableStateOf(RecorderState(games = listOf(Game("a", "Mobile Legends"), Game("b", "Wild Rift"))))
        val icon = ImageBitmap(64, 64).also { Canvas(it).drawCircle(Offset(32f, 32f), 32f, Paint().apply { color = Color.Cyan }) }
        compose.show { RecordScreen(state, { icon }, { state = state.copy(options = it) }, { calls += "play ${it.id}" }, { calls += "start" }, { calls += "stop" }, {}) }
        shot("09")
        tap("60 s"); tap("1080p"); tap("60 fps"); tap("Record microphone")
        assertEquals(RecordOptions(60, 1080, 60, true), state.options)
        tap("Show Clip button")
        assertEquals(RecordOptions(60, 1080, 60, true, button = false), state.options)
        compose.onNodeWithText("Save clips from the recorder's notification.").assertIsDisplayed()
        compose.onAllNodesWithText("Play").onLast().performClick()
        tap("Start Recorder")
        state = state.copy(recording = Recording.On(state.games[0], 3), games = emptyList())
        shot("09-on")
        tap("15 s")
        assertEquals(60, state.options.seconds)
        tap("Stop Recorder")
        assertEquals(listOf("play b", "start", "stop"), calls)
    }

    @Test fun recording_works_without_an_account() {
        store.state.value = StoreState(Account.None())
        app()
        shot("start")
        tap("Record a Game")
        compose.onNodeWithText("Start Recorder").assertIsDisplayed()
        tapIcon("Back")
        store.state.value = StoreState(Account.None(), listOf(sampleClips[1].copy(onlyHere = true)))
        shot("only-here", 1)
        compose.onNodeWithText("Final Ring Wipe").performTouchInput { longClick() }
        tap("Delete")
        compose.onNodeWithText("It'll be removed from this phone. There's no other copy.").assertIsDisplayed()
        compose.onNodeWithText("Also delete from my PC").assertDoesNotExist()
    }

    @Config(qualifiers = "w731dp-h411dp-land-xxhdpi")
    @Test fun clip_button() {
        fun draw(name: String, view: View) = compose.runOnIdle {
            view.measure(View.MeasureSpec.makeMeasureSpec(2000, View.MeasureSpec.AT_MOST), View.MeasureSpec.makeMeasureSpec(1000, View.MeasureSpec.AT_MOST))
            view.layout(0, 0, view.measuredWidth, view.measuredHeight)
            val picture = android.graphics.Bitmap.createBitmap(view.width, view.height, android.graphics.Bitmap.Config.ARGB_8888)
            picture.eraseColor(0xFF4A7A5A.toInt())
            view.draw(android.graphics.Canvas(picture))
            val file = java.io.File(System.getProperty("shots")!!, "new/$name.png").apply { parentFile!!.mkdirs() }
            file.outputStream().use { picture.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
        }
        val activity = compose.activity
        draw("10-button", ClipButtonView(activity))
        draw("10-saving", ClipButtonView(activity).apply { saving = true })
        draw("10-hide", HideButtonView(activity))
        draw("10-hide-near", HideButtonView(activity).apply { near = true })
        draw("10-saved", ClipMessageView(activity).apply { say("Clip saved • 30 s", true) })
        draw("10-problem", ClipMessageView(activity).apply { say("There isn't enough room on this phone.", false) })
    }

    private val frame by lazy { android.graphics.Bitmap.createBitmap(160, 90, android.graphics.Bitmap.Config.ARGB_8888).apply {
        val paint = android.graphics.Paint().apply { shader = android.graphics.LinearGradient(0f, 0f, 160f, 90f, 0xFF7A5A40.toInt(), 0xFF20303A.toInt(), android.graphics.Shader.TileMode.CLAMP) }
        android.graphics.Canvas(this).drawPaint(paint)
    }.asImageBitmap() }

    @Test fun edits_a_video() {
        val clips = listOf(sampleClip(sampleDetails("a", "A", "VALORANT", seconds = 72.0)))
        val sketch = Editor(projectOf(clips[0], clips), clips, SamplePreview { this.frame }, { calls += "saved" }) { calls += "closed" }
        compose.show { EditorScreen(sketch.state, sketch) { Box(Modifier.fillMaxSize().background(Brush.linearGradient(listOf(Color(0xFF7A5A40), Color(0xFF20303A))))) } }
        compose.onNodeWithText("Undo").assertDoesNotExist()
        compose.onNodeWithContentDescription("Timeline").performTouchInput { click(Offset(width * 0.7f, centerY)) }
        tap("Split")
        assertEquals(2, sketch.state.parts.size)
        compose.onNodeWithContentDescription("Timeline").performTouchInput { click(Offset(width * 0.55f, centerY)) }
        shot("11")
        // The end of the first part, to the left.
        compose.onNodeWithContentDescription("End").performTouchInput { swipe(center, center - Offset(width * 5f, 0f)) }
        assertTrue(sketch.state.parts[0].endMs < sketch.state.parts[1].startMs)
        tapIcon("Undo")
        assertEquals(sketch.state.parts[1].startMs, sketch.state.parts[0].endMs)

        tap("Crop")
        tap("9:16")
        compose.onNodeWithContentDescription("What stays in view").performTouchInput { swipe(center, center + Offset(width * 0.1f, 0f)) }
        assertTrue(sketch.state.cropAt > 0.5f)
        shot("13")
        tap("Original")
        tap("Sound")
        tapIcon("Mute Microphone")
        compose.onNodeWithContentDescription("Volume of Game").performTouchInput { click(Offset(width * 0.79f, centerY)) }
        shot("14")
        assertEquals(0.8f, sketch.state.sounds[0].gain, 0.03f)
        assertTrue(sketch.state.sounds[1].muted)
        tap("Hide")
        tap("Add Area")
        val was = sketch.state.areas.single()
        compose.onNodeWithContentDescription("Hidden area").performTouchInput { swipe(center, center + Offset(width * 0.2f, -height * 0.2f)) }
        val moved = sketch.state.areas.single()
        assertTrue(moved.box.x > was.box.x && moved.box.y < was.box.y)
        assertEquals(was.box.w, moved.box.w)
        compose.onNodeWithContentDescription("Hidden from", substring = true).performTouchInput { swipe(Offset(2f, 12f), Offset(width * 0.33f, 12f)) }
        assertTrue(sketch.state.areas.single().fromMs > 10_000)
        shot("15")
        tapIcon("Close")
        tap("Discard")
        assertEquals(listOf("closed"), calls)
    }

    @Test fun areas_stay_in_the_picture() {
        val box = HiddenBox(0.7f, 0.1f, 0.2f, 0.2f)
        assertEquals(0.8f, box.dragged(0, 0, 0.5f, 0f).x, 1e-5f)
        assertEquals(0.3f, box.dragged(1, 1, 0.5f, 0f).w, 1e-5f)
        val small = box.dragged(-1, -1, 0.5f, -0.5f)
        assertEquals(0.05f, small.w, 1e-5f)
        assertEquals(0f, small.y, 1e-5f)
        assertEquals(0.3f, small.h, 1e-5f)
        assertEquals(listOf(0L, 30_000L, 60_000L), ticksFor(72_000))
        assertEquals(9 / 16f / (16 / 9f), cropSize(16 / 9f, CropTo.Tall).first, 1e-5f)
        assertEquals(1f to 9 / 16f, cropSize(9 / 16f, CropTo.Square))
    }

    @Test fun joins_clips() {
        store.state.value = store.state.value.copy(clips = sampleClips)
        var joined = emptyList<Clip>()
        compose.show {
            val state by store.state.collectAsState()
            JoinRoute(store, state, sampleClips.take(3), { joined = it }, {})
        }
        shot("12", 3)
        val row = compose.onNodeWithText("Ascent 1v4 Clutch")
        row.performTouchInput {
            down(center)
            advanceEventTime(800)
            repeat(12) { moveBy(Offset(0f, 12.dp.toPx())); advanceEventTime(16) }
        }
        shot("12-drag")
        row.performTouchInput { up() }
        tap("Continue")
        assertEquals(listOf("ring", "ascent", "baron"), joined.map { it.id })
        tapIcon("Leave out Final Ring Wipe")
        tap("Add Clips")
        shot("12-add")
        compose.onNodeWithText("Add").assertIsNotEnabled()
        compose.onAllNodesWithContentDescription("Baron Steal").onLast().performClick()
        tap("Add 1")
        tap("Continue")
        assertEquals(listOf("ascent", "baron", "baron"), joined.map { it.id })
    }

    @Test fun makes_a_montage() {
        val best = listOf(MomentIcon.Ace, MomentIcon.Multi(4), MomentIcon.Multi(3), null, MomentIcon.Steal)
        var state by mutableStateOf(MontageState(listOf("VALORANT"), listOf("ranked"), "VALORANT", picks = sampleClips.take(5).zip(best, ::MontagePick)))
        compose.show { MontageScreen(state, store::picture, { calls += "game $it" }, { calls += "album $it" }, { calls += "$it" }, { state = state.copy(seconds = it) }, { calls += "make" }, {}) }
        shot("16", 5)
        tap("This month"); tap("This week")
        tap("90 s")
        assertEquals(90, state.seconds)
        tap("Make Montage")
        assertEquals(listOf("Week", "make"), calls)
        state = state.copy(picks = emptyList())
        compose.onNodeWithText("Make Montage").assertIsNotEnabled()
    }

    @Test fun a_montage_opens_in_the_editor() {
        app()
        tapIcon("New")
        tap("Auto montage")
        tap("This month"); tap("Any time")
        tap("All Games"); compose.onAllNodesWithText("VALORANT").onLast().performClick()
        compose.onNodeWithText("2 clips").assertExists()
        shot("16-app")
        tap("Make Montage")
        compose.onNodeWithText("Edit clip").assertIsDisplayed()
        tapIcon("Back")
        // What was chosen is still there.
        compose.onNodeWithText("Any time").assertIsDisplayed()
        compose.onNodeWithText("2 clips").assertExists()
    }

    @Test fun stats_and_timeline_follow_the_chosen_game() {
        app()
        tapIcon("Stats")
        shot("17-app")
        compose.onNodeWithText("Final Ring Wipe").assertDoesNotExist()
        tap("Timeline")
        tap("All Games"); compose.onAllNodesWithText("Apex Legends").onLast().performClick()
        compose.onNodeWithText("Ascent 1v4 Clutch").assertDoesNotExist()
        tap("Final Ring Wipe")
        tapIcon("Back")
        // Back at the same tab, with the same game.
        compose.onNodeWithText("Final Ring Wipe").assertIsDisplayed()
        compose.onNodeWithText("Ascent 1v4 Clutch").assertDoesNotExist()
    }

    @Test fun shows_stats() {
        val from = LocalDate.of(2026, 11, 23)
        val state = StatsState(
            listOf("VALORANT"), clips = 24, multiKills = 11, bars = listOf(2, 4, 3, 6, 4, 5).mapIndexed { i, n -> StatsBar(from.plusWeeks(i.toLong()), n) },
            byGame = listOf("VALORANT" to 11, "Marvel Rivals" to 8, "League of Legends" to 1),
        )
        compose.show { StatsScreen(state, emptyList(), store::picture, {}, { calls += "$it" }, {}, {}) }
        shot("17")
        tap("Month")
        tap("Timeline")
        compose.onNodeWithText("No clips yet.").assertIsDisplayed()
        assertEquals(listOf("Month"), calls)
        assertEquals("Dec 28", sayDay(LocalDate.of(2026, 12, 28), LocalDate.of(2026, 12, 30)))
        assertEquals("Dec 28, 2025", sayDay(LocalDate.of(2025, 12, 28), LocalDate.of(2026, 12, 30)))
    }
}
