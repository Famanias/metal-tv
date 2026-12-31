package io.github.famanias.metaltv

import android.content.Context
import android.content.pm.ActivityInfo
import android.net.Uri
import android.os.SystemClock
import android.util.Log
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
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.layout.layout
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.sp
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
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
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
import androidx.compose.ui.unit.Constraints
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
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.RendererCapabilities
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector
import androidx.media3.exoplayer.trackselection.ExoTrackSelection
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.roundToInt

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

/** What the screen shows of a [Player], and what it can do with it. With [cuts] it only plays those, as one video. */
@Stable
class Playback(
    private val player: Player, uri: Uri, private val wholeMs: Long, cuts: List<Cut> = emptyList(), fromMs: Long = 0,
    /** Where the videos of other clips in the cuts are, by [Clip.id]. */
    private var others: Map<String, Uri> = emptyMap(),
) : Player.Listener {
    private var cuts = cuts
    /** The user wants it to play, though it may still be loading. */
    var playing by mutableStateOf(false); private set
    var loading by mutableStateOf(false); private set
    var problem by mutableStateOf<String?>(null); private set
    var speed by mutableFloatStateOf(1f); private set
    /** Width divided by height. Null until the video says. */
    var shape by mutableStateOf<Float?>(null); private set
    private val guessedMs get() = if (cuts.isEmpty()) wholeMs else cuts.sumOf { it.endMs - it.startMs }
    var durationMs by mutableLongStateOf(guessedMs); private set
    private var playedMs by mutableLongStateOf(0)
    private var draggedTo by mutableStateOf<Long?>(null)
    val positionMs: Long get() = draggedTo ?: playedMs
    val dragging: Boolean get() = draggedTo != null
    private var uri = uri
    private var gaveUp = false

    init {
        player.addListener(this)
        load(uri, play = true, fromMs)
    }

    private fun load(from: Uri, play: Boolean, atMs: Long = now()) {
        uri = from
        gaveUp = false
        val whole = MediaItem.fromUri(from)
        val (item, at) = cuts.placeOf(atMs)
        val items = cuts.map { cut ->
            val clipping = MediaItem.ClippingConfiguration.Builder().setStartPositionMs(cut.startMs).setEndPositionMs(cut.endMs).build()
            whole.buildUpon().setUri(others[cut.clip] ?: from).setClippingConfiguration(clipping).build()
        }
        player.setMediaItems(items.ifEmpty { listOf(whole) }, item, at)
        player.playWhenReady = play
        player.prepare()
    }

    /** Where it is in all of the cuts together. */
    private fun now(): Long = cuts.take(player.currentMediaItemIndex).sumOf { it.endMs - it.startMs } + player.currentPosition.coerceAtLeast(0)

    /** Try Again. The video may be somewhere else by now. */
    fun retry(from: Uri, others: Map<String, Uri> = emptyMap()) {
        this.others = others
        load(from, play = true)
    }

    /** After its download was removed. */
    fun moveTo(from: Uri) {
        if (from != uri) load(from, player.playWhenReady)
    }

    /** After its edit was changed. It goes on at the same moment of the clip, if that's still there. */
    fun playOnly(new: List<Cut>, others: Map<String, Uri> = emptyMap()) {
        if (new == cuts) return
        val moment = cuts.sourceAt(now())
        // Without cuts it was the clip itself.
        val of = cuts.clipAt(now()) ?: new.firstOrNull { it.clip !in others }?.clip
        cuts = new
        this.others = others
        durationMs = guessedMs
        load(uri, player.playWhenReady, new.shownAt(moment, of) ?: 0)
        tick()
    }

    /** Loads a video that's on this phone, which never takes long. */
    val shouldBeQuick get() = loading && playing && (others.values + uri).all { it.scheme == "file" }

    /** It's no use to go on waiting. */
    fun giveUp() {
        gaveUp = true
        player.pause()
        problem = CANNOT_START
        playing = false
        loading = false
    }

    override fun onEvents(player: Player, events: Player.Events) {
        val state = player.playbackState
        problem = player.playerError?.let(::sentenceFor) ?: CANNOT_START.takeIf { gaveUp } ?: CANNOT_PLAY.takeIf {
            // Otherwise only the sound would play.
            player.currentTracks.containsType(C.TRACK_TYPE_VIDEO) &&
                !player.currentTracks.isTypeSupported(C.TRACK_TYPE_VIDEO, true)
        }
        if (problem != null && player.playWhenReady) player.pause()
        playing = problem == null && player.playWhenReady && (state == Player.STATE_READY || state == Player.STATE_BUFFERING)
        loading = problem == null && state == Player.STATE_BUFFERING
        speed = player.playbackParameters.speed
        durationMs = player.duration.takeIf { it != C.TIME_UNSET && cuts.isEmpty() } ?: guessedMs
        val size = player.videoSize
        if (size.width > 0 && size.height > 0) shape = size.width * size.pixelWidthHeightRatio / size.height
        tick()
    }

    fun tick() {
        playedMs = now()
    }

    fun toggle() {
        if (playing) return player.pause()
        if (player.playbackState == Player.STATE_ENDED) goTo(0)
        player.play()
    }

    fun pause() = player.pause()

    fun goTo(ms: Long) {
        val (item, at) = cuts.placeOf(ms.coerceIn(0, durationMs.coerceAtLeast(0)))
        player.seekTo(item, at)
    }

    fun skip(ms: Long) = goTo(now() + ms)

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
private const val CANNOT_START = "The video couldn't be played."

fun sentenceFor(error: PlaybackException): String {
    val cause = error.cause
    return when {
        cause is DriveError && cause.status == 404 -> "This clip isn't on Google Drive anymore."
        cause is DriveError || cause is SignedOut -> sentence(cause)
        error.errorCode == PlaybackException.ERROR_CODE_DECODING_RESOURCES_RECLAIMED -> "Another app needed the video player."
        // Something's wrong with the file (3xxx), or with playing it (4xxx).
        error.errorCode in 3000..4999 -> CANNOT_PLAY
        error.errorCode in 2000..2999 && cause != null -> sentence(cause)
        else -> CANNOT_START
    }
}

/** One player for as long as the clip is open, in full screen too, unless that one gets stuck. */
@Composable
fun rememberPlayback(newPlayer: (Context) -> Player, uri: Uri, guessedMs: Long, cuts: List<Cut> = emptyList(), others: Map<String, Uri> = emptyMap()): Playback {
    val context = LocalContext.current
    // A new player each time this changes, to go on at that time.
    var start by remember { mutableStateOf(0 to 0L) }
    val playback = remember(start) { Playback(newPlayer(context), uri, guessedMs, cuts, start.second, others) }
    LaunchedEffect(playback, cuts) { playback.playOnly(cuts, others) }
    DisposableEffect(playback) { onDispose { playback.release() } }
    LifecycleStartEffect(playback) {
        playback.comeBack()
        onStopOrDispose { playback.pause() }
    }
    val stuck = remember { Stuck(4_000) }
    LaunchedEffect(playback) {
        snapshotFlow { playback.playing }.collectLatest { playing ->
            while (playing) {
                playback.tick()
                when (stuck.look(SystemClock.elapsedRealtime(), playback.positionMs.takeIf { playback.shouldBeQuick })) {
                    Stuck.Result.Fine -> {}
                    Stuck.Result.Again -> {
                        Log.w("MetalTv", "The video doesn't start, so it gets a new player")
                        start = start.first + 1 to playback.positionMs
                    }
                    Stuck.Result.Hopeless -> playback.giveUp()
                }
                delay(50)
            }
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

/** Whether it's hidden at [ms], and a little before and after: the picture can be ahead of the clock. */
fun HiddenBox.isOn(ms: Long) = during == null || ms in during.first().ms - 300..during.last().ms + 300

/** Covers what's hidden on the PC, in the same step as drawing what's under it. */
fun Modifier.cover(boxes: List<HiddenBox>) = drawWithContent {
    drawContent()
    for (box in boxes) box.on(size.width, size.height).let { drawRect(Color.Black, it.topLeft, it.size) }
}

/**
 * The video in its real shape, or with [picture] as its shape in the middle of [shape], as large as fits. It's a TextureView because that is drawn together
 * with the boxes over it. A SurfaceView uses less power, but it's a window of its own behind the
 * app, and could be a frame ahead of the boxes while turning or resizing.
 */
@Composable
fun Video(playback: Playback, shape: Float, hidden: List<HiddenBox>, modifier: Modifier = Modifier, crop: Crop? = null, picture: Float = shape) =
    Box(modifier.background(Color.Black), Alignment.Center) {
        val (w, h) = cropSize(shape, crop?.shape ?: CropTo.Original)
        val at = crop?.at ?: 0f
        // The whole video, with what isn't kept outside of the frame.
        Layout(
            {
                Box(Modifier.fillMaxSize(), Alignment.Center) {
                    // By fractions of the picture, whichever clip is in it.
                    Box((if (picture == shape) Modifier.fillMaxSize() else Modifier.aspectRatio(picture, matchHeightConstraintsFirst = picture < shape)).cover(hidden)) {
                        key(playback) { AndroidView({ TextureView(it).also(playback::show) }, Modifier.fillMaxSize()) }
                    }
                }
            },
            Modifier.aspectRatio(shape * w / h).clipToBounds(),
        ) { content, limits ->
            val (width, height) = limits.maxWidth to limits.maxHeight
            val (allWide, allHigh) = (width / w).roundToInt() to (height / h).roundToInt()
            val video = content.single().measure(Constraints.fixed(allWide, allHigh))
            layout(width, height) { video.place(((width - allWide) * at).roundToInt(), ((height - allHigh) * at).roundToInt()) }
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
fun FullScreenControls(playback: Playback, moments: List<Moment>, modifier: Modifier, onLeave: () -> Unit) {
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
                playback, moments, full = true, onFull = onLeave, onChoosing = { choosing = it },
                modifier = Modifier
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
    moments: List<Moment>,
    full: Boolean,
    onFull: () -> Unit,
    /** Opens a bookmark to change. */
    onBookmark: ((Moment) -> Unit)? = null,
    onChoosing: (Boolean) -> Unit = {},
    modifier: Modifier = Modifier,
) = Column(modifier) {
    Timeline(playback, moments, onBookmark)
    // Play is in the middle, unless large text needs the room. The time is beside it, or above it on a narrow screen.
    Layout({
        Text(
            buildAnnotatedString {
                append(formatDuration(playback.positionMs / 1000.0))
                withStyle(SpanStyle(Metal.TextSecondary)) { append(" / ${formatDuration(playback.durationMs / 1000.0)}") }
            },
            Modifier.padding(start = Metal.Margin), style = Metal.Numbers,
        )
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
    }) { (time, main, side), room ->
        val free = room.copy(minWidth = 0, minHeight = 0)
        val end = side.measure(free)
        val middle = main.measure(free)
        val said = time.measure(free)
        val endX = room.maxWidth - end.width
        val middleX = minOf((room.maxWidth - middle.width) / 2, endX - middle.width)
        val beside = said.width + 8.dp.roundToPx() <= middleX
        val top = if (beside) 0 else said.height
        val height = maxOf(end.height, middle.height)
        layout(room.maxWidth, top + height) {
            said.place(0, if (beside) (height - said.height) / 2 else 0)
            middle.place(middleX, top + (height - middle.height) / 2)
            end.place(endX, top + (height - end.height) / 2)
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
                trailingIcon = { if (speed == playback.speed) MetalIcon(R.drawable.ic_check, null, Metal.Amber, 20.dp) },
            )
        }
    }
}

/** The mark a tap means, if one is close enough. [x] and [width] are along the timeline, in any unit. */
fun markAt(x: Float, width: Float, reach: Float, durationMs: Long, marks: List<MomentMark>): MomentMark? =
    marks.minByOrNull { abs(it.atMs * width / durationMs - x) }?.takeIf { abs(it.atMs * width / durationMs - x) <= reach }

/** Tapping a mark goes to its first Moment, and then to the next one each time. */
fun MomentMark.next(positionMs: Long): Moment = moments.firstOrNull { it.atMs > positionMs } ?: moments.first()

/** How long after a Moment its name is shown. */
private const val NAMED_MS = 2_500

private val Badge = 13.dp

/** The timeline, with the name of the Moment that's playing above it. */
@Composable
fun Timeline(playback: Playback, moments: List<Moment>, onBookmark: ((Moment) -> Unit)? = null) = BoxWithConstraints {
    val total = playback.durationMs
    val room = maxWidth - Metal.Margin * 2
    val marks = remember(moments, total, room) { markMoments(moments, total, room.value, Badge.value * 2 - 2) }
    val now = playback.positionMs
    val playing = marks.flatMap { it.moments }.lastOrNull { now - it.atMs in 0..NAMED_MS }
    Column {
        // Always there, or the page would jump.
        if (marks.isNotEmpty()) Box(Modifier.fillMaxWidth().padding(horizontal = Metal.Margin).heightIn(min = 40.dp), Alignment.BottomStart) {
            if (playing != null) MomentName(playing, Modifier.layout { box, limits ->
                val name = box.measure(limits.copy(minWidth = 0))
                val middle = (limits.maxWidth * (playing.atMs.toFloat() / total)).toInt()
                layout(limits.maxWidth, name.height) { name.place((middle - name.width / 2).coerceIn(0, (limits.maxWidth - name.width).coerceAtLeast(0)), 0) }
            }, onBookmark?.takeIf { playing.isBookmark }?.let { change -> { change(playing) } })
        }
        TimelineBar(playback, marks, playing, onBookmark)
        if (marks.isNotEmpty()) Spacer(Modifier.height(6.dp))
    }
}

/** `3K 01:32`. With [onChange] it's a bookmark that can be tapped to change it. */
@Composable
private fun MomentName(moment: Moment, modifier: Modifier, onChange: (() -> Unit)?) = Row(
    modifier.clip(RoundedCornerShape(6.dp)).background(Metal.Control)
        .then(if (onChange != null) Modifier.clickable(onClickLabel = "Rename or remove", role = Role.Button, onClick = onChange) else Modifier)
        .padding(horizontal = 9.dp, vertical = 3.dp),
    Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
) {
    val name = if (moment.isBookmark || moment.icon is MomentIcon.Steal) moment.name else moment.icon.short
    Text(name, Modifier.weight(1f, fill = false), style = Metal.Small.copy(color = Metal.Amber, fontWeight = Metal.Title.fontWeight), maxLines = 1, overflow = TextOverflow.Ellipsis)
    Text(formatDuration(moment.atMs / 1000.0), style = Metal.Numbers.copy(fontSize = 12.sp, color = Metal.TextSecondary))
    if (onChange != null) MetalIcon(R.drawable.ic_edit, null, size = 14.dp)
}

@Composable
private fun TimelineBar(playback: Playback, marks: List<MomentMark>, playing: Moment?, onBookmark: ((Moment) -> Unit)?) {
    val total = playback.durationMs
    val text = rememberTextMeasurer()
    val change by rememberUpdatedState(onBookmark)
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
                customActions = marks.flatMap { it.moments }.flatMap { moment ->
                    val at = "${moment.name} at ${formatDuration(moment.atMs / 1000.0)}"
                    listOfNotNull(
                        CustomAccessibilityAction("Go to $at") { playback.goTo(moment.atMs); true },
                        change?.takeIf { moment.isBookmark }?.let { CustomAccessibilityAction("Change $at") { it(moment); true } },
                    )
                }
            }
            .pointerInput(playback, marks) {
                val side = Metal.Margin.toPx()
                fun mark(x: Float) = markAt(x - side, size.width - 2 * side, 18.dp.toPx(), playback.durationMs, marks)
                detectTapGestures(
                    onLongPress = { hold -> mark(hold.x)?.moments?.firstOrNull { it.isBookmark }?.let { change?.invoke(it) } },
                ) { tap ->
                    playback.goTo(mark(tap.x)?.next(playback.positionMs)?.atMs ?: ((tap.x - side) / (size.width - 2 * side) * playback.durationMs).toLong())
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
        // Under the badges: the one it's at is amber, and can still be read.
        drawCircle(Metal.Text, 7.dp.toPx(), Offset(now, center.y))
        for (mark in marks) drawMoment(mark.icon, Offset(x(mark.atMs), center.y), Badge.toPx(), playing in mark.moments, text)
    }
}

/** A sentence in the place of the video, with something to do about it. */
@Composable
fun VideoMessage(text: String, button: String, onTap: () -> Unit) = Column(
    Modifier.padding(24.dp).widthIn(max = 420.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally,
) {
    Text(text, style = Metal.Body, textAlign = TextAlign.Center)
    MetalButton(button, onTap = onTap)
}
