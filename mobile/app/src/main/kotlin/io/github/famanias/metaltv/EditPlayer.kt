package io.github.famanias.metaltv

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.SurfaceTexture
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.SystemClock
import android.view.Surface
import android.view.TextureView
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.ExperimentalApi
import androidx.media3.common.util.Size
import androidx.media3.common.util.UnstableApi
import androidx.media3.transformer.CompositionPlayer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/**
 * How much the phone has to do while editing. To be set by the speed test on a Realme 9i: if the
 * preview stutters there, [SHORT] goes down first. The finished video doesn't change with these.
 */
object PreviewLimits {
    /** The shorter side of the picture, in pixels. */
    const val SHORT = 480
    /** Pictures kept for the timeline, about 30 KB each. */
    const val FRAMES = 150
    /** When it hasn't moved for this long, the preview is started again from where it was. */
    const val STUCK_MS = 3_000L
}

/** Notices when a player that should go on doesn't. */
class Stuck(private val afterMs: Long = PreviewLimits.STUCK_MS) {
    private var at = -1L
    private var since = 0L
    private var triedAt = -1L

    /** To call often with where it is, and whether it should be going on. */
    fun look(now: Long, positionMs: Long?): Result {
        if (positionMs == null || positionMs != at) {
            at = positionMs ?: -1
            since = now
            return Result.Fine
        }
        if (now - since < afterMs) return Result.Fine
        since = now
        // A new start that gets no further won't the next time either.
        if (triedAt >= 0 && positionMs - triedAt in 0..500) return Result.Hopeless
        triedAt = positionMs
        return Result.Again
    }

    /** The user went somewhere else, or there's something else to play. */
    fun forget() {
        at = -1
        triedAt = -1
    }

    enum class Result { Fine, Again, Hopeless }
}

/** A clip that's on this phone, and what's hidden in it for good. */
class EditSource(val file: File, val facts: VideoFacts, val hidden: List<HiddenBox>)

/** Plays the edited video from the files in [sources], by [Clip.id]. For the main thread. */
@androidx.annotation.OptIn(UnstableApi::class, ExperimentalApi::class)
class EditPlayer(private val context: Context, private val sources: Map<String, EditSource>, scope: CoroutineScope) :
    EditPreview, Player.Listener, TextureView.SurfaceTextureListener {
    /** Says whether it plays, and where it is if that's known. */
    var onChange: (playing: Boolean, positionMs: Long?) -> Unit = { _, _ -> }
    var onProblem: () -> Unit = {}
    private val frames = Frames(sources, scope)
    private val facts = sources.values.associate { "${Uri.fromFile(it.file)}" to it.facts }
    private var player: CompositionPlayer? = null
    private var movie: Movie? = null
    private var atMs = 0L
    private var broken = false
    private val stuck = Stuck()
    private var texture: SurfaceTexture? = null
    private var surface: Surface? = null

    override fun show(movie: Movie, atMs: Long) {
        this.movie = movie.copy(pieces = movie.pieces.map { it.copy(video = "${Uri.fromFile(sources.getValue(it.video).file)}") })
        this.atMs = atMs
        broken = false
        stuck.forget()
        load(player ?: return, player?.playWhenReady == true)
    }

    /** Also after [stop]. */
    fun start() {
        if (player != null) return
        val new = CompositionPlayer.Builder(context).setMediaSourceFactory(OneSound(context))
            .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
            .build()
        new.addListener(this)
        player = new
        load(new, play = false)
    }

    /** Gives the phone's video decoders back, for other apps and for making the video. */
    fun stop() {
        val old = player ?: return
        atMs = old.currentPosition
        player = null
        old.release()
        onChange(false, null)
    }

    private fun load(player: CompositionPlayer, play: Boolean) {
        val movie = movie ?: return
        try {
            connect(player)
            player.setComposition(previewOf(movie, facts, PreviewLimits.SHORT), atMs)
            player.playWhenReady = play
            player.prepare()
        } catch (_: CannotMake) {
            fail()
        }
    }

    private fun connect(player: CompositionPlayer) {
        val texture = texture ?: return
        val first = movie?.pieces?.firstOrNull()?.let { facts.getValue(it.video) } ?: return
        val (width, height) = sizeFor(first.width, first.height, CropTo.Original, PreviewLimits.SHORT)
        texture.setDefaultBufferSize(width, height)
        val surface = surface ?: Surface(texture).also { surface = it }
        player.setVideoSurface(surface, Size(width, height))
    }

    fun show(on: TextureView) { on.surfaceTextureListener = this }

    override fun onSurfaceTextureAvailable(new: SurfaceTexture, width: Int, height: Int) {
        texture = new
        player?.let(::connect)
    }
    override fun onSurfaceTextureSizeChanged(new: SurfaceTexture, width: Int, height: Int) {
        // Android sets it to the view's own size, which can be more than the phone can keep up with.
        player?.let(::connect)
    }
    override fun onSurfaceTextureUpdated(new: SurfaceTexture) {}
    override fun onSurfaceTextureDestroyed(old: SurfaceTexture): Boolean {
        player?.clearVideoSurface()
        surface?.release()
        surface = null
        texture = null
        return true
    }

    override fun play() {
        val player = player ?: return
        if (broken) return onProblem()
        if (player.playbackState == Player.STATE_ENDED) player.seekTo(0)
        player.play()
    }
    override fun pause() { player?.pause() }
    override fun seek(ms: Long) {
        atMs = ms
        stuck.forget()
        player?.seekTo(ms)
    }

    override fun onEvents(player: Player, events: Player.Events) {
        if (player !== this.player) return
        tick()
    }

    fun tick() {
        val player = player ?: return
        val going = !broken && player.playWhenReady && player.playbackState != Player.STATE_ENDED
        when (stuck.look(SystemClock.elapsedRealtime(), player.currentPosition.takeIf { going })) {
            Stuck.Result.Fine -> {}
            Stuck.Result.Again -> return again()
            Stuck.Result.Hopeless -> return fail()
        }
        val playing = !broken && player.playWhenReady && (player.playbackState == Player.STATE_READY || player.playbackState == Player.STATE_BUFFERING)
        // While it's paused, the user's finger decides.
        onChange(playing, player.currentPosition.takeIf { playing || player.playbackState == Player.STATE_ENDED })
    }

    private fun again() {
        android.util.Log.w("MetalTv", "The preview is stuck and starts again")
        val old = player ?: return
        atMs = old.currentPosition
        // Without telling the editor, or its button would say that it's paused.
        player = null
        old.release()
        start()
        player?.play()
    }

    override fun onPlayerError(error: PlaybackException) {
        android.util.Log.w("MetalTv", "No preview: ${error.errorCodeName}", error)
        fail()
    }

    private fun fail() {
        broken = true
        player?.pause()
        onProblem()
    }

    override fun frame(clip: String, atMs: Long) = frames.at(clip, atMs)
}

/** Small pictures of the clips for the timeline, read one after the other. */
private class Frames(private val sources: Map<String, EditSource>, private val scope: CoroutineScope) {
    private class Key(val clip: String, val ms: Long)

    /** Goes up with each new picture, so that the timeline is drawn again. */
    private var count by mutableIntStateOf(0)
    private val pictures = LinkedHashMap<String, java.util.TreeMap<Long, ImageBitmap?>>()
    private val wanted = ArrayDeque<Key>()
    private var reading = false

    fun at(clip: String, ms: Long): ImageBitmap? {
        count
        val source = sources[clip] ?: return null
        val step = maxOf(1000L, source.facts.durationMs / 60)
        val at = ms / step * step
        val there = pictures.getOrPut(clip) { java.util.TreeMap() }
        if (at in there) there[at]?.let { return it }
        else if (wanted.none { it.clip == clip && it.ms == at }) {
            wanted.addLast(Key(clip, at))
            // While trimming, the ones asked for first aren't needed anymore.
            while (wanted.size > 40) wanted.removeFirst()
            read()
        }
        // Better the wrong moment than a hole.
        return (there.headMap(at).values.lastOrNull { it != null } ?: there.tailMap(at).values.firstOrNull { it != null })
    }

    private fun read() {
        if (reading) return
        reading = true
        scope.launch {
            var open: Pair<String, MediaMetadataRetriever>? = null
            try {
                while (true) {
                    val next = wanted.removeFirstOrNull() ?: break
                    val source = sources.getValue(next.clip)
                    val picture = withContext(Dispatchers.IO) {
                        if (open?.first != next.clip) {
                            open?.second?.release()
                            open = next.clip to MediaMetadataRetriever()
                            try { open.second.setDataSource(source.file.path) } catch (_: RuntimeException) { }
                        }
                        read(open!!.second, source, next.ms)
                    }
                    if (pictures.values.sumOf { it.size } >= PreviewLimits.FRAMES) pictures.values.maxBy { it.size }.run { remove(if (next.ms > firstKey()) firstKey() else lastKey()) }
                    pictures.getValue(next.clip)[next.ms] = picture
                    count++
                }
            } finally {
                reading = false
                open?.second?.release()
            }
        }
    }

    private fun read(from: MediaMetadataRetriever, source: EditSource, ms: Long): ImageBitmap? {
        val shape = source.facts.width.toFloat() / source.facts.height
        val height = 90
        val width = (height * shape).toInt().coerceIn(16, 240)
        val whole = try {
            if (android.os.Build.VERSION.SDK_INT >= 27) from.getScaledFrameAtTime(ms * 1000, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, width, height)
            else from.getFrameAtTime(ms * 1000, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)
        } catch (_: RuntimeException) {
            null // Android's own way to say that it can't.
        } ?: return null
        val small = Bitmap.createBitmap(width, height, Bitmap.Config.RGB_565)
        val canvas = Canvas(small)
        canvas.drawBitmap(whole, null, android.graphics.Rect(0, 0, width, height), Paint(Paint.FILTER_BITMAP_FLAG))
        whole.recycle()
        val black = Paint().apply { color = Color.BLACK }
        for (box in source.hidden) box.on(width.toFloat(), height.toFloat()).let { canvas.drawRect(it.left, it.top, it.right, it.bottom, black) }
        return small.asImageBitmap()
    }
}
