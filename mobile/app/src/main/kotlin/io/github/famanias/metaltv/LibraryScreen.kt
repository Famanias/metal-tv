package io.github.famanias.metaltv

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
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
import androidx.compose.ui.semantics.selected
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
    save = { listOf(it.query, it.game, it.collection, it.favorites) },
    restore = { Filters(it[0] as String, it[1] as String?, it[2] as String?, it[3] as Boolean) },
)

@Composable
fun LibraryScreen(store: ClipStore, state: StoreState, onConnect: () -> Unit, onOpen: (Clip) -> Unit, onSettings: () -> Unit) {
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
    val collections = remember(state.clips) { collectionsOf(state.clips) }
    val filters = saved.known(games, collections)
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

    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))) {
        val anyClips = state.clips.isNotEmpty()
        if (searching && anyClips) {
            BackHandler { closeSearch() }
            SearchHeader(filters.query, typing, onType = { filter(filters.copy(query = it)) }, onClose = { closeSearch() })
        } else {
            Header("METAL TV", start = { Image(painterResource(R.drawable.logo), null, Modifier.size(28.dp)) }) {
                if (anyClips) IconTap(R.drawable.ic_search, "Search") {
                    typing = true
                    searching = true
                }
                IconTap(R.drawable.ic_settings, "Settings", onTap = onSettings)
            }
        }
        if (anyClips) {
            FilterRow(filters, games, collections) { filter(it) }
            Notice(state, onConnect)
        }
        PullToRefreshBox(state.refreshing && anyClips, { store.refresh(byHand = true) }, Modifier.fillMaxSize()) {
            when {
                !anyClips -> NoClips(state, onConnect, { store.refresh(byHand = true) })
                shown.isEmpty() -> Message("No clips match", "Try a different search or filter.") {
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
                        items(shown, key = { it.videoId }) { clip ->
                            ClipCard(clip, store.picture(clip), state.downloads[clip.id], width, now) { onOpen(clip) }
                        }
                    }
                }
            }
        }
    }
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
private fun FilterRow(filters: Filters, games: List<String>, collections: List<String>, onChange: (Filters) -> Unit) {
    val content = @Composable {
        Choice("All Games", games, filters.game) { onChange(filters.copy(game = it)) }
        Choice("All Collections", collections, filters.collection) { onChange(filters.copy(collection = it)) }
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

/** 36 dp high, but it can be tapped in 48 dp: Compose sees to that. */
private fun Modifier.chip(on: Boolean): Modifier {
    val shape = RoundedCornerShape(Metal.Radius)
    return clip(shape).background(if (on) Metal.AmberTint else Metal.Control).border(1.dp, if (on) Metal.Amber else Metal.BorderStrong, shape)
}

/** A drop-down list. Null is [all] of them. */
@Composable
private fun Choice(all: String, names: List<String>, chosen: String?, onChoose: (String?) -> Unit) = Box {
    var open by remember { mutableStateOf(false) }
    val color = if (chosen != null) Metal.Amber else Metal.Text
    Row(
        Modifier.chip(chosen != null).clickable(role = Role.DropdownList) { open = true }
            .heightIn(min = 36.dp).padding(start = 13.dp, end = 9.dp),
        Arrangement.spacedBy(5.dp), Alignment.CenterVertically,
    ) {
        Text(chosen ?: all, Modifier.weight(1f, fill = false), style = Metal.Body.copy(color = color), maxLines = 1, overflow = TextOverflow.Ellipsis)
        MetalIcon(R.drawable.ic_chevron_down, null, if (chosen != null) color else Metal.TextSecondary)
    }
    DropdownMenu(
        open, { open = false },
        shape = RoundedCornerShape(Metal.Radius), containerColor = Metal.Control, border = BorderStroke(1.dp, Metal.BorderStrong),
    ) {
        for (name in listOf(null) + names) {
            val on = name == chosen
            DropdownMenuItem(
                { Text(name ?: all, style = Metal.Body.copy(color = if (on) Metal.Amber else Metal.Text)) },
                onClick = {
                    open = false
                    onChoose(name)
                },
                Modifier.semantics { selected = on },
                trailingIcon = if (on) ({ MetalIcon(R.drawable.ic_check, null, Metal.Amber, 20.dp) }) else null,
            )
        }
        if (names.isEmpty()) Text("Games and tags come from your PC.", Modifier.padding(horizontal = 12.dp, vertical = 8.dp), style = Metal.Small)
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
private fun ClipCard(clip: Clip, picture: File?, download: Download?, width: Int, now: ZonedDateTime, onTap: () -> Unit) =
    Column(Modifier.fillMaxWidth().panel().clickable(role = Role.Button, onClick = onTap)) {
        Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f)) {
            ClipPicture(picture, width, Modifier.fillMaxSize())
            val details = clip.details
            if (details != null) {
                Pill(Modifier.align(Alignment.TopStart), amber = details.kind == Kind.Export) {
                    Text(details.kind.name.uppercase(), style = Metal.Title.copy(fontSize = 11.sp, lineHeight = 14.sp))
                }
                Pill(Modifier.align(Alignment.BottomEnd)) {
                    Text(formatDuration(details.durationSecs), style = Metal.Numbers.copy(fontSize = 12.sp, lineHeight = 14.sp))
                }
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
            if (download is Download.Done) Box(Modifier.size(18.dp).background(Metal.TextSecondary, CircleShape), Alignment.Center) {
                MetalIcon(R.drawable.ic_check, "On this phone", Metal.Surface, 14.dp)
            }
            if (clip.favorite) MetalIcon(R.drawable.ic_star_filled, "Favorite", Metal.Amber, 22.dp)
        }
    }

/** On a picture, so it has its own dark background. */
@Composable
private fun Pill(modifier: Modifier, amber: Boolean = false, content: @Composable () -> Unit) = Box(
    modifier.padding(7.dp).clip(CircleShape)
        .background(if (amber) Metal.AmberTint else Metal.Canvas.copy(alpha = 0.85f))
        .border(1.dp, if (amber) Metal.Amber else Metal.Border, CircleShape)
        .padding(horizontal = 8.dp, vertical = 3.dp),
) { content() }
