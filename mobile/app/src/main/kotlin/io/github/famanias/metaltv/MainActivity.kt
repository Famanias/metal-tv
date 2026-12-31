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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle

class App : Application() {
    // Lazy, because the recorder's process has an App too, and needs none of this.
    val drive by lazy { DriveStore(this) }
    private val clips by lazy { PhoneClipStore(this, drive) }
    val store: ClipStore get() = clips
    val recorder by lazy { PhoneRecorder(this, clips::reload) }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        // While the user plays, the game needs the memory more.
        if (level >= TRIM_MEMORY_UI_HIDDEN) recentPictures.evictAll()
    }
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // White icons in the bars, whatever the phone's own theme is.
        enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
        val store = (application as App).store
        setContent { MetalTheme { MetalApp(store, onConnect = { store.connect(this) }) } }
    }

    // Also without the recorder's screen: a new clip belongs in the library at once.
    override fun onStart() {
        super.onStart()
        (application as App).recorder.listen()
    }

    override fun onStop() {
        (application as App).recorder.unlisten()
        super.onStop()
    }
}

/** Every screen fills the display and keeps its own distance from the system bars. */
@Composable
fun MetalApp(store: ClipStore, features: Set<Feature> = Feature.here, onConnect: () -> Unit) {
    val state by store.state.collectAsStateWithLifecycle()
    LifecycleResumeEffect(store) {
        store.refresh()
        onPauseOrDispose { }
    }
    val places = rememberPlaces()
    val kept = rememberSaveableStateHolder()
    val pickVideos = rememberVideoPicker { places.go(Place.Import(it)) }
    var said by remember { mutableStateOf<Said?>(null) }
    fun find(ids: List<String>) = ids.mapNotNull { id -> state.clips.find { it.id == id } }

    Box(Modifier.fillMaxSize().background(Metal.Canvas)) {
        val signedOut = state.account is Account.None || state.account is Account.Connecting
        val place = places.top
        val back = { places.back() }
        when {
            state.account is Account.Loading -> {}
            place == Place.Record && Feature.Record in features -> {
                BackHandler(onBack = back)
                RecordRoute(back)
            }
            // Clips recorded on this phone don't need Drive.
            signedOut && state.clips.isEmpty() ->
                StartScreen(state.account, { places.go(Place.Record) }.takeIf { Feature.Record in features }, onConnect)
            place != null -> {
                BackHandler(onBack = back)
                val clip = when (place) {
                    is Place.Watch -> state.clips.find { it.id == place.clip }
                    is Place.Details -> state.clips.find { it.id == place.clip }
                    is Place.Edit -> state.clips.find { it.id == place.clip }
                    else -> null
                }
                when (place) {
                    Place.Settings -> SettingsScreen(store, state, onConnect, back)
                    is Place.Watch -> if (clip != null) kept.SaveableStateProvider("watch ${clip.id}") { ClipScreen(
                            store, state, clip, back,
                            ClipActions(
                                onDetails = if (Feature.Manage in features) ({ places.go(Place.Details(clip.id)) }) else null,
                                onAlbum = if (Feature.Manage in features) ({ places.go(it) }) else null,
                                onEdit = if (Feature.Edit in features) ({ places.go(Place.Edit(clip.id)) }) else null,
                                share = if (Feature.Export in features) ({ close -> ShareRoute(store, ShareWhat.Saved(clip), close) }) else null,
                            ),
                        ) }
                    is Place.Details -> if (clip != null) DetailsRoute(store, state, clip, back)
                    is Place.Album -> AlbumRoute(store, state, place, back)
                    is Place.Import -> ImportRoute(store, state, place.videos, back)
                    Place.Record -> {}
                    is Place.Edit -> if (clip != null) EditRoute(store, clip, back, onSaved = { said = Said("Edit saved"); back() })
                    is Place.NewVideo -> NewVideoRoute(store, place.cuts, back)
                    is Place.Join -> JoinRoute(store, state, find(place.clips), { places.go(Place.NewVideo(it.flatMap(::cutsOf))) }, back)
                    // Both keep what's chosen while something else is open over them.
                    Place.Montage -> kept.SaveableStateProvider("montage") { MontageRoute(store, state, { places.go(Place.NewVideo(it)) }, back) }
                    Place.Stats -> kept.SaveableStateProvider("stats") { StatsRoute(store, state, { places.go(Place.Watch(it.id)) }, back) }
                }
                // Deleted meanwhile, here or on the PC.
                if (clip == null && (place is Place.Watch || place is Place.Details || place is Place.Edit)) LaunchedEffect(place) { places.back() }
            }
            // Keeps the place in the list, the search and the filters.
            else -> kept.SaveableStateProvider("library") {
                fun go(feature: Feature, to: Place): (() -> Unit)? = if (feature in features) ({ places.go(to) }) else null
                LibraryScreen(
                    store, state, onConnect, { places.go(Place.Watch(it.id)) }, { places.go(Place.Settings) },
                    LibraryActions(
                        onStats = go(Feature.Stats, Place.Stats),
                        onRecord = go(Feature.Record, Place.Record),
                        onImport = if (Feature.Import in features) pickVideos else null,
                        onCancelUpload = { store.cancelUpload(it.id) },
                        onRetryUpload = { store.retryUpload(it.id) },
                        onJoin = if (Feature.Join in features) ({ clips -> places.go(Place.Join(clips.map { it.id })) }) else null,
                        onMontage = go(Feature.Montage, Place.Montage),
                        onAlbum = if (Feature.Manage in features) ({ places.go(it) }) else null,
                    ),
                )
            }
        }
        said?.let { SaidBar(it, Modifier.align(Alignment.BottomCenter)) { said = null } }
    }
}
