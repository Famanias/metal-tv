package io.github.famanias.metaltv

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.add
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.LifecycleResumeEffect
import java.io.File
import java.time.ZonedDateTime

/** Between two cards. */
private val Gap = 19.dp

/** One column on a phone, more on its side or on a tablet. */
private val NarrowestCard = 270.dp

private val FiltersSaver = listSaver<Filters, Any?>(
    save = { listOf(it.query, it.game, it.album, it.favorites) },
    restore = { Filters(it[0] as String, it[1] as String?, it[2] as String?, it[3] as Boolean) },
)

/** What else can be done from the library. What's null isn't shown. */
class LibraryActions(
    val onStats: (() -> Unit)? = null,
    val onRecord: (() -> Unit)? = null,
    val onImport: (() -> Unit)? = null,
    /** With the clips that were picked, in that order. */
    val onJoin: ((List<Clip>) -> Unit)? = null,
    val onMontage: (() -> Unit)? = null,
    /** Opens an album to make or change. Its clips can be picked, favorited and deleted then too. */
    val onAlbum: ((Place.Album) -> Unit)? = null,
    val onCancelUpload: (Upload) -> Unit = {},
    val onRetryUpload: (Upload) -> Unit = {},
) {
    val canAdd get() = onRecord != null || onImport != null || onJoin != null || onMontage != null
    val canSelect get() = onAlbum != null || onJoin != null
}

@Composable
fun LibraryScreen(
    store: ClipStore, state: StoreState, onConnect: () -> Unit, onOpen: (Clip) -> Unit, onSettings: () -> Unit,
    actions: LibraryActions = LibraryActions(),
) {
    var saved by rememberSaveable(stateSaver = FiltersSaver) { mutableStateOf(Filters()) }
    var searching by rememberSaveable { mutableStateOf(false) }
    // Not saved: coming back from a clip shouldn't bring up the keyboard.
    var typing by remember { mutableStateOf(false) }
    val grid = rememberLazyGridState()
    // "Today" is another day when the app was in the background overnight.
    var now by remember { mutableStateOf(ZonedDateTime.now()) }
    LifecycleResumeEffect(Unit) {
        now = ZonedDateTime.now()
        onPauseOrDispose { }
    }

    val games = remember(state.clips) { gamesOf(state.clips) }
    val albums = remember(state.clips) { albumsOf(state.clips) }
    val filters = saved.known(games, albums)
    val shown = remember(state.clips, filters) { filterClips(state.clips, filters) }
    // The list stays at the clip that was on top. If that was the very first one, show what's new above it.
    // Not a LaunchedEffect: it has to be before the list is laid out again.
    DisposableEffect(shown.firstOrNull()?.videoId) {
        if (grid.firstVisibleItemIndex == 0 && grid.firstVisibleItemScrollOffset == 0) grid.requestScrollToItem(0)
        onDispose { }
    }
    fun filter(to: Filters) {
        saved = to
        grid.requestScrollToItem(0)
    }
    fun closeSearch() {
        searching = false
        filter(filters.copy(query = ""))
    }

    var picked by rememberSaveable { mutableStateOf(emptyList<String>()) }
    // In the order they were picked, without what was deleted meanwhile.
    val selected = remember(shown, picked) { picked.mapNotNull { id -> shown.find { it.id == id } } }
    val selecting = selected.isNotEmpty()
    var adding by rememberSaveable { mutableStateOf(false) }

    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))) {
        val anyClips = state.clips.isNotEmpty()
        if (selecting) {
            BackHandler { picked = emptyList() }
            SelectionHeader(selected.size, onClose = { picked = emptyList() }, onAll = { picked = shown.map { it.id } })
        } else if (searching && anyClips) {
            BackHandler { closeSearch() }
            SearchHeader(filters.query, typing, onType = { filter(filters.copy(query = it)) }, onClose = { closeSearch() })
        } else {
            Header("METAL TV", start = { Image(painterResource(R.drawable.logo), null, Modifier.size(28.dp)) }) {
                if (anyClips) IconTap(R.drawable.ic_search, "Search") {
                    typing = true
                    searching = true
                }
                actions.onStats?.takeIf { anyClips }?.let { IconTap(R.drawable.ic_stats, "Stats", onTap = it) }
                if (actions.canAdd) IconTap(R.drawable.ic_plus, "New", Metal.Amber) { adding = true }
                IconTap(R.drawable.ic_settings, "Settings", onTap = onSettings)
            }
        }
        if (anyClips && !selecting) {
            FilterRow(filters, games, albums, actions.onAlbum) { filter(it) }
            Notice(state, onConnect)
        }
        PullToRefreshBox(state.refreshing && anyClips, { store.refresh(byHand = true) }, Modifier.weight(1f).fillMaxWidth()) {
            when {
                !anyClips && state.uploads.isEmpty() -> NoClips(state, onConnect, { store.refresh(byHand = true) })
                shown.isEmpty() && anyClips -> Message("No clips match", "Try a different search or filter.") {
                    MetalButton("Clear Filters") {
                        searching = false
                        filter(Filters())
                    }
                }
                else -> BoxWithConstraints(Modifier.fillMaxSize()) {
                    val room = maxWidth - Metal.Margin * 2 + Gap
                    val columns = (room / (NarrowestCard + Gap)).toInt().coerceAtLeast(1)
                    val width = with(LocalDensity.current) { (room / columns - Gap).roundToPx() }.coerceAtLeast(1)
                    LazyVerticalGrid(
                        GridCells.Fixed(columns),
                        Modifier.fillMaxSize(),
                        grid,
                        WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)
                            .add(WindowInsets(Metal.Margin, 10.dp, Metal.Margin, Gap)).asPaddingValues(),
                        verticalArrangement = Arrangement.spacedBy(Gap),
                        horizontalArrangement = Arrangement.spacedBy(Gap),
                    ) {
                        if (!selecting) items(state.uploads, key = { "upload ${it.id}" }, span = { GridItemSpan(maxLineSpan) }) {
                            UploadRow(it, actions)
                        }
                        items(shown, key = { it.videoId }) { clip ->
                            val on = clip.id in picked
                            fun toggle() { picked = if (on) picked - clip.id else picked + clip.id }
                            ClipCard(
                                clip, store.picture(clip), state.downloads[clip.id], width, now, on.takeIf { selecting },
                                onHold = if (actions.canSelect) ::toggle else null,
                            ) { if (selecting) toggle() else onOpen(clip) }
                        }
                    }
                }
            }
        }
        if (selecting) SelectionBar(store, selected, albums, actions) { picked = emptyList() }
    }
    if (adding) NewSheet(actions) { adding = false }
}

@Composable
private fun SelectionHeader(count: Int, onClose: () -> Unit, onAll: () -> Unit) = Column {
    Row(
        Modifier.fillMaxWidth().height(60.dp).padding(start = 4.dp, end = 6.dp),
        Arrangement.spacedBy(4.dp), Alignment.CenterVertically,
    ) {
        IconTap(R.drawable.ic_close, "Stop selecting", onTap = onClose)
        Text("$count selected", Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, style = Metal.Heading, maxLines = 1)
        Box(
            Modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(Metal.Radius)).clickable(role = Role.Button, onClick = onAll).padding(horizontal = 10.dp),
            Alignment.Center,
        ) { Text("Select all", style = Metal.Body.copy(color = Metal.TextSecondary)) }
    }
    HorizontalDivider(color = Metal.Border)
}

/** What to do with the [clips] that are selected. */
@Composable
private fun SelectionBar(store: ClipStore, clips: List<Clip>, albums: List<String>, actions: LibraryActions, onDone: () -> Unit) {
    var choosing by rememberSaveable { mutableStateOf(false) }
    var deleting by rememberSaveable { mutableStateOf(false) }
    // Without its details a clip can only be deleted.
    val known = clips.filter { it.details != null }
    val any = known.isNotEmpty()
    BottomBar {
        if (actions.onAlbum != null) {
            BarItem(R.drawable.ic_album, "Album", enabled = any) { choosing = true }
            val all = any && known.all { it.favorite }
            BarItem(if (all) R.drawable.ic_star_filled else R.drawable.ic_star, if (all) "Unfavorite" else "Favorite", enabled = any) {
                store.setFavorite(known, !all)
                onDone()
            }
        }
        actions.onJoin?.let { join ->
            BarItem(R.drawable.ic_join, "Join", enabled = known.size > 1) {
                join(known)
                onDone()
            }
        }
        if (actions.onAlbum != null) BarItem(R.drawable.ic_delete, "Delete", color = Metal.Danger) { deleting = true }
    }
    if (choosing) AlbumSheet(albums, { store.addToAlbum(known, it); onDone() }, { actions.onAlbum?.invoke(Place.Album(clips = known.map { it.id })); onDone() }) { choosing = false }
    if (deleting) DeleteSheet(clips, { store.delete(clips, it); onDone() }) { deleting = false }
}

@Composable
private fun NewSheet(actions: LibraryActions, onClose: () -> Unit) = Sheet("New", onClose) {
    val rows = listOfNotNull(
        actions.onRecord?.let { NewRow(R.drawable.ic_record, "Record a game", "Clip games on this phone", it) },
        actions.onImport?.let { NewRow(R.drawable.ic_picture, "Import videos", "Add videos from your gallery", it) },
        actions.onJoin?.let { NewRow(R.drawable.ic_film, "Join clips", "Make one video from several clips") { it(emptyList()) } },
        actions.onMontage?.let { NewRow(R.drawable.ic_wand, "Auto montage", "Get a first cut made for you", it) },
    )
    Column {
        for ((i, row) in rows.withIndex()) {
            if (i > 0) Line()
            SheetRow(row.icon, row.title, row.sub) { onClose(); row.onTap() }
        }
    }
}

private class NewRow(val icon: Int, val title: String, val sub: String, val onTap: () -> Unit)

/** An imported video on its way to Drive. */
@Composable
private fun UploadRow(upload: Upload, actions: LibraryActions) = Row(
    Modifier.fillMaxWidth().panel().padding(start = 14.dp, top = 8.dp, end = 4.dp, bottom = 8.dp),
    Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
) {
    val state = upload.state
    Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
        Text(upload.title, style = Metal.Title, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(
            when (state) {
                is UploadState.Waiting -> state.why
                is UploadState.Running -> "Uploading • ${(state.fraction * 100).toInt()}%"
                is UploadState.Failed -> state.why
            },
            style = if (state is UploadState.Failed) Metal.Small.copy(color = Metal.Text) else Metal.Small,
        )
        if (state is UploadState.Running) ProgressLine(state.fraction)
    }
    if (state is UploadState.Failed) IconTap(R.drawable.ic_replay, "Try again") { actions.onRetryUpload(upload) }
    IconTap(R.drawable.ic_close, "Cancel the upload") { actions.onCancelUpload(upload) }
}

/** As high as [Header]. */
@Composable
private fun SearchHeader(query: String, typing: Boolean, onType: (String) -> Unit, onClose: () -> Unit) = Column {
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    val style = Metal.Body.copy(fontSize = 16.sp)
    LaunchedEffect(Unit) { if (typing) focus.requestFocus() }
    Row(
        Modifier.fillMaxWidth().height(60.dp).padding(horizontal = 4.dp),
        Arrangement.spacedBy(4.dp), Alignment.CenterVertically,
    ) {
        IconTap(R.drawable.ic_back, "Close search", onTap = onClose)
        BasicTextField(
            query, onType,
            Modifier.weight(1f).focusRequester(focus).semantics { contentDescription = "Search clips, tags or notes" },
            textStyle = style, singleLine = true, cursorBrush = SolidColor(Metal.Amber),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { keyboard?.hide() }),
        ) { field ->
            Box(Modifier.heightIn(min = 48.dp), Alignment.CenterStart) {
                if (query.isEmpty()) Text(
                    "Search clips, tags or notes",
                    style = style.copy(color = Metal.TextSecondary), maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                field()
            }
        }
        IconTap(R.drawable.ic_close, "Clear search", onTap = onClose)
    }
    HorizontalDivider(color = Metal.Border)
}

@Composable
private fun FilterRow(filters: Filters, games: List<String>, albums: List<String>, onAlbum: ((Place.Album) -> Unit)?, onChange: (Filters) -> Unit) {
    val content = @Composable {
        Choice("All Games", games, filters.game) { onChange(filters.copy(game = it)) }
        Choice("All Albums", albums, filters.album, { close ->
            if (onAlbum != null) {
                Line()
                MenuLine("New album", icon = R.drawable.ic_plus) { close(); onAlbum(Place.Album()) }
                filters.album?.let { MenuLine("Edit album", icon = R.drawable.ic_edit) { close(); onAlbum(Place.Album(it)) } }
            }
        }) { onChange(filters.copy(album = it)) }
        Box(
            Modifier.chip(filters.favorites)
                .toggleable(filters.favorites, role = Role.Checkbox) { onChange(filters.copy(favorites = it)) }
                .size(36.dp),
            Alignment.Center,
        ) {
            if (filters.favorites) MetalIcon(R.drawable.ic_star_filled, "Only favorites", Metal.Amber, 20.dp)
            else MetalIcon(R.drawable.ic_star, "Only favorites", size = 20.dp)
        }
    }
    val modifier = Modifier.fillMaxWidth().padding(start = Metal.Margin, top = 17.dp, end = Metal.Margin, bottom = 9.dp)
    val gap = 10.dp
    if (LocalDensity.current.fontScale > 1.2f) {
        FlowRow(modifier, Arrangement.spacedBy(gap), Arrangement.spacedBy(14.dp)) { content() }
        return
    }
    // One line, whatever the names: a long one is cut off, but only as much as the other one needs.
    Layout(content, modifier) { (first, second, star), limits ->
        val space = gap.roundToPx()
        val starBox = star.measure(Constraints())
        val room = (limits.maxWidth - starBox.width - 2 * space).coerceAtLeast(0)
        val left = room - second.maxIntrinsicWidth(Constraints.Infinity)
        val firstWidth = minOf(first.maxIntrinsicWidth(Constraints.Infinity), maxOf(room / 2, left))
        val firstBox = first.measure(Constraints(maxWidth = firstWidth))
        val secondBox = second.measure(Constraints(maxWidth = room - firstWidth))
        layout(limits.maxWidth, maxOf(firstBox.height, secondBox.height, starBox.height)) {
            firstBox.placeRelative(0, 0)
            secondBox.placeRelative(firstBox.width + space, 0)
            starBox.placeRelative(firstBox.width + secondBox.width + 2 * space, 0)
        }
    }
}

/** What's wrong, while the clips stay. */
@Composable
private fun Notice(state: StoreState, onConnect: () -> Unit) {
    val modifier = Modifier.fillMaxWidth().padding(horizontal = Metal.Margin, vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite }
    if (state.account is Account.Expired) Row(
        modifier.panel().padding(start = 12.dp, top = 8.dp, end = 8.dp, bottom = 8.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Text("Sign in again to see new clips.", Modifier.weight(1f), style = Metal.Body)
        MetalButton("Connect", main = true, onTap = onConnect)
    } else if (state.account is Account.None) Row(
        modifier.panel().padding(start = 12.dp, top = 8.dp, end = 8.dp, bottom = 8.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Text(state.account.problem ?: "Connect Google Drive to see your PC's clips.", Modifier.weight(1f), style = Metal.Body)
        MetalButton("Connect", main = true, onTap = onConnect)
    } else if (state.problem != null) Text(state.problem, modifier, style = Metal.Small)
}

@Composable
private fun NoClips(state: StoreState, onConnect: () -> Unit, onRefresh: () -> Unit) {
    val account = state.account
    when {
        account is Account.Expired -> Message("Sign in again", "Then you'll see the clips of ${account.email}.") {
            MetalButton("Connect", main = true, onTap = onConnect)
        }
        state.refreshing -> Message(null, "Loading your clips…") {
            CircularProgressIndicator(Modifier.size(32.dp), Metal.TextSecondary, strokeWidth = 3.dp)
        }
        state.problem != null -> Message("Your clips didn't load", state.problem) { MetalButton("Try Again", onTap = onRefresh) }
        // The wrong account looks just like this, so say which one it is.
        else -> Message("No clips yet", "Record clips with Metal TV on your PC.") {
            if (account is Account.Connected) Text(
                "This phone is connected as ${account.email}. It has to be the same Google account as in Metal TV on your PC. " +
                    "If it isn't, disconnect in the settings and connect the right one.",
                style = Metal.Small, textAlign = TextAlign.Center,
            )
        }
    }
}

/** In the middle of an empty page. It scrolls, so pulling down works here too. */
@Composable
private fun Message(title: String?, text: String, more: @Composable () -> Unit) = Column(
    Modifier.fillMaxSize().verticalScroll(rememberScrollState())
        .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)).padding(32.dp),
    Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
    Alignment.CenterHorizontally,
) {
    if (title != null) Text(title, Modifier.semantics { heading() }, style = Metal.Heading, textAlign = TextAlign.Center)
    Text(text, style = Metal.Body.copy(color = Metal.TextSecondary), textAlign = TextAlign.Center)
    more()
}

@Composable
private fun ClipCard(
    clip: Clip, picture: File?, download: Download?, width: Int, now: ZonedDateTime,
    /** Null while nothing is being selected. */
    on: Boolean?, onHold: (() -> Unit)?, onTap: () -> Unit,
) = Column(
        Modifier.fillMaxWidth().then(if (on == true) Modifier.border(2.dp, Metal.Amber, RoundedCornerShape(Metal.Radius)) else Modifier).panel()
            .combinedClickable(role = if (on != null) Role.Checkbox else Role.Button, onLongClickLabel = "Select", onLongClick = onHold, onClick = onTap)
            .then(if (on != null) Modifier.semantics { toggleableState = ToggleableState(on) } else Modifier),
    ) {
        Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f)) {
            ClipPicture(picture, width, Modifier.fillMaxSize())
            if (on != null) Tick(on, Modifier.align(Alignment.TopEnd).padding(8.dp))
            val details = clip.details
            if (details != null) {
                Pill(Modifier.align(Alignment.TopStart), amber = details.kind == Kind.Export) {
                    Text(details.kind.name.uppercase(), style = Metal.Title.copy(fontSize = 11.sp, lineHeight = 14.sp))
                }
                DurationPill(details.durationSecs, Modifier.align(Alignment.BottomEnd))
            }
        }
        Row(
            Modifier.fillMaxWidth().heightIn(min = 58.dp).padding(horizontal = 12.dp, vertical = 9.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Text(clip.heading, style = Metal.Title, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(clip.subline(now), style = Metal.Small)
            }
            if (download is Download.Running) CircularProgressIndicator(
                { download.fraction }, Modifier.size(18.dp).semantics { contentDescription = "Downloading" },
                Metal.TextSecondary, strokeWidth = 2.dp, trackColor = Metal.BorderStrong,
            )
            if (download is Download.Done || clip.onlyHere) Box(Modifier.size(18.dp).background(Metal.TextSecondary, CircleShape), Alignment.Center) {
                MetalIcon(R.drawable.ic_check, "On this phone", Metal.Surface, 14.dp)
            }
            if (clip.favorite) MetalIcon(R.drawable.ic_star_filled, "Favorite", Metal.Amber, 22.dp)
        }
    }

