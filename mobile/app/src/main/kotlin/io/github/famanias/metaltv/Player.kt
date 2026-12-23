package io.github.famanias.metaltv

import android.content.Context
import android.content.pm.ActivityInfo
import android.net.Uri
import android.util.Pair
import android.view.TextureView
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.HttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.RendererCapabilities
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector
import androidx.media3.exoplayer.trackselection.ExoTrackSelection
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor

/** Plays the first sound track and never another one: the first is everything together. */
@UnstableApi
class FirstSoundOnly(context: Context) : DefaultTrackSelector(context) {
    override fun selectAudioTrack(
        mappedTrackInfo: MappedTrackInfo,
        rendererFormatSupports: Array<out Array<out IntArray>>,
        rendererMixedMimeTypeAdaptationSupports: IntArray,
        params: Parameters,
    ): Pair<ExoTrackSelection.Definition, Int>? {
        for (i in 0 until mappedTrackInfo.rendererCount) {
            val tracks = mappedTrackInfo.getTrackGroups(i)
            if (mappedTrackInfo.getRendererType(i) != C.TRACK_TYPE_AUDIO || tracks.isEmpty) continue
            val plays = RendererCapabilities.isFormatSupported(rendererFormatSupports[i][0][0], true)
            return if (plays) Pair(ExoTrackSelection.Definition(tracks[0], 0), i) else null
        }
        return null
    }
}

@OptIn(UnstableApi::class)
fun clipPlayer(context: Context, source: DataSource.Factory): Player = ExoPlayer.Builder(context)
    .setMediaSourceFactory(DefaultMediaSourceFactory(source))
    .setTrackSelector(FirstSoundOnly(context))
    .setAudioAttributes(
        AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true,
    )
    .setHandleAudioBecomingNoisy(true)
    .build()

/** What the screen shows of a [Player], and what it can do with it. */
@Stable
class Playback(private val player: Player, uri: Uri, private val guessedMs: Long) : Player.Listener {
    /** The user wants it to play, though it may still be loading. */
    var playing by mutableStateOf(false); private set
    var loading by mutableStateOf(false); private set
    var problem by mutableStateOf<String?>(null); private set
    var speed by mutableFloatStateOf(1f); private set
    /** Width divided by height. Null until the video says. */
    var shape by mutableStateOf<Float?>(null); private set
    var durationMs by mutableLongStateOf(guessedMs); private set
    private var playedMs by mutableLongStateOf(0)
    private var draggedTo by mutableStateOf<Long?>(null)
    val positionMs: Long get() = draggedTo ?: playedMs
    val dragging: Boolean get() = draggedTo != null
    private var uri = uri

    init {
        player.addListener(this)
        load(uri, play = true)
    }

    private fun load(from: Uri, play: Boolean) {
        uri = from
        player.setMediaItem(MediaItem.fromUri(from), player.currentPosition.coerceAtLeast(0))
        player.playWhenReady = play
        player.prepare()
    }

    /** Try Again. The video may be somewhere else by now. */
    fun retry(from: Uri) = load(from, play = true)

    /** After its download was removed. */
    fun moveTo(from: Uri) {
        if (from != uri) load(from, player.playWhenReady)
    }

    override fun onEvents(player: Player, events: Player.Events) {
        val state = player.playbackState
        problem = player.playerError?.let(::sentenceFor) ?: CANNOT_PLAY.takeIf {
            // Otherwise only the sound would play.
            player.currentTracks.containsType(C.TRACK_TYPE_VIDEO) &&
                !player.currentTracks.isTypeSupported(C.TRACK_TYPE_VIDEO, true)
        }
        if (problem != null && player.playWhenReady) player.pause()
        playing = problem == null && player.playWhenReady && (state == Player.STATE_READY || state == Player.STATE_BUFFERING)
        loading = problem == null && state == Player.STATE_BUFFERING
        speed = player.playbackParameters.speed
        durationMs = player.duration.takeIf { it != C.TIME_UNSET } ?: guessedMs
        val size = player.videoSize
        if (size.width > 0 && size.height > 0) shape = size.width * size.pixelWidthHeightRatio / size.height
        tick()
    }

    fun tick() {
        playedMs = player.currentPosition
    }

    fun toggle() {
        if (playing) return player.pause()
        if (player.playbackState == Player.STATE_ENDED) player.seekTo(0)
        player.play()
    }

    fun pause() = player.pause()

    fun goTo(ms: Long) = player.seekTo(ms.coerceIn(0, durationMs.coerceAtLeast(0)))

    fun skip(ms: Long) = goTo(player.currentPosition + ms)

    fun playAt(speed: Float) = player.setPlaybackSpeed(speed)

    /** While dragging, the nearest picture that's quick to show is enough. */
    @OptIn(UnstableApi::class)
    fun dragTo(ms: Long) {
        (player as? ExoPlayer)?.isScrubbingModeEnabled = true
        draggedTo = ms
        goTo(ms)
    }

    @OptIn(UnstableApi::class)
    fun drop() {
        val at = draggedTo ?: return
        (player as? ExoPlayer)?.isScrubbingModeEnabled = false
        goTo(at)
        draggedTo = null
        tick()
    }

    fun show(on: TextureView) = player.setVideoTextureView(on)

    /** Android may give the phone's video decoder to another app meanwhile. */
    fun comeBack() {
        if (player.playerError?.errorCode == PlaybackException.ERROR_CODE_DECODING_RESOURCES_RECLAIMED) player.prepare()
    }

    fun release() = player.release()
}

private const val CANNOT_PLAY = "This phone can't play this video."

@OptIn(UnstableApi::class)
fun sentenceFor(error: PlaybackException): String {
    val answer = generateSequence<Throwable>(error) { it.cause }
        .filterIsInstance<HttpDataSource.InvalidResponseCodeException>().firstOrNull()?.responseCode
    return when {
        answer == 404 || answer == 410 -> "This clip isn't on Google Drive any more."
        answer == 401 || answer == 403 -> "Google Drive didn't send the video. Check your account in Settings."
        error.errorCode == PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED ||
            error.errorCode == PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> "There's no internet connection."
        error.errorCode == PlaybackException.ERROR_CODE_DECODING_RESOURCES_RECLAIMED -> "Another app needed the video player."
        // What's wrong with the file (3xxx), or with playing it (4xxx).
        error.errorCode in 3000..4999 -> CANNOT_PLAY
        else -> "The video couldn't be loaded."
    }
}

/** One player for as long as the clip is open, in full screen too. */
@Composable
fun rememberPlayback(newPlayer: (Context) -> Player, uri: Uri, guessedMs: Long): Playback {
    val context = LocalContext.current
    val playback = remember { Playback(newPlayer(context), uri, guessedMs) }
    DisposableEffect(Unit) { onDispose { playback.release() } }
    LifecycleStartEffect(Unit) {
        playback.comeBack()
        onStopOrDispose { playback.pause() }
    }
    LaunchedEffect(playback.playing) {
        while (playback.playing) {
            playback.tick()
            delay(50)
        }
    }
    return playback
}

/** Where a box goes on a picture of this size: whole pixels, rounded outwards. */
fun HiddenBox.on(width: Float, height: Float) = Rect(
    floor(minOf(x, x + w) * width).coerceIn(0f, width),
    floor(minOf(y, y + h) * height).coerceIn(0f, height),
    ceil(maxOf(x, x + w) * width).coerceIn(0f, width),
    ceil(maxOf(y, y + h) * height).coerceIn(0f, height),
)

/** Covers what's hidden on the PC, in the same step as drawing what's under it. */
fun Modifier.cover(boxes: List<HiddenBox>) = drawWithContent {
    drawContent()
    for (box in boxes) box.on(size.width, size.height).let { drawRect(Color.Black, it.topLeft, it.size) }
}

/**
 * The video in its real shape, as large as fits. It's a TextureView because that is drawn together
 * with the boxes over it. A SurfaceView uses less power, but it's a window of its own behind the
 * app, and could be a frame ahead of the boxes while turning or resizing.
 */
@Composable
fun Video(playback: Playback, shape: Float, hidden: List<HiddenBox>, modifier: Modifier = Modifier) =
    Box(modifier.background(Color.Black), Alignment.Center) {
        Box(Modifier.aspectRatio(shape).cover(hidden)) {
            AndroidView({ TextureView(it).also(playback::show) }, Modifier.fillMaxSize())
        }
    }

/** Spins once loading takes long enough to notice. */
@Composable
fun Loading() {
    var slow by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(400)
        slow = true
    }
    if (slow) CircularProgressIndicator(Modifier.size(40.dp).semantics { contentDescription = "Loading" }, Metal.Text, 3.dp)
}

@Composable
fun FullScreen(wide: Boolean, onLeave: () -> Unit) {
    BackHandler(onBack = onLeave)
    val activity = LocalActivity.current ?: return
    DisposableEffect(activity, wide) {
        if (wide) activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        onDispose { activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED }
    }
    DisposableEffect(activity) {
        val bars = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars.hide(WindowInsetsCompat.Type.systemBars())
        onDispose { bars.show(WindowInsetsCompat.Type.systemBars()) }
    }
}

/** The controls over the video. They go away by themselves while it plays. */
@Composable
fun FullScreenControls(playback: Playback, bookmarks: List<Bookmark>, modifier: Modifier, onLeave: () -> Unit) {
    var shown by remember { mutableStateOf(true) }
    var choosing by remember { mutableStateOf(false) }
    var touches by remember { mutableIntStateOf(0) }
    // Someone who can't see the screen or tap quickly gets more time, as set on the phone.
    val time = LocalAccessibilityManager.current?.calculateRecommendedTimeoutMillis(3_000, containsControls = true) ?: 3_000
    LaunchedEffect(playback.playing) { if (!playback.playing) shown = true }
    LaunchedEffect(shown, playback.playing, playback.dragging, choosing, touches) {
        if (shown && playback.playing && !playback.dragging && !choosing) {
            delay(time)
            shown = false
        }
    }
    Box(modifier) {
        Box(
            Modifier.fillMaxSize().clickable(
                null, null, onClickLabel = if (shown) "Hide the controls" else "Show the controls",
            ) { shown = !shown }.semantics { contentDescription = "Video" },
        )
        AnimatedVisibility(shown, Modifier.align(Alignment.BottomCenter), fadeIn(), fadeOut()) {
            Controls(
                playback, bookmarks, full = true, onFull = onLeave, onChoosing = { choosing = it },
                Modifier
                    .pointerInput(Unit) {
                        awaitPointerEventScope {
                            while (true) {
                                awaitPointerEvent(PointerEventPass.Initial)
                                touches++
                            }
                        }
                    }
                    .background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.7f), Color.Black.copy(alpha = 0.85f))))
                    .safeDrawingPadding().padding(top = 24.dp, bottom = 4.dp),
            )
        }
    }
}

@Composable
fun Controls(
    playback: Playback,
    bookmarks: List<Bookmark>,
    full: Boolean,
    onFull: () -> Unit,
    onChoosing: (Boolean) -> Unit = {},
    modifier: Modifier = Modifier,
) = Column(modifier) {
    Box {
        Timeline(playback, bookmarks)
        Text(
            buildAnnotatedString {
                append(formatDuration(playback.positionMs / 1000.0))
                withStyle(SpanStyle(Metal.TextSecondary)) { append(" / ${formatDuration(playback.durationMs / 1000.0)}") }
            },
            Modifier.padding(start = Metal.Margin, top = 34.dp), style = Metal.Numbers,
        )
    }
    // Play is in the middle, unless large text needs the room.
    Layout({
        Row(verticalAlignment = Alignment.CenterVertically) {
            SkipTap(R.drawable.ic_replay, "Back 10 seconds") { playback.skip(-10_000) }
            Box(
                Modifier.size(48.dp).clip(CircleShape).clickable(role = Role.Button) { playback.toggle() },
                Alignment.Center,
            ) {
                Box(Modifier.size(36.dp).background(Metal.Text, CircleShape), Alignment.Center) {
                    val (icon, says) = if (playback.playing) R.drawable.ic_pause to "Pause" else R.drawable.ic_play to "Play"
                    MetalIcon(icon, says, Metal.Canvas, 22.dp)
                }
            }
            SkipTap(R.drawable.ic_forward, "Forward 10 seconds") { playback.skip(10_000) }
        }
        Row(Modifier.padding(end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Speed(playback, onChoosing)
            if (full) IconTap(R.drawable.ic_fullscreen_exit, "Leave full screen", Metal.Text, onTap = onFull)
            else IconTap(R.drawable.ic_fullscreen, "Full screen", Metal.Text, onTap = onFull)
        }
    }) { (main, side), room ->
        val free = room.copy(minWidth = 0, minHeight = 0)
        val end = side.measure(free)
        val middle = main.measure(free)
        val height = maxOf(end.height, middle.height)
        layout(room.maxWidth, height) {
            val endX = room.maxWidth - end.width
            middle.place(minOf((room.maxWidth - middle.width) / 2, endX - middle.width), (height - middle.height) / 2)
            end.place(endX, (height - end.height) / 2)
        }
    }
}

@Composable
private fun SkipTap(icon: Int, says: String, onTap: () -> Unit) = Box(contentAlignment = Alignment.Center) {
    IconTap(icon, says, Metal.Text, 32.dp, onTap)
    // Part of the icon, so it doesn't grow with the text.
    val size = with(LocalDensity.current) { 8.5.dp.toSp() }
    Text("10", Modifier.padding(top = 1.dp).clearAndSetSemantics {}, style = Metal.Title.copy(fontSize = size, lineHeight = size))
}

private val SPEEDS = listOf(0.25f, 0.5f, 0.75f, 1f, 1.25f, 1.5f, 2f)

private fun say(speed: Float) = "$speed".removeSuffix(".0") + "x"

@Composable
private fun Speed(playback: Playback, onChoosing: (Boolean) -> Unit) {
    var open by remember { mutableStateOf(false) }
    fun open(on: Boolean) {
        open = on
        onChoosing(on)
    }
    Box {
        Box(
            Modifier.widthIn(min = 48.dp).height(48.dp).clip(RoundedCornerShape(Metal.Radius))
                .clickable(role = Role.Button) { open(true) }
                .clearAndSetSemantics { contentDescription = "Speed, ${say(playback.speed)}" },
            Alignment.Center,
        ) {
            Text(
                say(playback.speed),
                Modifier.border(1.dp, Metal.BorderStrong, RoundedCornerShape(6.dp)).padding(horizontal = 9.dp, vertical = 4.dp),
                style = Metal.Small.copy(color = Metal.Text),
            )
        }
        DropdownMenu(open, { open(false) }, containerColor = Metal.Control) {
            for (speed in SPEEDS) DropdownMenuItem(
                { Text(say(speed), style = Metal.Body) },
                { playback.playAt(speed); open(false) },
                Modifier.semantics { selected = speed == playback.speed },
                trailingIcon = { if (speed == playback.speed) Text("✓", style = Metal.Body.copy(color = Metal.Amber)) },
            )
        }
    }
}

/** The bookmark a tap means, if one is close enough. [x] and [width] are along the timeline, in any unit. */
fun bookmarkAt(x: Float, width: Float, reach: Float, durationMs: Long, bookmarks: List<Bookmark>): Bookmark? =
    bookmarks.filter { it.atMs in 0..durationMs }.minByOrNull { abs(it.atMs * width / durationMs - x) }
        ?.takeIf { abs(it.atMs * width / durationMs - x) <= reach }

@Composable
fun Timeline(playback: Playback, bookmarks: List<Bookmark>) {
    val total = playback.durationMs
    Canvas(
        Modifier.fillMaxWidth().height(48.dp)
            // Its ends are where Android's own back gesture starts.
            .systemGestureExclusion()
            .semantics {
                contentDescription = "Timeline"
                stateDescription = "${formatDuration(playback.positionMs / 1000.0)} of ${formatDuration(total / 1000.0)}"
                if (total <= 0) return@semantics
                progressBarRangeInfo = ProgressBarRangeInfo((playback.positionMs.toFloat() / total).coerceIn(0f, 1f), 0f..1f)
                setProgress { playback.goTo((it * total).toLong()); true }
                customActions = bookmarks.filter { it.atMs in 0..total }.map {
                    CustomAccessibilityAction("Go to the bookmark at ${formatDuration(it.atMs / 1000.0)}") { playback.goTo(it.atMs); true }
                }
            }
            .pointerInput(playback, bookmarks) {
                val side = Metal.Margin.toPx()
                detectTapGestures { tap ->
                    val (x, width) = tap.x - side to size.width - 2 * side
                    val mark = bookmarkAt(x, width, 16.dp.toPx(), playback.durationMs, bookmarks)
                    playback.goTo(mark?.atMs ?: (x / width * playback.durationMs).toLong())
                }
            }
            .pointerInput(playback) {
                val side = Metal.Margin.toPx()
                fun at(x: Float) = ((x - side) / (size.width - 2 * side)).coerceIn(0f, 1f) * playback.durationMs
                detectHorizontalDragGestures(
                    onDragStart = { playback.dragTo(at(it.x).toLong()) },
                    onDragEnd = playback::drop,
                    onDragCancel = playback::drop,
                ) { change, _ -> playback.dragTo(at(change.position.x).toLong()) }
            },
    ) {
        val side = Metal.Margin.toPx()
        val width = size.width - 2 * side
        fun x(ms: Long) = side + if (total > 0) (ms.toFloat() / total).coerceIn(0f, 1f) * width else 0f
        val thick = 4.dp.toPx()
        fun line(color: Color, to: Float) =
            drawRoundRect(color, Offset(side, center.y - thick / 2), Size(to - side, thick), CornerRadius(thick / 2))
        val now = x(playback.positionMs)
        line(Metal.BorderStrong, side + width)
        line(Metal.Amber, now)
        for (mark in bookmarks) if (mark.atMs in 0..total) {
            val middle = Offset(x(mark.atMs), center.y)
            fun diamond(color: Color, half: Float) = rotate(45f, middle) {
                drawRect(color, middle - Offset(half, half), Size(half * 2, half * 2))
            }
            diamond(Metal.Canvas, 6.dp.toPx())
            diamond(Metal.Amber, 4.dp.toPx())
        }
        drawCircle(Metal.Text, 7.dp.toPx(), Offset(now, center.y))
    }
}

/** A sentence in the place of the video, with something to do about it. */
@Composable
fun Message(text: String, button: String, onTap: () -> Unit) = Column(
    Modifier.padding(24.dp).widthIn(max = 420.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally,
) {
    Text(text, style = Metal.Body, textAlign = TextAlign.Center)
    MetalButton(button, onTap = onTap)
}
