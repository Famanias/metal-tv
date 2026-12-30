package io.github.famanias.metaltv

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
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
class StartScreenTest {
    @get:Rule val compose = createComposeRule()

    @Test fun connects() {
        var taps = 0
        compose.show { StartScreen(Account.None()) { taps++ } }
        compose.shot("start")
        compose.onNodeWithText("Connect Google Drive").performClick()
        assertEquals(1, taps)
    }

    @Test fun says_what_went_wrong() {
        compose.show { StartScreen(Account.None("There's no internet connection.")) {} }
        compose.onNodeWithText("There's no internet connection.").assertExists()
        compose.shot("start-problem")
    }

    @Test fun opens_the_privacy_policy() {
        val opened = mutableListOf<String>()
        val browser = object : UriHandler { override fun openUri(uri: String) { opened += uri } }
        compose.show { CompositionLocalProvider(LocalUriHandler provides browser) { StartScreen(Account.None()) {} } }
        compose.onNodeWithText("Privacy policy").performClick()
        assertEquals(listOf(PRIVACY_POLICY), opened)
    }

    @Test fun cannot_connect_twice() {
        compose.show { StartScreen(Account.Connecting) {} }
        compose.onNodeWithText("Connecting…").assertIsNotEnabled()
    }
}
