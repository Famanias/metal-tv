package io.github.famanias.metaltv

import android.app.Application
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle

class App : Application() {
    val store: ClipStore by lazy { DriveStore(this) }
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // White icons in the bars, whatever the phone's own theme is.
        enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
        val store = (application as App).store
        setContent { MetalTheme { MetalApp(store, onConnect = { store.connect(this) }) } }
    }
}

/** Every screen fills the display and keeps its own distance from the system bars. */
@Composable
fun MetalApp(store: ClipStore, onConnect: () -> Unit) {
    val state by store.state.collectAsStateWithLifecycle()
    LifecycleResumeEffect(store) {
        store.refresh()
        onPauseOrDispose { }
    }
    var openClip by rememberSaveable { mutableStateOf<String?>(null) }
    var inSettings by rememberSaveable { mutableStateOf(false) }
    val library = rememberSaveableStateHolder()

    Box(Modifier.fillMaxSize().background(Metal.Canvas)) {
        val clip = state.clips.find { it.id == openClip }
        when {
            state.account is Account.Loading -> {}
            state.account is Account.None || state.account is Account.Connecting -> StartScreen(state.account, onConnect)
            clip != null -> {
                BackHandler { openClip = null }
                ClipScreen(store, state, clip, onBack = { openClip = null })
            }
            inSettings -> {
                BackHandler { inSettings = false }
                SettingsScreen(store, state, onConnect, onBack = { inSettings = false })
            }
            // Keeps the place in the list, the search and the filters.
            else -> library.SaveableStateProvider("library") {
                LibraryScreen(store, state, onConnect, onOpen = { openClip = it.id }, onSettings = { inSettings = true })
            }
        }
    }
}
