package io.github.famanias.metaltv

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.AudioTimestamp
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaRecorder
import android.media.projection.MediaProjection
import android.os.Build
import android.os.Process
import android.util.Log
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread
import kotlin.math.abs

/**
 * The game's sound and the microphone, compressed and put in [replay] from track 1 on. With both,
 * there's a mix of them first, as in the PC's clips. What can't be recorded is left out.
 */
class SoundRecorder private constructor(private val replay: ReplayBuffer, private val game: AudioRecord?, private val mic: AudioRecord?) {
    /** What each track has, in order, as [Track.kind]. */
    val kinds: List<String> = kindsOf(game != null, mic != null)
    private val formats = arrayOfNulls<MediaFormat>(kinds.size)
    @Volatile private var running = true
    private var worker: Thread? = null

    /** Null until every track has one. */
    fun formats(): List<MediaFormat>? = synchronized(formats) { formats.filterNotNull().takeIf { it.size == kinds.size } }

    private fun start() {
        worker = thread(name = "sound") {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            try {
                record()
            } catch (e: Exception) {
                // The picture goes on without sound.
                Log.w(TAG, "Sound stopped", e)
            }
        }
    }

    fun close() {
        running = false
        // Ends a read that waits for sound.
        for (one in listOfNotNull(game, mic)) runCatching { one.stop() }
        worker?.join(2_000)
        game?.release()
        mic?.release()
    }

    private fun record() {
        val main = game ?: mic ?: return
        val channels = 2
        val fromMain = ShortArray(SOUND_PACKET * main.channelCount)
        val fromMic = MicQueue()
        val sound = ShortArray(SOUND_PACKET * channels)
        val voice = ShortArray(SOUND_PACKET * channels)
        val mixed = ShortArray(SOUND_PACKET * channels)
        val encoders = ArrayList<Encoder>()
        try {
            for (i in kinds.indices) encoders += Encoder(i)
            main.startRecording()
            if (main !== mic) mic?.startRecording()
            val clock = SoundClock(SOUND_RATE)
            val stamp = AudioTimestamp()
            var done = 0L
            while (running) {
                val got = main.read(fromMain, 0, fromMain.size)
                if (got < 0) throw IllegalStateException("Reading sound: $got")
                if (got < fromMain.size) continue // Only when it's being stopped.
                val known = main.getTimestamp(stamp, AudioTimestamp.TIMEBASE_MONOTONIC) == AudioRecord.SUCCESS
                val said = if (known) stamp.nanoTime / 1000 + (done - stamp.framePosition) * 1_000_000 / SOUND_RATE else null
                val timeUs = clock.next(said, System.nanoTime() / 1000, SOUND_PACKET)
                done += SOUND_PACKET
                spread(fromMain, main.channelCount, sound)
                if (game != null && mic != null) {
                    fromMic.read(mic, voice)
                    mix(sound, voice, mixed)
                    encoders[0].encode(mixed, timeUs)
                    encoders[1].encode(sound, timeUs)
                    encoders[2].encode(voice, timeUs)
                } else encoders[0].encode(sound, timeUs)
            }
        } finally {
            encoders.forEach { it.close() }
        }
    }

    /** The microphone has its own clock, so it's read without waiting, and what piles up is dropped. */
    private class MicQueue {
        private val waiting = ShortArray(SOUND_PACKET * 8)
        private var count = 0

        fun read(mic: AudioRecord, to: ShortArray) {
            while (count < waiting.size) {
                val got = mic.read(waiting, count, waiting.size - count, AudioRecord.READ_NON_BLOCKING)
                if (got <= 0) break
                count += got
            }
            val most = SOUND_PACKET * 4
            if (count > most) drop(count - SOUND_PACKET * 2)
            val used = minOf(count, SOUND_PACKET)
            for (i in 0 until SOUND_PACKET) {
                val one = if (i < used) waiting[i] else 0
                to[2 * i] = one
                to[2 * i + 1] = one
            }
            drop(used)
        }

        private fun drop(some: Int) {
            waiting.copyInto(waiting, 0, some, count)
            count -= some
        }
    }

    private inner class Encoder(private val index: Int) {
        private val info = MediaCodec.BufferInfo()
        private val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC).apply {
            val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, SOUND_RATE, 2)
            format.setInteger(MediaFormat.KEY_BIT_RATE, SOUND_BITS)
            format.setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
            format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, SOUND_PACKET * 4)
            configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            start()
        }

        fun encode(samples: ShortArray, timeUs: Long) {
            val input = codec.dequeueInputBuffer(20_000)
            if (input >= 0) {
                val bytes: ByteBuffer = codec.getInputBuffer(input)!!
                bytes.clear()
                bytes.order(ByteOrder.nativeOrder()).asShortBuffer().put(samples)
                codec.queueInputBuffer(input, 0, samples.size * 2, timeUs, 0)
            }
            while (true) {
                val output = codec.dequeueOutputBuffer(info, 0)
                if (output == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) synchronized(formats) { formats[index] = codec.outputFormat }
                else if (output >= 0) {
                    if (info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                        val bytes = codec.getOutputBuffer(output)!!
                        bytes.limit(info.offset + info.size).position(info.offset)
                        replay.add(index + 1, info.presentationTimeUs, true, bytes)
                    }
                    codec.releaseOutputBuffer(output, false)
                } else return
            }
        }

        fun close() {
            runCatching { codec.stop() }
            codec.release()
        }
    }

    companion object {
        fun allowed(context: Context) = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

        /** How many tracks [open] can come to at most. */
        fun most(options: RecordOptions) = if (options.microphone) 3 else 1

        /** Without the permission, or if the phone can't, there's no sound. That's no reason not to record. */
        fun open(context: Context, projection: MediaProjection, options: RecordOptions, replay: ReplayBuffer): SoundRecorder? {
            if (!allowed(context)) return null
            val game = if (Build.VERSION.SDK_INT >= 29) ready { gameSound(projection) } else null
            val mic = if (options.microphone) ready { microphone() } else null
            if (game == null && mic == null) return null
            return SoundRecorder(replay, game, mic).apply { start() }
        }

        private fun ready(open: () -> AudioRecord): AudioRecord? = try {
            open().let { if (it.state == AudioRecord.STATE_INITIALIZED) it else { it.release(); null } }
        } catch (e: Exception) {
            Log.w(TAG, "No sound from one source", e)
            null
        }

        private fun format(channels: Int) = AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(SOUND_RATE)
            .setChannelMask(channels).build()

        @SuppressLint("MissingPermission", "NewApi") // Both are checked in [open].
        private fun gameSound(projection: MediaProjection): AudioRecord {
            val what = AudioPlaybackCaptureConfiguration.Builder(projection)
                .addMatchingUsage(AudioAttributes.USAGE_GAME)
                .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                .build()
            return AudioRecord.Builder().setAudioFormat(format(AudioFormat.CHANNEL_IN_STEREO)).setBufferSizeInBytes(SOUND_PACKET * 4 * 8)
                .setAudioPlaybackCaptureConfig(what).build()
        }

        @SuppressLint("MissingPermission")
        private fun microphone(): AudioRecord =
            AudioRecord.Builder().setAudioSource(MediaRecorder.AudioSource.MIC).setAudioFormat(format(AudioFormat.CHANNEL_IN_MONO))
                .setBufferSizeInBytes(SOUND_PACKET * 2 * 8).build()
    }
}

/** The mix comes first, because most players only play the first track. */
fun kindsOf(game: Boolean, mic: Boolean): List<String> = when {
    game && mic -> listOf("mix", "game", "mic")
    game || mic -> listOf("mix")
    else -> emptyList()
}

/**
 * The time of each packet of sound, on the clock that the pictures use. The phone's own times jump
 * around a little, and packets have to follow each other evenly. All in microseconds.
 */
class SoundClock(private val rate: Int) {
    private var next: Long? = null

    /** [said] is what the phone says the packet's first sample was heard, and [now] is when it was read. */
    fun next(said: Long?, now: Long, samples: Int): Long {
        val length = samples * 1_000_000L / rate
        // Some phones say nonsense.
        val heard = said?.takeIf { abs(now - length - it) < 500_000 } ?: (now - length)
        val even = next
        val time = when {
            even == null -> heard
            heard - even > 80_000 -> heard // Something was lost.
            // Never back, but slowly closer.
            else -> even + (heard - even).coerceIn(-length / 2, length / 2) / 32
        }
        next = time + length
        return time
    }
}

/** Mono becomes stereo. */
fun spread(from: ShortArray, channels: Int, to: ShortArray) {
    if (channels == 2) from.copyInto(to) else for (i in from.indices) { to[2 * i] = from[i]; to[2 * i + 1] = from[i] }
}

fun mix(a: ShortArray, b: ShortArray, to: ShortArray) {
    for (i in to.indices) to[i] = (a[i] + b[i]).coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt()).toShort()
}
