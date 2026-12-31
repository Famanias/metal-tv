package io.github.famanias.metaltv

import android.content.Context
import android.graphics.BitmapFactory
import androidx.annotation.OptIn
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
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.ui.semantics.Role
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlin.math.abs

/** Why the video doesn't start by itself: something may have to stay hidden, and it's not known what. */
fun whyWait(clip: Clip): String? {
    val details = clip.details
    return when {
        clip.noDetails == NoDetails.NeedsUpdate ->
            "This clip comes from a newer version of Metal. Update Metal on this phone, or parts you hid may show."
        clip.noDetails == NoDetails.Missing -> null
        details == null || details.edit == null || details.editUnreadable ->
            "Metal can't read what you hid in this clip, so it may show when you play it."
        details.outdatedExport -> "You hid or muted something after this export was made, so it may show when you play it."
        else -> null
    }
}

/** What's different here from what the user may expect, in small lines. */
private fun remarks(clip: Clip, playsJoined: Boolean): List<String> {
    val details = clip.details ?: return emptyList()
    return listOfNotNull(
        "The microphone isn't in this clip's sound.".takeIf { details.tracks.isNotEmpty() && details.tracks.none { it.kind == "mix" } },
        when {
            !playsJoined && details.edit?.parts.orEmpty().any { it.clip != clip.id } -> "This clip has parts of other clips in it. One of them can't be shown on this phone, so here it plays whole and without them."
            else -> null
        },
        "You changed the sound of this clip. That isn't heard here, but it is where you share it.".takeIf { details.edit?.volumes.orEmpty().any { it.heard != 1f } },
    )
}

/** What else can be done with a clip. What's null isn't shown. */
class ClipActions(
    /** Opens the clip's details to change. With it come favorites, albums, deleting and bookmarks. */
    val onDetails: (() -> Unit)? = null,
    val onAlbum: ((Place.Album) -> Unit)? = null,
    val onEdit: (() -> Unit)? = null,
    /** Shown over the clip when Share is tapped, until it calls what it's given. Null shares the file as it is. */
    val share: (@Composable (onClose: () -> Unit) -> Unit)? = null,
)

/** [newPlayer] and [handOver] are for tests. */
@OptIn(UnstableApi::class)
@Composable
fun ClipScreen(
    store: ClipStore,
    state: StoreState,
    clip: Clip,
    onBack: () -> Unit,
    actions: ClipActions = ClipActions(),
    newPlayer: (Context) -> Player = { clipPlayer(it, store.playerSource) },
    handOver: (Context, ShareEnd.Ready) -> Unit = { context, ready -> context.startActivity(shareIntent(context, ready)) },
) = key(clip.id, clip.videoId) {
    val context = LocalContext.current
    val wait = whyWait(clip)
    var anyway by rememberSaveable(wait) { mutableStateOf(false) }
    val details = clip.details
    val joined = remember(clip, state.clips) { joinedOf(clip, state.clips) }
    val cuts = remember(clip, joined) { joined?.cuts ?: playedCuts(clip) }
    fun others() = cuts.map { it.clip }.distinct().filter { it != clip.id }
        .mapNotNull { id -> state.clips.find { it.id == id } }.associate { it.id to store.videoUri(it) }
    val playback = if (wait != null && !anyway) null
    else rememberPlayback(newPlayer, store.videoUri(clip), clip.lengthMs, cuts, others())

    val saved = state.downloads[clip.id] is Download.Done
    LaunchedEffect(saved) { if (!saved) playback?.moveTo(store.videoUri(clip)) }

    // Clips of another shape are fitted into that of the first one, as where it's shared.
    fun shapeOf(id: String?) = state.clips.find { it.id == id }?.let(::shapeOf)
    val whole = joined?.let { shapeOf(it.pieces.first().video) } ?: playback?.shape
        ?: details?.takeIf { it.width > 0 && it.height > 0 }?.let { it.width.toFloat() / it.height } ?: (16 / 9f)
    val crop = details?.edit?.crop
    val shape = cropSize(whole, crop?.shape ?: CropTo.Original).let { (w, h) -> whole * w / h }
    // By where they are after the cuts. What's changed is the one from the clip.
    val shownMoments = remember(clip, cuts) { clip.moments.mapNotNull { moment -> cuts.shownAt(moment.atMs, clip.id)?.let { moment.copy(atMs = it) to moment } }.sortedBy { it.first.atMs }.toMap() }
    val moments = remember(shownMoments) { shownMoments.keys.toList() }
    val manage = actions.onDetails != null && details != null
    var bookmark by remember { mutableStateOf<Moment?>(null) }
    var wantsFull by rememberSaveable { mutableStateOf(false) }
    val full = wantsFull && playback != null
    if (full) FullScreen(wide = shape > 1, onLeave = { wantsFull = false })

    Column(Modifier.fillMaxSize().then(if (full) Modifier.background(Color.Black) else Modifier.safeDrawingPadding())) {
        if (!full) Header(clip.heading, onBack) {
            if (manage) {
                IconTap(
                    if (clip.favorite) R.drawable.ic_star_filled else R.drawable.ic_star, if (clip.favorite) "Remove from favorites" else "Add to favorites",
                    if (clip.favorite) Metal.Amber else Metal.TextSecondary,
                ) { store.setFavorite(listOf(clip), !clip.favorite) }
            } else if (clip.favorite) Box(Modifier.size(48.dp), Alignment.Center) {
                MetalIcon(R.drawable.ic_star_filled, "Favorite", Metal.Amber)
            }
            if (actions.onDetails != null) More(store, state, clip, actions)
        }
        BoxWithConstraints(Modifier.weight(1f)) {
            // Room for the controls under a tall video, or beside the phone's short side.
            val height = if (full) maxHeight else minOf(maxWidth / shape, maxHeight * 0.65f)
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState(), enabled = !full)) {
                Box(Modifier.fillMaxWidth().heightIn(min = height).background(Color.Black), Alignment.Center) {
                    if (playback == null) VideoMessage(wait.orEmpty(), "Play Anyway") { anyway = true }
                    else {
                        Video(
                            playback, whole,
                            joined?.hiddenAt(playback.positionMs) ?: details?.edit?.blur.orEmpty().filter { it.isOn(cuts.sourceAt(playback.positionMs)) },
                            Modifier.fillMaxWidth().height(height)
                                .then(if (playback.playing) Modifier.keepScreenOn() else Modifier),
                            crop, joined?.let { shapeOf(cuts.clipAt(playback.positionMs)) } ?: whole,
                        )
                        if (playback.loading) Loading()
                        // The last picture may still be there.
                        if (playback.problem != null) Box(Modifier.matchParentSize().background(Color.Black.copy(alpha = 0.8f)))
                        if (full) FullScreenControls(playback, moments, Modifier.heightIn(max = height)) { wantsFull = false }
                        else if (playback.problem == null) Box(
                            Modifier.matchParentSize()
                                .clickable(null, null, onClickLabel = if (playback.playing) "Pause" else "Play") { playback.toggle() }
                                .semantics { contentDescription = "Video" },
                        )
                        playback.problem?.let { VideoMessage(it, "Try Again") { playback.retry(store.videoUri(clip), others()) } }
                    }
                }
                if (!full) {
                    if (playback != null) Controls(
                        playback, moments, full = false, onFull = { wantsFull = true },
                        onBookmark = if (manage) ({ playback.pause(); bookmark = shownMoments[it] }) else null,
                    )
                    Column(Modifier.padding(horizontal = Metal.Margin, vertical = 12.dp), Arrangement.spacedBy(18.dp)) {
                        // A bookmark belongs to this clip, not to one that was added to it.
                        if (manage && playback != null) MetalButton("Add Bookmark", Modifier.fillMaxWidth(), R.drawable.ic_bookmark, enabled = (cuts.clipAt(playback.positionMs) ?: clip.id) == clip.id) {
                            store.addBookmark(clip, cuts.sourceAt(playback.positionMs))
                        }
                        Actions(store, state.downloads[clip.id], clip, actions, { playback?.pause() }) { ready ->
                            playback?.pause()
                            handOver(context, ready)
                        }
                        About(clip, joined != null, waiting = clip.id in state.waiting)
                    }
                }
            }
        }
    }
    bookmark?.let { at ->
        BookmarkSheet(at, { store.renameBookmark(clip, at.atMs, it) }, { store.removeBookmark(clip, at.atMs) }) { bookmark = null }
    }
}

/** The three dots. */
@Composable
private fun More(store: ClipStore, state: StoreState, clip: Clip, actions: ClipActions) = Box {
    var open by remember { mutableStateOf(false) }
    var choosing by rememberSaveable { mutableStateOf(false) }
    var deleting by rememberSaveable { mutableStateOf(false) }
    IconTap(R.drawable.ic_more, "More") { open = true }
    DropdownMenu(
        open, { open = false },
        shape = RoundedCornerShape(Metal.Radius), containerColor = Metal.Control, border = BorderStroke(1.dp, Metal.BorderStrong),
    ) {
        // Without its details a clip can only be deleted.
        if (clip.details != null) {
            MenuLine("Edit details", icon = R.drawable.ic_edit) { open = false; actions.onDetails?.invoke() }
            if (actions.onAlbum != null) MenuLine("Add to album", icon = R.drawable.ic_album) { open = false; choosing = true }
        }
        MenuLine("Delete", icon = R.drawable.ic_delete, color = Metal.Danger) { open = false; deleting = true }
    }
    if (choosing) {
        val albums = albumsOf(state.clips).filter { name -> clip.tags.none { it.equals(name, ignoreCase = true) } }
        AlbumSheet(albums, { store.addToAlbum(listOf(clip), it) }, { actions.onAlbum?.invoke(Place.Album(clips = listOf(clip.id))) }) { choosing = false }
    }
    if (deleting) DeleteSheet(listOf(clip), { store.delete(listOf(clip), it) }) { deleting = false }
}

/** Share, Edit and Download, with what they say and ask. */
@Composable
private fun Actions(store: ClipStore, download: Download?, clip: Clip, actions: ClipActions, onPause: () -> Unit, handOver: (ShareEnd.Ready) -> Unit) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    // Ends with this screen, so nothing opens over another one.
    val scope = rememberCoroutineScope()
    var sharing by remember { mutableStateOf(false) }
    var end by remember { mutableStateOf<ShareEnd?>(null) }
    var question by remember { mutableStateOf<CompletableDeferred<Boolean>?>(null) }
    var removing by remember { mutableStateOf(false) }
    var choosing by rememberSaveable { mutableStateOf(false) }

    fun share() {
        if (actions.share != null) {
            onPause()
            choosing = true
            return
        }
        sharing = true
        end = null
        scope.launch {
            try {
                val result = prepareShare(store, clip) {
                    CompletableDeferred<Boolean>().also { question = it }.await()
                }
                if (result !is ShareEnd.Ready) end = result
                // Not once the user is in another app: the clip is downloaded, so sharing again is quick.
                else if (lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) handOver(result)
            } finally {
                sharing = false
            }
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val shareButton = @Composable { modifier: Modifier ->
            MetalButton(
                if (sharing) "Preparing…" else "Share", modifier, R.drawable.ic_share,
                main = true, enabled = !sharing, onTap = ::share,
            )
        }
        val downloadButton = @Composable { modifier: Modifier ->
            when (download) {
                is Download.Running -> Box(modifier) {
                    MetalButton("Cancel • ${(download.fraction * 100).toInt()}%", Modifier.fillMaxWidth(), R.drawable.ic_close) {
                        store.cancelDownload(clip)
                    }
                    LinearProgressIndicator(
                        { download.fraction },
                        Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = Metal.Radius),
                        Metal.Amber, Color.Transparent, drawStopIndicator = {},
                    )
                }
                is Download.Done -> MetalButton("Downloaded", modifier, R.drawable.ic_check) { removing = true }
                is Download.Failed, null -> MetalButton("Download", modifier, R.drawable.ic_download) { store.download(clip) }
            }
        }
        val edit = actions.onEdit?.takeIf { clip.details != null }
        val editButton = @Composable { modifier: Modifier -> MetalButton("Edit", modifier, R.drawable.ic_cut) { edit?.invoke() } }
        // Large text doesn't fit side by side.
        if (LocalDensity.current.fontScale > 1.3f) {
            shareButton(Modifier.fillMaxWidth())
            if (edit != null) editButton(Modifier.fillMaxWidth())
            if (!clip.onlyHere) downloadButton(Modifier.fillMaxWidth())
        } else Row(horizontalArrangement = Arrangement.spacedBy(if (edit != null) 11.dp else 14.dp)) {
            shareButton(Modifier.weight(1f))
            if (edit != null) editButton(Modifier.weight(1f))
            if (!clip.onlyHere) {
                if (edit == null) downloadButton(Modifier.weight(1f))
                else DownloadSquare(download, { store.download(clip) }, { store.cancelDownload(clip) }) { removing = true }
            }
        }
        val problem = (end as? ShareEnd.Problem)?.why ?: (download as? Download.Failed)?.why
        if (problem != null) Text(problem, style = Metal.Small.copy(color = Metal.Text))
    }

    if (choosing) actions.share?.invoke { choosing = false }
    (end as? ShareEnd.Refused)?.let { RefusedSheet(store, it) { end = null } }
    question?.let { asked ->
        Question(
            "Share the whole clip?",
            "You trimmed this clip on your PC, but the file on Google Drive is still whole. The parts you trimmed off would be shared too.",
            "Share", { asked.complete(true) },
            onClose = {
                question = null
                asked.complete(false) // Does nothing after the answer above.
            },
        )
    }
    if (removing) Question(
        "Remove the download?", "This removes the clip from this phone. Google Drive and your PC stay as they are.",
        "Remove", { store.removeDownload(clip) }, onClose = { removing = false },
    )
}

@kotlin.OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RefusedSheet(store: ClipStore, refused: ShareEnd.Refused, onClose: () -> Unit) = ModalBottomSheet(
    onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    shape = RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp), containerColor = Metal.Surface,
) {
    Column(
        Modifier.verticalScroll(rememberScrollState()).padding(horizontal = Metal.Margin).padding(bottom = 16.dp),
        Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally,
    ) {
        Text("Can't share this clip here", Modifier.fillMaxWidth().semantics { heading() }, style = Metal.Heading)
        Text(refused.reason.why, Modifier.fillMaxWidth(), style = Metal.Body.copy(color = Metal.TextSecondary))
        CoveredPicture(store, refused)
        MetalButton("OK", Modifier.fillMaxWidth(), onTap = onClose)
    }
}

/** Download without its name, where there's no room for it. */
@Composable
private fun DownloadSquare(download: Download?, onStart: () -> Unit, onCancel: () -> Unit, onRemove: () -> Unit) {
    val (icon, says, tap) = when (download) {
        is Download.Running -> Triple(R.drawable.ic_close, "Cancel the download, ${(download.fraction * 100).toInt()}%", onCancel)
        is Download.Done -> Triple(R.drawable.ic_check, "Downloaded", onRemove)
        is Download.Failed, null -> Triple(R.drawable.ic_download, "Download", onStart)
    }
    Box(Modifier.size(48.dp).clip(RoundedCornerShape(Metal.Radius)).chip(false).clickable(role = Role.Button, onClick = tap), Alignment.Center) {
        MetalIcon(icon, says, Metal.Text, 20.dp)
        if (download is Download.Running) ProgressLine(download.fraction, Modifier.align(Alignment.BottomCenter).padding(horizontal = Metal.Radius))
    }
}

/** The preview the PC made, with what's hidden covered. */
@Composable
private fun CoveredPicture(store: ClipStore, refused: ShareEnd.Refused) {
    // What has to be covered isn't known for the others.
    if (refused.reason < NotShareable.Hidden) return
    val details = refused.clip.details ?: return
    val picture = remember(refused) { store.picture(refused.clip)?.let { BitmapFactory.decodeFile(it.path) } } ?: return
    val shape = picture.width.toFloat() / picture.height
    // Only on the same picture as the video: another shape would put the boxes elsewhere.
    val fits = details.height > 0 && abs(shape - details.width.toFloat() / details.height) < 0.02f
    Image(
        picture.asImageBitmap(), null,
        Modifier.heightIn(max = 260.dp).aspectRatio(shape).clip(RoundedCornerShape(Metal.Radius))
            .cover(if (fits) details.edit?.blur.orEmpty() else emptyList()),
        contentScale = ContentScale.FillBounds,
    )
}

@Composable
private fun About(clip: Clip, playsJoined: Boolean, waiting: Boolean) = Column(Modifier.fillMaxWidth().panel().padding(14.dp), Arrangement.spacedBy(10.dp)) {
    Text("${clip.subline()} • ${formatBytes(clip.sizeBytes)}", style = Metal.Small)
    if (clip.tags.isNotEmpty()) FlowRow(
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        for (tag in clip.tags) Text(
            tag, Modifier.border(1.dp, Metal.BorderStrong, CircleShape).padding(horizontal = 10.dp, vertical = 3.dp),
            style = Metal.Small.copy(color = Metal.Text),
        )
    }
    val note = clip.details?.note.orEmpty()
    if (note.isNotBlank()) Text(
        note, Modifier.fillMaxWidth().clip(RoundedCornerShape(6.dp)).background(Metal.Control).padding(10.dp),
        style = Metal.Small.copy(color = Metal.Text),
    )
    for (line in remarks(clip, playsJoined)) Text(line, style = Metal.Small)
    if (waiting) Text("Your changes wait for your PC.", style = Metal.Small)
}
