package io.github.famanias.metaltv

import android.content.Context
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.opengl.GLES20
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Effect
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.audio.ChannelMixingAudioProcessor
import androidx.media3.common.audio.ChannelMixingMatrix
import androidx.media3.common.util.Clock
import androidx.media3.common.util.GlProgram
import androidx.media3.common.util.GlUtil
import androidx.media3.common.util.Size
import androidx.media3.common.util.UnstableApi
import androidx.media3.common.GlObjectsProvider
import androidx.media3.common.GlTextureInfo
import androidx.media3.common.VideoFrameProcessingException
import androidx.media3.effect.BaseGlShaderProgram
import androidx.media3.effect.Crop
import androidx.media3.effect.GlEffect
import androidx.media3.effect.GlShaderProgram
import androidx.media3.effect.Presentation
import androidx.media3.exoplayer.drm.DrmSessionManagerProvider
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy
import androidx.media3.extractor.DefaultExtractorsFactory
import androidx.media3.extractor.DiscardingTrackOutput
import androidx.media3.extractor.Extractor
import androidx.media3.extractor.ExtractorOutput
import androidx.media3.extractor.ExtractorsFactory
import androidx.media3.extractor.ForwardingExtractor
import androidx.media3.extractor.SeekMap
import androidx.media3.extractor.TrackOutput
import androidx.media3.transformer.AudioEncoderSettings
import androidx.media3.transformer.Composition
import androidx.media3.transformer.CompositionPlayer
import androidx.media3.transformer.DefaultDecoderFactory
import androidx.media3.transformer.DefaultEncoderFactory
import androidx.media3.transformer.EditedMediaItem
import androidx.media3.transformer.EditedMediaItemSequence
import androidx.media3.transformer.Effects
import androidx.media3.transformer.ExoPlayerAssetLoader
import androidx.media3.transformer.ExportException
import androidx.media3.transformer.ExportResult
import androidx.media3.transformer.ProgressHolder
import androidx.media3.transformer.Transformer
import androidx.media3.transformer.VideoEncoderSettings
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.time.DateTimeException
import java.time.Instant
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.floor

/** Of a video file. The size is as it's shown, so with its rotation applied. */
data class VideoFacts(val width: Int, val height: Int, val durationMs: Long, val sounds: Int, val fps: Int? = null, val madeAt: Instant? = null)

/** As Android gives it: 20261230T093800.000Z. Cameras that don't know the date write one from 1904. */
internal fun instantOf(date: String): Instant? = try {
    DateTimeFormatter.ofPattern("yyyyMMdd'T'HHmmss.SSSX", Locale.ROOT).parse(date, Instant::from).takeIf { it.isAfter(Instant.parse("1990-01-01T00:00:00Z")) }
} catch (_: DateTimeException) {
    null
}

/** Null if it isn't a video this phone can read. */
fun videoFacts(context: Context, video: Uri): VideoFacts? {
    val about = MediaMetadataRetriever()
    val inside = MediaExtractor()
    try {
        about.setDataSource(context, video)
        fun number(key: Int) = about.extractMetadata(key)?.toLongOrNull()
        val width = number(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toInt() ?: return null
        val height = number(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toInt() ?: return null
        val length = number(MediaMetadataRetriever.METADATA_KEY_DURATION) ?: return null
        inside.setDataSource(context, video, null)
        val tracks = (0 until inside.trackCount).map(inside::getTrackFormat)
        fun of(type: String) = tracks.filter { it.getString(MediaFormat.KEY_MIME).orEmpty().startsWith(type) }
        val fps = of("video/").firstOrNull()?.let { if (it.containsKey(MediaFormat.KEY_FRAME_RATE)) it.getInteger(MediaFormat.KEY_FRAME_RATE) else null }
        val turned = (number(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION) ?: 0L) % 180 != 0L
        if (width <= 0 || height <= 0 || length <= 0) return null
        return VideoFacts(
            if (turned) height else width, if (turned) width else height, length, of("audio/").size,
            fps?.takeIf { it in 1..240 }, about.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DATE)?.let(::instantOf),
        )
    } catch (_: Exception) { // Whatever a broken file makes the phone's own reader throw.
        return null
    } finally {
        about.release()
        inside.release()
    }
}

/** Every video in [movie]. Off the main thread: it reads the files. */
fun factsOf(context: Context, movie: Movie): Map<String, VideoFacts> = movie.pieces.map { it.video }.distinct().associateWith {
    videoFacts(context, Uri.parse(it)) ?: throw CannotMake("This phone can't read the video.")
}

/**
 * [movie] for a [previewPlayer], which shows the same thing that [makeVideo] makes. [short] is the shorter side: fewer pixels play more smoothly. All
 * frames stay in, because the player only ends once it has shown the last one it was given.
 */
@UnstableApi
fun previewOf(movie: Movie, facts: Map<String, VideoFacts>, short: Int) = compositionOf(movie, facts, short, null)

/**
 * The player for [previewOf]. Release it when the preview closes. The last setting is for a
 * fault that stops it for good near the end of a piece: github.com/androidx/media/issues/3453. Media3
 * plans to make it the default.
 */
@UnstableApi
@androidx.annotation.OptIn(androidx.media3.common.util.ExperimentalApi::class)
fun previewPlayer(context: Context): CompositionPlayer =
    CompositionPlayer.Builder(context).setMediaSourceFactory(OneSound(context)).setPerStreamMediaProgressionEnabled(true)
        .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
        .build()

/** The first piece decides the shape. Null for [fps] keeps every frame. */
@UnstableApi
@androidx.annotation.OptIn(androidx.media3.common.util.ExperimentalApi::class)
private fun compositionOf(whole: Movie, facts: Map<String, VideoFacts>, short: Int, fps: Int?): Composition {
    // More than the file has would make the clocks of picture and sound differ.
    val movie = whole.within { facts.getValue(it).durationMs }
    val pieces = movie.pieces
    if (pieces.isEmpty()) throw CannotMake("Nothing is left of this clip after the cuts.")
    val first = facts.getValue(pieces[0].video)
    val (width, height) = sizeFor(first.width, first.height, movie.crop, short)

    fun item(piece: Piece, sound: Int?) = EditedMediaItem.Builder(
        MediaItem.Builder().setUri(piece.video).setTag(Wanted(sound)).setClippingConfiguration(
            MediaItem.ClippingConfiguration.Builder().setStartPositionMs(piece.startMs).setEndPositionMs(piece.endMs).build(),
        ).build(),
    ).setDurationUs(facts.getValue(piece.video).durationMs * 1000)

    val picture = EditedMediaItemSequence.Builder(setOf(C.TRACK_TYPE_VIDEO))
    for (piece in pieces) {
        val fact = facts.getValue(piece.video)
        val effects = buildList<Effect> {
            // First, on the video's own picture, so nothing made from it can show what's hidden.
            add(Cover(piece.hidden, movie.areas, fps))
            if (movie.crop != CropTo.Original) {
                val (w, h) = shown(movie.crop, fact.width.toFloat() / fact.height)
                val left = -1 + 2 * (1 - w) * movie.cropAt
                val top = 1 - 2 * (1 - h) * movie.cropAt
                add(Crop(left, left + 2 * w, top - 2 * h, top))
            }
            add(Presentation.createForWidthAndHeight(width, height, Presentation.LAYOUT_SCALE_TO_FIT))
        }
        picture.addItem(item(piece, null).setRemoveAudio(true).setEffects(Effects(emptyList(), effects)).build())
    }
    // One sequence for each sound that plays at the same time. They're mixed together.
    val sounds = pieces.map { piece -> piece.sounds.filter { it.stream < facts.getValue(piece.video).sounds && it.gain > 0f } }
    val mixed = (0 until (sounds.maxOfOrNull { it.size } ?: 0)).map { n ->
        val sequence = EditedMediaItemSequence.Builder(setOf(C.TRACK_TYPE_AUDIO))
        for ((i, piece) in pieces.withIndex()) {
            val sound = sounds[i].getOrNull(n)
            if (sound == null) sequence.addGap((piece.endMs - piece.startMs) * 1000)
            else sequence.addItem(item(piece, sound.stream).setRemoveVideo(true).setEffects(Effects(listOf(loudness(sound.gain)), emptyList())).build())
        }
        sequence.build()
    }
    return Composition.Builder(listOf(picture.build()) + mixed).setHdrMode(Composition.HDR_MODE_TONE_MAP_HDR_TO_SDR_USING_OPEN_GL).build()
}

/** Everything comes out as stereo, so that tracks with one side and with two can be mixed. */
@UnstableApi
private fun loudness(gain: Float) = ChannelMixingAudioProcessor().apply {
    for (channels in 1..6) {
        val matrix = if (channels <= 2) ChannelMixingMatrix.createForConstantGain(channels, 2) else ChannelMixingMatrix.createForConstantPower(channels, 2)
        putChannelMixingMatrix(matrix.scaleBy(gain))
    }
}

/** The number of the sound to read. None if null. */
private data class Wanted(val sound: Int?)

/**
 * Reads the one sound track that [makeVideo] or [previewOf] asks for and none of the others: Media3 itself would
 * pick one, and what's muted must never even be read.
 */
@UnstableApi
class OneSound(private val context: Context) : MediaSource.Factory {
    override fun setDrmSessionManagerProvider(provider: DrmSessionManagerProvider) = this
    override fun setLoadErrorHandlingPolicy(policy: LoadErrorHandlingPolicy) = this
    override fun getSupportedTypes() = intArrayOf(C.CONTENT_TYPE_OTHER)

    @androidx.annotation.OptIn(androidx.media3.common.util.ExperimentalApi::class)
    override fun createMediaSource(item: MediaItem): MediaSource {
        val wanted = item.localConfiguration?.tag as Wanted
        val readers = ExtractorsFactory { DefaultExtractorsFactory().createExtractors().map { OneSoundReader(it, wanted.sound) }.toTypedArray() }
        return DefaultMediaSourceFactory(context, readers).setEnableClippingInMediaPeriod(true).createMediaSource(item)
    }
}

@UnstableApi
private class OneSoundReader(reader: Extractor, private val sound: Int?) : ForwardingExtractor(reader) {
    override fun init(output: ExtractorOutput) = super.init(object : ExtractorOutput {
        private val sounds = mutableListOf<Int>()

        override fun track(id: Int, type: Int): TrackOutput {
            if (type == C.TRACK_TYPE_AUDIO) {
                if (id !in sounds) sounds += id
                if (sounds.indexOf(id) != sound) return DiscardingTrackOutput()
            } else if (sound != null) return DiscardingTrackOutput()
            return output.track(id, type)
        }

        override fun endTracks() = output.endTracks()
        override fun seekMap(seekMap: SeekMap) = output.seekMap(seekMap)
    })
}

/** Paints solid boxes over the picture, and leaves out frames above [fps]. */
@UnstableApi
private class Cover(private val always: List<HiddenBox>, private val areas: List<EditArea>, private val fps: Int?) : GlEffect {
    override fun toGlShaderProgram(context: Context, useHdr: Boolean): GlShaderProgram = CoverProgram(always, areas, fps, useHdr)
}

@UnstableApi
private class CoverProgram(private val always: List<HiddenBox>, private val areas: List<EditArea>, private val fps: Int?, useHdr: Boolean) :
    BaseGlShaderProgram(useHdr, 1) {
    private val copy = try {
        GlProgram(COPY_VERTEX, COPY_FRAGMENT).apply {
            setBufferAttribute("aPosition", GlUtil.getNormalizedCoordinateBounds(), GlUtil.HOMOGENEOUS_COORDINATE_VECTOR_SIZE)
        }
    } catch (e: GlUtil.GlException) {
        throw VideoFrameProcessingException(e)
    }
    private var width = 0
    private var height = 0
    private var firstUs = C.TIME_UNSET
    private var lastSlot = -1L

    override fun configure(inputWidth: Int, inputHeight: Int): Size {
        width = inputWidth
        height = inputHeight
        return Size(inputWidth, inputHeight)
    }

    override fun queueInputFrame(provider: GlObjectsProvider, input: GlTextureInfo, timeUs: Long) {
        if (fps == null) return super.queueInputFrame(provider, input, timeUs)
        if (firstUs == C.TIME_UNSET) firstUs = timeUs
        // A quarter of a frame early still counts, so uneven frame times don't drop the wrong ones.
        val slot = floor((timeUs - firstUs) * fps / 1_000_000.0 + 0.25).toLong()
        if (slot <= lastSlot) {
            inputListener.onInputFrameProcessed(input)
            inputListener.onReadyToAcceptInputFrame()
            return
        }
        lastSlot = slot
        super.queueInputFrame(provider, input, timeUs)
    }

    override fun drawFrame(inputTexId: Int, presentationTimeUs: Long) = try {
        copy.use()
        copy.setSamplerTexIdUniform("uPicture", inputTexId, 0)
        copy.bindAttributesAndUniforms()
        GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)
        GlUtil.checkGlError()
        val ms = presentationTimeUs / 1000
        // One frame more on both sides: rather too long than a frame too short.
        val margin = 1000L / (fps ?: 30) + 1
        for (box in always + areas.filter { ms >= it.fromMs - margin && ms <= it.toMs + margin }.map { it.box }) paint(box)
    } catch (e: GlUtil.GlException) {
        throw VideoFrameProcessingException(e, presentationTimeUs)
    }

    private fun paint(box: HiddenBox) {
        val (left, top, right, bottom) = pixelsOf(box, width, height) ?: return
        GLES20.glEnable(GLES20.GL_SCISSOR_TEST)
        GLES20.glScissor(left, height - bottom, right - left, bottom - top)
        GLES20.glClearColor(0f, 0f, 0f, 1f)
        GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)
        GLES20.glDisable(GLES20.GL_SCISSOR_TEST)
        GlUtil.checkGlError()
    }

    override fun signalEndOfCurrentInputStream() {
        restart()
        super.signalEndOfCurrentInputStream()
    }

    override fun flush() {
        restart()
        super.flush()
    }

    private fun restart() {
        firstUs = C.TIME_UNSET
        lastSlot = -1
    }

    override fun release() {
        super.release()
        try {
            copy.delete()
        } catch (e: GlUtil.GlException) {
            throw VideoFrameProcessingException(e)
        }
    }
}

private const val COPY_VERTEX = """
attribute vec4 aPosition;
varying vec2 vAt;
void main() { gl_Position = aPosition; vAt = aPosition.xy * 0.5 + 0.5; }
"""
private const val COPY_FRAGMENT = """
precision highp float;
uniform sampler2D uPicture;
varying vec2 vAt;
void main() { gl_FragColor = texture2D(uPicture, vAt); }
"""

/** Left, top, right and bottom from the top left, grown to even edges because colour is stored for 2x2 pixels. */
internal fun pixelsOf(box: HiddenBox, width: Int, height: Int): List<Int>? {
    if (!(box.w > 0 && box.h > 0)) return null
    fun low(at: Float, max: Int) = (floor(at.coerceIn(0f, 1f) * max / 2.0) * 2).toInt().coerceIn(0, maxOf(0, max - 2))
    fun high(at: Float, max: Int) = (ceil(at.coerceIn(0f, 1f) * max / 2.0) * 2).toInt().coerceIn(2, maxOf(2, max))
    return listOf(low(box.x, width), low(box.y, height), high(box.x + box.w, width), high(box.y + box.h, height))
}

/** One at a time: each takes all the phone has. */
private val making = Mutex()

/**
 * Makes [movie] into an MP4 at [to]. Canceling the coroutine stops it, and [to] is only there if it
 * worked. With [maxBytes] the picture gets worse until the file fits.
 * @throws CannotMake with a sentence for the user.
 */
@androidx.annotation.OptIn(UnstableApi::class)
suspend fun makeVideo(
    context: Context, movie: Movie, quality: Quality, to: File, maxBytes: Long? = null, onProgress: (Float) -> Unit = {},
) = making.withLock {
    val facts = withContext(Dispatchers.IO) {
        to.parentFile?.mkdirs()
        factsOf(context, movie)
    }
    var aim = maxBytes
    var made = false
    try {
        for (attempt in 1..3) {
            val bitrate = bitrateFor(quality.short, quality.fps, movie.lengthMs, aim) ?: throw CannotMake(TOO_LONG)
            val chosen = if (aim == null) quality else Quality(minOf(quality.short, shortFor(bitrate)), if (bitrate < 1_500_000) minOf(quality.fps, 30) else quality.fps)
            withContext(Dispatchers.Main) { make(context, compositionOf(movie, facts, chosen.short, chosen.fps), bitrate, to, onProgress) }
            val size = to.length()
            if (maxBytes == null || size <= maxBytes) {
                made = true
                return@withLock
            }
            aim = (aim!! * 0.95 * maxBytes / size).toLong()
        }
        throw CannotMake(TOO_LONG)
    } finally {
        if (!made) to.delete()
    }
}

private const val TOO_LONG = "The video is too long to fit in a file this small. Cut it shorter first."

@UnstableApi
private suspend fun make(context: Context, composition: Composition, bitrate: Int, to: File, onProgress: (Float) -> Unit) = coroutineScope {
    val end = CompletableDeferred<Unit>()
    val encoders = DefaultEncoderFactory.Builder(context)
        .setRequestedVideoEncoderSettings(VideoEncoderSettings.Builder().setBitrate(bitrate).build())
        .setRequestedAudioEncoderSettings(AudioEncoderSettings.Builder().setBitrate(SOUND_BITRATE).build())
        .build()
    val transformer = Transformer.Builder(context)
        .setVideoMimeType(MimeTypes.VIDEO_H264)
        .setAudioMimeType(MimeTypes.AUDIO_AAC)
        .setAssetLoaderFactory(
            ExoPlayerAssetLoader.Factory(context, DefaultDecoderFactory.Builder(context).build(), Clock.DEFAULT, OneSound(context), null, null, null),
        )
        .setEncoderFactory(encoders)
        .addListener(object : Transformer.Listener {
            override fun onCompleted(composition: Composition, result: ExportResult) { end.complete(Unit) }
            override fun onError(composition: Composition, result: ExportResult, e: ExportException) {
                android.util.Log.w("MetalTv", "The video couldn't be made: ${e.errorCodeName}", e)
                end.completeExceptionally(CannotMake(sentenceFor(e)))
            }
        })
        .build()
    val watching = launch {
        val progress = ProgressHolder()
        while (true) {
            if (transformer.getProgress(progress) == Transformer.PROGRESS_STATE_AVAILABLE) onProgress(progress.progress / 100f)
            delay(250)
        }
    }
    try {
        transformer.start(composition, to.path)
        end.await()
    } finally {
        watching.cancel()
        transformer.cancel()
    }
}

@UnstableApi
private fun sentenceFor(e: ExportException): String = when {
    generateSequence<Throwable>(e) { it.cause }.any { "ENOSPC" in it.message.orEmpty() } -> "There isn't enough free space on this phone."
    e.errorCode == ExportException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED -> "This phone can't read videos of this kind."
    e.errorCode == ExportException.ERROR_CODE_IO_FILE_NOT_FOUND -> "The video isn't on this phone anymore."
    else -> "The video couldn't be made. Try again."
}
