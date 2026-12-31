package io.github.famanias.metaltv

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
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
class LibraryScreenTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val here = Account.Connected("player@example.com")
    private val opened = mutableListOf<String>()
    private var connects = 0

    private fun library(state: StoreState = StoreState(here, sampleClips)): SampleStore {
        val store = SampleStore(state)
        compose.show { Library(store) }
        return store
    }

    @Composable
    private fun Library(store: SampleStore) {
        val state by store.state.collectAsState()
        LibraryScreen(store, state, { connects++ }, { opened += it.id }, { opened += "settings" })
    }

    private val before = recentPictures.putCount()

    /** Pictures come from another thread. */
    private fun picturesShot(name: String, count: Int) {
        compose.waitUntil(10_000) { recentPictures.putCount() >= before + count }
        compose.shot(name)
    }

    private val longNames = listOf(
        sampleClip(sampleDetails("a", "The one where everybody fell off the map at the same time", "Counter-Strike 2 Community Servers", tags = listOf("Best of December", "wipe"), favorite = true)),
    ) + sampleClips

    @Test fun shows_the_clips_and_opens_one() {
        library(
            StoreState(here, sampleClips, downloads = mapOf("ring" to Download.Done(1), "baron" to Download.Running(0.4f), "ascent" to Download.Done(1))),
        )
        picturesShot("library", 3)
        compose.onNodeWithText("Final Ring Wipe").performClick()
        compose.onNodeWithContentDescription("Settings").performClick()
        assertEquals(listOf("ring", "settings"), opened)
        compose.onNode(hasScrollToIndexAction()).performScrollToIndex(5)
        compose.shot("library-end")
        // No label or duration is made up for a clip without details.
        compose.onNodeWithText("Rocket League", substring = true).assertIsDisplayed()
    }

    @Test fun searches_and_closes_the_search() {
        library()
        compose.onNodeWithContentDescription("Search").performClick()
        compose.onNode(hasSetTextAction()).assertIsFocused()
        compose.shot("search")
        compose.onNode(hasSetTextAction()).performTextInput("#ranked apex")
        compose.shot("search-found")
        compose.onNodeWithText("Final Ring Wipe").assertIsDisplayed()
        compose.onNodeWithText("Ascent 1v4 Clutch").assertDoesNotExist()
        compose.onNodeWithContentDescription("Clear search").performClick()
        compose.onNode(hasSetTextAction()).assertDoesNotExist()
        compose.onNodeWithText("Ascent 1v4 Clutch").assertIsDisplayed()

        compose.onNodeWithContentDescription("Search").performClick()
        compose.onNode(hasSetTextAction()).performTextInput("apex")
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.onNodeWithContentDescription("Metal TV").assertIsDisplayed()
        compose.onNodeWithText("Ascent 1v4 Clutch").assertIsDisplayed()
    }

    @Test fun filters_and_clears_them() {
        library()
        compose.onNodeWithText("All Games").performClick()
        compose.shot("filter-games")
        compose.onNodeWithText("League of Legends").performClick()
        compose.onNodeWithText("Baron Steal").assertIsDisplayed()
        compose.onNodeWithText("Final Ring Wipe").assertDoesNotExist()
        compose.shot("filter-chosen")
        compose.onNodeWithText("League of Legends").performClick()
        compose.onAllNodesWithText("League of Legends").onLast().assertIsSelected()
        compose.shot("filter-games-chosen")
        compose.onAllNodesWithText("League of Legends").onLast().performClick()
        compose.onNodeWithContentDescription("Only favorites").performClick()
        compose.onNodeWithText("No clips match").assertIsDisplayed()
        compose.shot("no-matches")
        compose.onNodeWithText("Clear Filters").performClick()
        compose.onNodeWithText("Ascent 1v4 Clutch").assertIsDisplayed()
        compose.onNodeWithText("All Games").assertIsDisplayed()
    }

    @Test fun small_filters_have_room_for_a_finger() {
        library()
        // Six dp above the star: 48 dp in all.
        compose.onNodeWithContentDescription("Only favorites").performTouchInput { click(Offset(centerX, -5.dp.toPx())) }
        compose.onNodeWithText("Final Ring Wipe").assertDoesNotExist()
    }

    @Test fun a_filter_starts_at_the_top_and_new_clips_show() {
        val store = library()
        compose.onNode(hasScrollToIndexAction()).performScrollToIndex(4)
        compose.onNodeWithText("All Games").performClick()
        compose.onAllNodesWithText("VALORANT").onLast().performClick()
        compose.onNodeWithText("Ascent 1v4 Clutch").assertIsDisplayed()
        store.state.value = store.state.value.copy(clips = listOf(sampleClip(sampleDetails("n", "Brand New", "VALORANT"))) + sampleClips)
        compose.onNodeWithText("Brand New").assertIsDisplayed()
    }

    @Test fun search_filters_and_place_survive() {
        val restore = StateRestorationTester(compose)
        val store = SampleStore()
        restore.setContent { MetalTheme { Library(store) } }
        compose.onNodeWithContentDescription("Only favorites").performClick()
        compose.onNodeWithContentDescription("Search").performClick()
        compose.onNode(hasSetTextAction()).performTextInput("asc")
        restore.emulateSavedInstanceStateRestore()
        compose.onNodeWithText("asc").assertExists()
        compose.onNodeWithText("Ascent 1v4 Clutch").assertIsDisplayed()
        compose.onNodeWithContentDescription("Clear search").performClick()
        compose.onNodeWithContentDescription("Only favorites").performClick()
        compose.onNode(hasScrollToIndexAction()).performScrollToIndex(5)
        restore.emulateSavedInstanceStateRestore()
        compose.onNodeWithText("Rocket League", substring = true).assertIsDisplayed()
    }

    @Test fun pulls_to_refresh() {
        val store = library()
        compose.onNode(hasScrollToIndexAction()).performTouchInput { swipeDown() }
        compose.waitForIdle()
        assertEquals(listOf("refresh by hand"), store.calls)
    }

    @Test fun keeps_the_clips_without_internet() {
        library(StoreState(here, sampleClips, problem = "There's no internet connection."))
        compose.onNodeWithText("There's no internet connection.").assertIsDisplayed()
        compose.onNodeWithText("Ascent 1v4 Clutch").assertIsDisplayed()
        compose.shot("offline")
    }

    @Test fun connects_again_when_expired() {
        library(StoreState(Account.Expired("player@example.com"), sampleClips))
        compose.shot("expired")
        compose.onNodeWithText("Connect").performClick()
        assertEquals(1, connects)
    }

    @Test fun an_empty_library_says_which_account_it_is() {
        val store = library(StoreState(here, refreshing = true))
        compose.onNodeWithText("Loading your clips…").assertIsDisplayed()
        compose.shot("loading")
        store.state.value = StoreState(here)
        compose.onNodeWithText("player@example.com", substring = true).assertIsDisplayed()
        compose.shot("empty")
        store.state.value = StoreState(here, problem = "There's no internet connection.")
        compose.shot("empty-offline")
        compose.onNodeWithText("Try Again").performClick()
        assertEquals(listOf("refresh by hand"), store.calls)
        store.state.value = StoreState(Account.Expired("player@example.com"))
        compose.shot("empty-expired")
    }

    @Test @Config(qualifiers = "w360dp-h640dp-xhdpi")
    fun small_phone() {
        library(StoreState(Account.Expired("player@example.com"), longNames))
        compose.shot("small")
        compose.onNodeWithText("All Games").performClick()
        compose.onNodeWithText("Counter-Strike 2 Community Servers").performClick()
        compose.onNodeWithText("All Albums").performClick()
        compose.onNodeWithText("Best of December").performClick()
        compose.shot("small-chosen")
    }

    @Test @Config(qualifiers = "w360dp-h640dp-xhdpi", fontScale = 1.5f)
    fun small_phone_with_large_text() {
        library(StoreState(here, longNames, downloads = mapOf("a" to Download.Done(1)), problem = "There's no internet connection."))
        compose.shot("large-text")
        compose.onNodeWithContentDescription("Search").performClick()
        compose.shot("large-text-search")
    }

    @Test @Config(qualifiers = "w891dp-h411dp-land-xhdpi")
    fun on_its_side() {
        library(StoreState(here, sampleClips, downloads = mapOf("baron" to Download.Running(0.4f))))
        compose.onNodeWithContentDescription("Downloading", useUnmergedTree = true).assertIsDisplayed()
        picturesShot("side", 2)
    }

    @Test fun never_keeps_an_old_picture() {
        val file = File.createTempFile("picture", ".png")
        fun paint(color: Int, at: Long) {
            val picture = Bitmap.createBitmap(64, 36, Bitmap.Config.ARGB_8888).apply { eraseColor(color) }
            file.outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
            file.setLastModified(at)
        }
        fun middle(): Int {
            val view = (compose.onNode(isRoot()).fetchSemanticsNode().root as ViewRootForTest).view
            val picture = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
            view.draw(Canvas(picture))
            return picture.getPixel(100, 100)
        }
        paint(Color.RED, 1_000_000)
        var shown by mutableStateOf<File?>(file)
        var round by mutableStateOf(0)
        compose.show { round.let { ClipPicture(shown, 64, Modifier.size((200 + it).dp, 120.dp)) } }
        compose.waitUntil(10_000) { middle() == Color.RED }
        shown = null
        compose.waitForIdle()
        assertNotEquals(Color.RED, middle())
        shown = file
        compose.waitForIdle()
        assertEquals(Color.RED, middle())
        paint(Color.BLUE, 2_000_000)
        round++
        compose.waitForIdle()
        assertTrue(middle() != Color.RED)
        compose.waitUntil(10_000) { middle() == Color.BLUE }
    }
}
