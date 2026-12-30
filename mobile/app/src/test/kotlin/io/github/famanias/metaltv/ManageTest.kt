package io.github.famanias.metaltv

import android.content.Context
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** From a tap to the file that the PC finds on Drive, with the PC off. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w411dp-h731dp-xxhdpi")
class ManageTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val drive = PretendDrive()
    private val store = DriveStore(ApplicationProvider.getApplicationContext<Context>(), drive.base) { _, _ -> drive.token }

    @After fun stop() = drive.stop()

    private fun tap(text: String) = compose.onNodeWithText(text).performClick()
    private fun changes() = drive.files.values.filter { it.kind == "change" }.map { metalJson.decodeFromString<Change>(it.bytes.decodeToString()) }.sortedBy { it.at }
    private fun sent(count: Int) = compose.waitUntil(10_000) { changes().size == count }

    @Test fun what_is_done_on_the_screens_reaches_drive() {
        drive.clip("a", "First")
        drive.clip("b", "Second")
        runBlocking { store.signIn(drive.token) }
        compose.show { MetalApp(store, setOf(Feature.Manage)) {} }
        compose.waitUntil(10_000) { !store.state.value.refreshing && store.state.value.clips.size == 2 }

        // Details and the star.
        tap("First")
        compose.onNodeWithContentDescription("More").performClick()
        tap("Edit details")
        compose.onNode(hasSetTextAction() and hasText("First")).performTextReplacement("Ace")
        tap("Save")
        sent(1)
        assertEquals(listOf("a") to "Ace", changes()[0].clips to changes()[0].title)
        compose.onNodeWithText("Your changes wait for your PC.").performScrollTo()
        compose.onNodeWithContentDescription("Add to favorites").performClick()
        sent(2)
        assertEquals(true, changes()[1].favorite)
        compose.onNodeWithContentDescription("Back").performClick()

        // An album.
        compose.onNodeWithText("Ace").performTouchInput { longClick() }
        tap("Album")
        tap("New album")
        compose.onNode(hasSetTextAction()).performTextInput("Best")
        tap("Create Album")
        sent(3)
        assertEquals(listOf("a") to listOf("Best"), changes()[2].clips to changes()[2].addTags)

        // Deleting, on the PC too.
        compose.onNodeWithText("Second").performTouchInput { longClick() }
        tap("Delete")
        tap("Also delete from my PC")
        compose.onAllNodesWithText("Delete").onLast().performClick()
        compose.waitUntil(10_000) { drive.trash.keys == setOf("video-b", "details-b", "picture-b") }
        assertEquals(listOf("b") to DeleteFrom.DriveAndPc, changes()[3].clips to changes()[3].delete)
        compose.onNodeWithText("Second").assertDoesNotExist()
        compose.onNodeWithText("Ace").assertExists()
    }
}
