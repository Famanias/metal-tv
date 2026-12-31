package io.github.famanias.metaltv

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = PHONE)
class SettingsScreenTest {
    @get:Rule val compose = createComposeRule()

    private var connects = 0
    private val full = StoreState(
        Account.Connected("player@example.com"), sampleClips,
        space = DriveSpace(10_522_669_875, 15L shl 30),
        downloads = mapOf("ring" to Download.Done(600L shl 20), "ascent" to Download.Done(40L shl 20), "baron" to Download.Running(0.5f)),
    )

    private fun settings(state: StoreState): SampleStore {
        val store = SampleStore(state)
        compose.show {
            val now by store.state.collectAsState()
            SettingsScreen(store, now, { connects++ }, {})
        }
        return store
    }

    @Test fun disconnects_only_after_a_question() {
        val store = settings(full)
        compose.shot("settings")
        compose.onNodeWithText("9.8 GB of 15 GB used").assertIsDisplayed()
        compose.onNodeWithText("Disconnect").performClick()
        compose.shot("settings-disconnect")
        compose.onNodeWithText("Cancel").performClick()
        compose.onNodeWithText("Disconnect Google Drive?").assertDoesNotExist()
        assertEquals(emptyList<String>(), store.calls)
        compose.onNodeWithText("Disconnect").performClick()
        compose.onAllNodesWithText("Disconnect").onLast().performClick()
        assertEquals(listOf("disconnect"), store.calls)
    }

    @Test fun says_what_metal_tv_is() {
        val opened = mutableListOf<String>()
        compose.show {
            CompositionLocalProvider(LocalUriHandler provides object : UriHandler { override fun openUri(uri: String) { opened += uri } }) {
                SettingsScreen(SampleStore(full), full, {}, {})
            }
        }
        compose.onNodeWithText("Source code").performScrollTo().performClick()
        compose.onNodeWithText("Privacy policy").performScrollTo().performClick()
        compose.onNodeWithText("Version ", substring = true).assertExists()
        compose.shot("settings-about")
        assertEquals(listOf(SOURCE_CODE, PRIVACY_POLICY), opened)
    }

    @Test fun removes_downloads_only_after_a_question() {
        val store = settings(full)
        compose.onNodeWithText("2 clips • 640 MB", useUnmergedTree = true).performClick()
        assertEquals(emptyList<String>(), store.calls)
        compose.shot("settings-remove")
        compose.onNodeWithText("Remove").performClick()
        assertEquals(listOf("remove all"), store.calls)
        store.state.value = full.copy(downloads = emptyMap())
        compose.onNodeWithText("On this phone").assertHasNoClickAction()
    }

    @Test fun the_whole_row_is_the_switch() {
        val store = settings(full.copy(downloads = emptyMap(), space = DriveSpace(3L shl 30, null)))
        compose.onNodeWithText("Use only Wi-Fi").assertIsOn().performClick().assertIsOff()
        assertEquals(listOf("wifiOnly false"), store.calls)
        compose.onNodeWithText("3 GB used").assertIsDisplayed()
        compose.shot("settings-off")
    }

    @Test fun connects_again_when_expired() {
        settings(full.copy(account = Account.Expired("player@example.com"), space = null))
        compose.onNodeWithText("Sign in again").assertIsDisplayed()
        compose.shot("settings-expired")
        compose.onNodeWithText("Connect").performClick()
        assertEquals(1, connects)
    }

    @Test @Config(qualifiers = "w360dp-h640dp-xhdpi", fontScale = 1.5f)
    fun small_phone_with_large_text() {
        settings(full.copy(account = Account.Connected("a.player.with.a.long.address@example.com")))
        compose.shot("settings-large-text")
        compose.onNodeWithText("Disconnect").performClick()
        compose.shot("settings-large-text-disconnect")
    }

    @Test @Config(qualifiers = "w360dp-h640dp-xhdpi")
    fun small_phone() {
        settings(full.copy(account = Account.Connected("a.player.with.a.long.address@example.com")))
        compose.shot("settings-small")
    }
}
