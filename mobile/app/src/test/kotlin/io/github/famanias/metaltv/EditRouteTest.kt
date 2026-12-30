package io.github.famanias.metaltv

import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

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
        compose.waitForIdle()
        compose.onNodeWithText("Split").performClick()
        compose.waitForIdle()
        compose.shot("edit-route")
        again.emulateSavedInstanceStateRestore()
        compose.waitForIdle()
        assertTrue(preview.movies.isNotEmpty())
        compose.onNodeWithText("Save").performClick()
        compose.waitForIdle()
        assertTrue("${store.calls}", "cut ${clip.id}" in store.calls)
        assertTrue(closed)
    }
}
