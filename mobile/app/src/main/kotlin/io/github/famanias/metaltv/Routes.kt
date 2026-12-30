package io.github.famanias.metaltv

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue

// Between the screens and what's behind them. Where the logic isn't built yet, a screen only keeps
// what's chosen on it, and its Feature isn't ready.

@Composable
fun DetailsRoute(store: ClipStore, state: StoreState, clip: Clip, onBack: () -> Unit) =
    DetailsScreen(clip, store.picture(clip), albumsOf(state.clips), onBack) { title, tags, note, favorite ->
        store.edit(clip, title, tags, note, favorite)
        onBack()
    }

/** Saving a changed album adds, removes and renames, in this order, so that it never loses its last clip in between. */
@Composable
fun AlbumRoute(store: ClipStore, state: StoreState, place: Place.Album, onBack: () -> Unit) {
    val clips = state.clips.filter { it.details != null }
    val before = remember { filterClips(clips, Filters(album = place.name ?: "")).map { it.id }.toSet() + place.clips }
    AlbumScreen(place.name, before, clips, store::picture, albumsOf(state.clips) - setOfNotNull(place.name), onBack) { name, picked ->
        val old = place.name ?: name
        val inside = if (place.name == null) emptySet() else before
        clips.filter { it.id in picked - inside }.takeIf { it.isNotEmpty() }?.let { store.addToAlbum(it, old) }
        clips.filter { it.id in inside - picked }.takeIf { it.isNotEmpty() }?.let { store.removeFromAlbum(it, old) }
        if (old != name) store.renameAlbum(old, name)
        onBack()
    }
}

@Composable
fun ImportRoute(state: StoreState, onBack: () -> Unit) =
    ImportScreen(emptyList(), gamesOf(state.clips), albumsOf(state.clips), {}, {}, onBack, onBack)

@Composable
fun ShareRoute(store: ClipStore, clip: Clip, onClose: () -> Unit) {
    var state by remember { mutableStateOf(ShareState()) }
    ShareSheet(state, { state = state.copy(quality = it) }, {}, {}, {}, {}, onClose)
}

@Composable
fun RecordRoute(onBack: () -> Unit) {
    var state by remember { mutableStateOf(RecorderState()) }
    RecordScreen(state, { null }, { state = state.copy(options = it) }, {}, {}, {}, onBack)
}

@Composable
fun EditRoute(clips: List<Clip>, onBack: () -> Unit) {
    val editing = remember { SketchEditor(clips, onBack) }
    EditorScreen(editing.state, editing) {}
}

@Composable
fun JoinRoute(store: ClipStore, state: StoreState, clips: List<Clip>, onEdit: (List<Clip>) -> Unit, onClose: () -> Unit) {
    var made by remember { mutableIntStateOf(clips.size) }
    var adding by remember { mutableStateOf(false) }
    fun item(i: Int, clip: Clip) = JoinItem("$i ${clip.id}", clip, ((clip.details?.durationSecs ?: 0.0) * 1000).toLong())
    var items by remember { mutableStateOf(clips.mapIndexed(::item)) }
    JoinScreen(
        items, store::picture,
        { from, to -> items = items.toMutableList().apply { add(to, removeAt(from)) } },
        { id -> items = items.filterNot { it.id == id } },
        { adding = true }, { onEdit(items.map { it.clip }) }, onClose,
    )
    if (adding) PickSheet(state.clips.filter { it.details != null }, store::picture, { more -> items = items + more.map { item(made++, it) } }) { adding = false }
}

@Composable
fun MontageRoute(store: ClipStore, state: StoreState, onBack: () -> Unit) {
    var shown by remember { mutableStateOf(MontageState(gamesOf(state.clips), albumsOf(state.clips))) }
    MontageScreen(
        shown, store::picture, { shown = shown.copy(game = it) }, { shown = shown.copy(album = it) }, { shown = shown.copy(period = it) },
        { shown = shown.copy(seconds = it) }, {}, onBack,
    )
}

@Composable
fun StatsRoute(store: ClipStore, state: StoreState, onOpen: (Clip) -> Unit, onBack: () -> Unit) {
    var shown by remember { mutableStateOf(StatsState(gamesOf(state.clips))) }
    StatsScreen(
        shown, filterClips(state.clips, Filters(game = shown.game)), store::picture,
        { shown = shown.copy(game = it) }, { shown = shown.copy(by = it) }, onOpen, onBack,
    )
}
