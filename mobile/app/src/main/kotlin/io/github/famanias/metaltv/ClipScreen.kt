package io.github.famanias.metaltv

import android.content.Context
import android.graphics.BitmapFactory
import androidx.annotation.OptIn
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.material3.ExperimentalMaterial3Api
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
            "This clip comes from a newer Metal TV. Update Metal TV on this phone, or parts you hid may show."
        clip.noDetails == NoDetails.Missing -> null
        details == null || details.edit == null || details.editUnreadable ->
            "Metal TV can't read what you hid in this clip, so it may show when you play it."
        details.outdatedExport -> "You hid or muted something after this export was made, so it may show when you play it."
        else -> null
    }
}

/** What's different here from what the user may expect, in small lines. */
private fun remarks(clip: Clip): List<String> {
    val details = clip.details ?: return emptyList()
    return listOfNotNull(
        "The microphone isn't in this clip's sound.".takeIf { details.tracks.isNotEmpty() && details.tracks.none { it.kind == "mix" } },
        when {
            details.edit?.parts.orEmpty().isNotEmpty() -> "You cut this clip on your PC. Here it plays whole."
            clip.trimmed -> "You trimmed this clip on your PC. Here it plays whole."
            else -> null
        },
    )
}

/** [newPlayer] and [handOver] are for tests. */
@OptIn(UnstableApi::class)
@Composable
fun ClipScreen(
    store: ClipStore,
    state: StoreState,
    clip: Clip,
    onBack: () -> Unit,
    newPlayer: (Context) -> Player = { clipPlayer(it, store.playerSource) },
    handOver: (Context, ShareEnd.Ready) -> Unit = { context, ready -> context.startActivity(shareIntent(context, ready)) },
) = key(clip.id, clip.videoId) {
    val context = LocalContext.current
    val wait = whyWait(clip)
    var anyway by rememberSaveable(wait) { mutableStateOf(false) }
    val details = clip.details
    val playback = if (wait != null && !anyway) null
    else rememberPlayback(newPlayer, store.videoUri(clip), ((details?.durationSecs ?: 0.0) * 1000).toLong())

    val saved = state.downloads[clip.id] is Download.Done
    LaunchedEffect(saved) { if (!saved) playback?.moveTo(store.videoUri(clip)) }

    val shape = playback?.shape
        ?: details?.takeIf { it.width > 0 && it.height > 0 }?.let { it.width.toFloat() / it.height } ?: (16 / 9f)
    val bookmarks = details?.bookmarks.orEmpty()
    var wantsFull by rememberSaveable { mutableStateOf(false) }
    val full = wantsFull && playback != null
    if (full) FullScreen(wide = shape > 1, onLeave = { wantsFull = false })

    Column(Modifier.fillMaxSize().then(if (full) Modifier.background(Color.Black) else Modifier.safeDrawingPadding())) {
        if (!full) Header(clip.heading, onBack) {
            if (clip.favorite) Box(Modifier.size(48.dp), Alignment.Center) {
                MetalIcon(R.drawable.ic_star_filled, "Favorite", Metal.Amber)
            }
        }
        BoxWithConstraints(Modifier.weight(1f)) {
            // Room for the controls under a tall video, or beside the phone's short side.
            val height = if (full) maxHeight else minOf(maxWidth / shape, maxHeight * 0.65f)
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState(), enabled = !full)) {
                Box(Modifier.fillMaxWidth().heightIn(min = height).background(Color.Black), Alignment.Center) {
                    if (playback == null) Message(wait.orEmpty(), "Play Anyway") { anyway = true }
                    else {
                        Video(
                            playback, shape, details?.edit?.blur.orEmpty(),
                            Modifier.fillMaxWidth().height(height)
                                .then(if (playback.playing) Modifier.keepScreenOn() else Modifier),
                        )
                        if (playback.loading) Loading()
                        // The last picture may still be there.
                        if (playback.problem != null) Box(Modifier.matchParentSize().background(Color.Black.copy(alpha = 0.8f)))
                        if (full) FullScreenControls(playback, bookmarks, Modifier.heightIn(max = height)) { wantsFull = false }
                        else if (playback.problem == null) Box(
                            Modifier.matchParentSize()
                                .clickable(null, null, onClickLabel = if (playback.playing) "Pause" else "Play") { playback.toggle() }
                                .semantics { contentDescription = "Video" },
                        )
                        playback.problem?.let { Message(it, "Try Again") { playback.retry(store.videoUri(clip)) } }
                    }
                }
                if (!full) {
                    if (playback != null) Controls(playback, bookmarks, full = false, onFull = { wantsFull = true })
                    Column(Modifier.padding(horizontal = Metal.Margin, vertical = 12.dp), Arrangement.spacedBy(18.dp)) {
                        Actions(store, state.downloads[clip.id], clip) { ready ->
                            playback?.pause()
                            handOver(context, ready)
                        }
                        About(clip)
                    }
                }
            }
        }
    }
}

/** Share and Download, with what they say and ask. */
@Composable
private fun Actions(store: ClipStore, download: Download?, clip: Clip, handOver: (ShareEnd.Ready) -> Unit) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    // Ends with this screen, so nothing opens over another one.
    val scope = rememberCoroutineScope()
    var sharing by remember { mutableStateOf(false) }
    var end by remember { mutableStateOf<ShareEnd?>(null) }
    var question by remember { mutableStateOf<CompletableDeferred<Boolean>?>(null) }
    var removing by remember { mutableStateOf(false) }

    fun share() {
        sharing = true
        end = null
        scope.launch {
            try {
                val result = prepareShare(store, clip) {
                    CompletableDeferred<Boolean>().also { question = it }.await()
                }
                // What's hidden on the PC since this list was read has to be covered here too.
                if (result is ShareEnd.Refused && result.clip.details != clip.details) store.refresh()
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
                is Download.Done -> MetalButton("Downloaded", modifier, R.drawable.ic_on_phone) { removing = true }
                is Download.Failed, null -> MetalButton("Download", modifier, R.drawable.ic_download) { store.download(clip) }
            }
        }
        // Large text doesn't fit side by side.
        if (LocalDensity.current.fontScale > 1.3f) {
            shareButton(Modifier.fillMaxWidth())
            downloadButton(Modifier.fillMaxWidth())
        } else Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            shareButton(Modifier.weight(1f))
            downloadButton(Modifier.weight(1f))
        }
        val problem = (end as? ShareEnd.Problem)?.why ?: (download as? Download.Failed)?.why
        if (problem != null) Text(problem, style = Metal.Small.copy(color = Metal.Text))
    }

    (end as? ShareEnd.Refused)?.let { refused ->
        Sheet("Can't share this clip here", refused.reason.why, { end = null }) { close ->
            CoveredPicture(store, refused)
            MetalButton("OK", Modifier.fillMaxWidth(), onTap = close)
        }
    }
    question?.let { asked ->
        fun answer(yes: Boolean) {
            question = null
            asked.complete(yes)
        }
        Sheet(
            "Share the whole clip?",
            "You trimmed this clip on your PC, but the file on Google Drive is still whole. The parts you trimmed off would be shared too.",
            { answer(false) },
        ) { close ->
            MetalButton("Share Whole Clip", Modifier.fillMaxWidth(), main = true) { answer(true) }
            MetalButton("Cancel", Modifier.fillMaxWidth(), onTap = close)
        }
    }
    if (removing) Sheet("Remove the download?", "The clip stays on Google Drive.", { removing = false }) { close ->
        MetalButton("Remove Download", Modifier.fillMaxWidth()) {
            removing = false
            store.removeDownload(clip)
        }
        MetalButton("Keep", Modifier.fillMaxWidth(), onTap = close)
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

/** From the bottom, over the page. [content] gets what closes it. */
@kotlin.OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Sheet(title: String, text: String, onClose: () -> Unit, content: @Composable ColumnScope.(() -> Unit) -> Unit) =
    ModalBottomSheet(
        onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        shape = RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp), containerColor = Metal.Surface,
    ) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(horizontal = Metal.Margin).padding(bottom = 16.dp),
            Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally,
        ) {
            Text(title, Modifier.fillMaxWidth().semantics { heading() }, style = Metal.Heading)
            Text(text, Modifier.fillMaxWidth(), style = Metal.Body.copy(color = Metal.TextSecondary))
            content(onClose)
        }
    }

@Composable
private fun About(clip: Clip) = Column(Modifier.fillMaxWidth().panel().padding(14.dp), Arrangement.spacedBy(10.dp)) {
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
    for (line in remarks(clip)) Text(line, style = Metal.Small)
}
