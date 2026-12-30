package io.github.famanias.metaltv

import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = PHONE)
class EditRouteTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val store = SampleStore()
    private val clip = sampleClips[0]
    private val other = sampleClips[2]
    private val facts = VideoFacts(1920, 1080, 120_000, 1)
    private val preview = SamplePreview()
    private var closed by mutableStateOf(false)
    private val tools = EditTools({ _, _ -> facts }) { preview }

    /** The clip is looked at in the background first. */
    private fun waitForEditor() = compose.waitUntil(5_000) { compose.onAllNodesWithText("Save").fetchSemanticsNodes().isNotEmpty() }

    private fun here(vararg clips: Clip) = clips.forEach { store.state.value = store.state.value.copy(downloads = store.state.value.downloads + (it.id to Download.Done(1))) }

    @Test fun gathers_what_it_needs_and_checks_the_room_first() = runBlocking {
        fun ask(free: Long, vararg ids: String) = runBlocking { gather(store, ids.toList(), { facts }, { free }, {}) { all -> newVideo(ids.flatMap { id -> cutsOf(all.first { it.id == id }) }, all) } }
        val full = assertThrows(CannotMake::class.java) { ask(1000, clip.id) }
        assertTrue(full.message!!, "enough room" in full.message!!)
        assertTrue("nothing was downloaded: ${store.calls}", store.calls.none { "download" in it })
        here(clip, other)
        val all = ask(1000, clip.id, other.id)
        assertEquals(setOf(clip.id, other.id), all.sources.keys)
        // Hidden on the PC since the phone last looked.
        val box = HiddenBox(0.1f, 0.1f, 0.2f, 0.2f)
        store.now = { it.copy(details = it.details!!.copy(edit = sampleEdit(blur = listOf(box)))) }
        assertEquals(listOf(box), ask(1000, clip.id).sources.getValue(clip.id).hidden)
        store.now = null
        assertEquals("without internet too", 1, ask(1000, clip.id).sources.size)
        val gone = assertThrows(CannotMake::class.java) { ask(1000, "gone") }
        assertTrue(gone.message!!, "Google Drive" in gone.message!!)
    }

    @Test fun an_edit_outlives_the_app_and_is_saved_with_the_clip() {
        here(clip)
        val again = StateRestorationTester(compose)
        again.setContent { MetalTheme { Box(Modifier.background(Metal.Canvas)) { if (!closed) EditRoute(store, clip, { closed = true }, tools) } } }
        waitForEditor()
        compose.onNodeWithText("Split").performClick()
        compose.waitForIdle()
        compose.shot("edit-route")
        again.emulateSavedInstanceStateRestore()
        waitForEditor()
        assertTrue(preview.movies.isNotEmpty())
        compose.onNodeWithText("Save").performClick()
        compose.waitForIdle()
        assertTrue("${store.calls}", "cut ${clip.id}" in store.calls)
        assertTrue(closed)
    }

    /** As [PhoneClipStore] does: it writes the edit first, and the screens hear of it later. */
    private class LateStore(private val real: SampleStore) : ClipStore by real {
        var waiting: (() -> Unit)? = null
        override fun saveEdit(clip: Clip, edit: Edit) { waiting = { real.saveEdit(clip, edit.copy(trim = listOf(10.0, 70.0))) } }
    }

    @Test fun after_saving_the_clip_plays_as_it_is_now_with_one_player() {
        here(clip)
        val late = LateStore(store)
        val players = mutableListOf<SamplePlayer>()
        var editing by mutableStateOf(false)
        var said by mutableStateOf<Said?>(null)
        compose.setContent {
            val state by store.state.collectAsState()
            val now = state.clips.first { it.id == clip.id }
            MetalTheme {
                Box(Modifier.fillMaxSize().background(Metal.Canvas)) {
                    if (editing) EditRoute(late, now, { editing = false }, tools) { said = Said("Edit saved"); editing = false }
                    else ClipScreen(store, state, now, {}, newPlayer = { SamplePlayer().also(players::add) })
                    said?.let { SaidBar(it, Modifier.align(Alignment.BottomCenter)) { said = null } }
                }
            }
        }
        compose.waitForIdle()
        editing = true
        waitForEditor()
        assertTrue(players.single().released)
        compose.onNodeWithText("Crop").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("9:16").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Save").performClick()
        compose.waitForIdle()
        // Nothing plays or claims to be saved before it is.
        compose.onNodeWithText("Saving…").assertExists()
        compose.onNodeWithText("Edit saved").assertDoesNotExist()
        assertEquals(1, players.size)
        late.waiting!!()
        compose.mainClock.autoAdvance = false
        compose.waitUntil { compose.mainClock.advanceTimeByFrame(); compose.onAllNodesWithText("Edit saved").fetchSemanticsNodes().isNotEmpty() }
        compose.mainClock.advanceTimeBy(500)
        compose.shot("edit-saved")
        assertEquals(2, players.size)
        assertFalse(players[1].released)
        assertTrue(players[1].playWhenReady)
        assertEquals(listOf(10_000L), players[1].loaded.map { it.first.clippingConfiguration.startPositionMs })
        compose.mainClock.advanceTimeBy(4_000)
        compose.onNodeWithText("Edit saved").assertDoesNotExist()
    }

    @Test fun says_so_when_an_edit_could_not_be_saved() {
        here(clip)
        compose.setContent { MetalTheme { Box(Modifier.background(Metal.Canvas)) { if (!closed) EditRoute(LateStore(store), clip, { closed = true }, tools) } } }
        waitForEditor()
        compose.onNodeWithText("Crop").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("9:16").performClick()
        compose.onNodeWithText("Save").performClick()
        compose.waitForIdle()
        org.robolectric.shadows.ShadowLooper.idleMainLooper(6, java.util.concurrent.TimeUnit.SECONDS)
        compose.mainClock.advanceTimeBy(6_000)
        compose.waitForIdle()
        compose.onNodeWithText("The edit couldn't be saved. Check that there's enough room on this phone.").assertExists()
        compose.onNodeWithText("Save").assertExists()
        assertFalse(closed)
    }

    @Test fun another_clip_is_added_and_saved_with_the_clip() {
        here(clip, other)
        compose.setContent { MetalTheme { Box(Modifier.fillMaxSize().background(Metal.Canvas)) { if (!closed) EditRoute(store, clip, { closed = true }, tools) } } }
        waitForEditor()
        compose.shot("editor-add-clip")
        compose.onNodeWithText("Add Clip").performClick()
        compose.waitForIdle()
        compose.onNodeWithContentDescription(clip.heading).assertDoesNotExist()
        compose.onNodeWithContentDescription(other.heading).performClick()
        compose.onNodeWithText("Add 1").performClick()
        compose.waitUntil(5_000) { compose.onAllNodesWithText("Move Left").fetchSemanticsNodes().isNotEmpty() }
        compose.waitForIdle()
        assertEquals(setOf(other.id), preview.added - clip.id)
        assertEquals(listOf(clip.id, other.id), preview.movies.last().pieces.map { it.video })
        compose.shot("editor-added-clip")
        compose.onNodeWithText("Save").performClick()
        compose.waitForIdle()
        assertEquals(listOf(clip.id, other.id), store.state.value.clips.first { it.id == clip.id }.details!!.edit!!.parts.map { it.clip })
        assertTrue(closed)
    }

    @Test fun says_why_a_clip_cannot_be_added() {
        here(clip)
        compose.setContent { MetalTheme { Box(Modifier.fillMaxSize().background(Metal.Canvas)) { EditRoute(store, clip, { closed = true }, EditTools({ _, file -> facts.takeIf { clip.id in file.name } }) { preview }) } } }
        waitForEditor()
        here(other)
        compose.onNodeWithText("Add Clip").performClick()
        compose.waitForIdle()
        compose.onNodeWithContentDescription(other.heading).performClick()
        compose.onNodeWithText("Add 1").performClick()
        compose.waitUntil(5_000) { compose.onAllNodesWithText("This phone can't read the video.").fetchSemanticsNodes().isNotEmpty() }
        assertEquals("the edit is as it was", 1, preview.movies.size)
    }
}
