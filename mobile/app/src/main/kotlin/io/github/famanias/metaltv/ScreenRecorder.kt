package io.github.famanias.metaltv

import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo.CodecCapabilities
import android.media.MediaCodecInfo.CodecProfileLevel
import android.media.MediaCodecInfo.EncoderCapabilities
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.os.Bundle
import android.os.Handler
import android.util.Log
import android.view.Surface

/**
 * The phone's screen, compressed by its video chip and put in [replay]. No picture is ever in the
 * app's own memory. Everything here runs on the thread of [handler], and [onProblem] is called there.
 */
class ScreenRecorder(
    private val projection: MediaProjection,
    private val options: RecordOptions,
    private val replay: ReplayBuffer,
    private val density: Int,
    private val handler: Handler,
    private val onProblem: (Exception) -> Unit,
) {
    private var display: VirtualDisplay? = null
    private var codec: MediaCodec? = null
    private var surface: Surface? = null
    private var screen = 0 to 0
    private var lastKeyUs = 0L
    private var askedForKey = false

    /** Null until there are pictures of the current shape. */
    @Volatile var format: MediaFormat? = null
        private set

    /** Also for when the phone is turned: a video can't change its shape, so the replay starts again. */
    fun show(width: Int, height: Int) {
        if (screen == width to height) return
        screen = width to height
        // One permission allows one virtual display, so that one stays.
        display?.surface = null
        closeCodec()
        replay.clear()
        val new = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        codec = new
        val can = new.codecInfo.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC)
        val size = pictureSize(width, height, options.height) { w, h -> can.videoCapabilities.areSizeAndRateSupported(w, h, options.fps.toDouble()) }
            ?: pictureSize(width, height, options.height, can.videoCapabilities::isSizeSupported)
            ?: throw IllegalStateException("No size for $width x $height")
        new.setCallback(Output(new), handler)
        configure(new, can, size)
        val input = new.createInputSurface()
        surface = input
        new.start()
        display?.run {
            resize(size.first, size.second, density)
            surface = input
        } ?: run {
            display = projection.createVirtualDisplay(
                "Metal TV", size.first, size.second, density, DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, input, null, null,
            ) ?: throw IllegalStateException("No virtual display")
        }
    }

    private fun configure(codec: MediaCodec, can: CodecCapabilities, size: Pair<Int, Int>) {
        fun format() = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, size.first, size.second).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, options.pictureBits)
            setInteger(MediaFormat.KEY_FRAME_RATE, options.fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            // Screens show 90 or 120 pictures a second, and would fill the replay sooner.
            setFloat(MAX_FPS, options.fps.toFloat())
            // A screen where nothing moves sends no pictures, and the clip would end too early.
            setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 100_000)
            val steady = EncoderCapabilities.BITRATE_MODE_CBR
            if (can.encoderCapabilities.isBitrateModeSupported(steady)) setInteger(MediaFormat.KEY_BITRATE_MODE, steady)
        }
        try {
            val better = format().apply { setInteger(MediaFormat.KEY_PROFILE, CodecProfileLevel.AVCProfileHigh) }
            codec.configure(better, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        } catch (e: Exception) {
            Log.w(TAG, "No high profile", e)
            codec.reset()
            codec.setCallback(Output(codec), handler)
            codec.configure(format(), null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        }
    }

    private fun closeCodec() {
        format = null
        lastKeyUs = 0
        askedForKey = false
        val old = codec
        codec = null
        runCatching { old?.stop() }
        old?.release()
        surface?.release()
        surface = null
    }

    fun close() {
        display?.release()
        display = null
        closeCodec()
    }

    /** Of one encoder. What a closed one still had to say doesn't count. */
    private inner class Output(private val mine: MediaCodec) : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {}

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
            if (mine === this@ScreenRecorder.codec) this@ScreenRecorder.format = format
        }

        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
            if (mine !== this@ScreenRecorder.codec) return
            try {
                val bytes = codec.getOutputBuffer(index)
                if (bytes != null && info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                    bytes.limit(info.offset + info.size).position(info.offset)
                    val key = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                    replay.add(0, info.presentationTimeUs, key, bytes)
                    if (key) {
                        lastKeyUs = info.presentationTimeUs
                        askedForKey = false
                    } else if (!askedForKey && info.presentationTimeUs - lastKeyUs > 1_000_000) {
                        // Encoders count pictures, not seconds, and a screen where little moves has few.
                        askedForKey = true
                        codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) })
                    }
                }
                codec.releaseOutputBuffer(index, false)
            } catch (e: IllegalStateException) {
                onProblem(e)
            }
        }

        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
            if (mine === this@ScreenRecorder.codec) onProblem(e)
        }
    }
}

/** `MediaFormat.KEY_MAX_FPS_TO_ENCODER`, which older phones know too. */
private const val MAX_FPS = "max-fps-to-encoder"

internal const val TAG = "MetalRecorder"
