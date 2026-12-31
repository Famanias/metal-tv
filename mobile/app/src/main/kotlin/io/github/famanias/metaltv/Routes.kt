package io.github.famanias.metaltv

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import java.time.LocalDate

// Between the screens and what's behind them.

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
fun JoinRoute(store: ClipStore, state: StoreState, clips: List<Clip>, onEdit: (List<Clip>) -> Unit, onClose: () -> Unit) {
    var made by remember { mutableIntStateOf(clips.size) }
    var adding by remember { mutableStateOf(false) }
    fun item(i: Int, clip: Clip) = JoinItem("$i ${clip.id}", clip, cutsOf(clip).sumOf { it.endMs - it.startMs })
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
fun MontageRoute(store: ClipStore, state: StoreState, onEdit: (List<Cut>) -> Unit, onBack: () -> Unit) {
    var game by rememberSaveable { mutableStateOf<String?>(null) }
    var album by rememberSaveable { mutableStateOf<String?>(null) }
    var period by rememberSaveable { mutableStateOf(Period.Month) }
    var seconds by rememberSaveable { mutableIntStateOf(60) }
    val games = remember(state.clips) { gamesOf(state.clips) }
    val albums = remember(state.clips) { albumsOf(state.clips) }
    val chosen = Filters(game = game, album = album).known(games, albums)
    val montage = remember(state.clips, chosen, period, seconds, LocalDate.now()) { montageOf(state.clips, chosen.game, chosen.album, period, seconds) }
    MontageScreen(
        MontageState(games, albums, chosen.game, chosen.album, period, seconds, montage.clips.map { it.pick }),
        store::picture, { game = it }, { album = it }, { period = it }, { seconds = it }, { onEdit(montage.cuts) }, onBack,
    )
}

@Composable
fun StatsRoute(store: ClipStore, state: StoreState, onOpen: (Clip) -> Unit, onBack: () -> Unit) {
    var chosen by rememberSaveable { mutableStateOf<String?>(null) }
    var by by rememberSaveable { mutableStateOf(StatsBy.Week) }
    val game = Filters(game = chosen).known(remember(state.clips) { gamesOf(state.clips) }, emptyList()).game
    StatsScreen(
        remember(state.clips, game, by, LocalDate.now()) { statsOf(state.clips, game, by) },
        remember(state.clips, game) { filterClips(state.clips, Filters(game = game)) },
        store::picture, { chosen = it }, { by = it }, onOpen, onBack,
    )
}
