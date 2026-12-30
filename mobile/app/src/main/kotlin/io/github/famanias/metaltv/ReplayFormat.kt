package io.github.famanias.metaltv

import kotlin.math.roundToInt

/** Bits per second of the picture. */
val RecordOptions.pictureBits: Int
    get() = (if (height >= 1080) 8_000_000 else 5_000_000).let { if (fps > 30) it * 3 / 2 else it }

/** Bits per second of each sound track. */
const val SOUND_BITS = 128_000
const val SOUND_RATE = 48_000

/** Samples in one packet of AAC. */
const val SOUND_PACKET = 1024

/** More than the clip's length, because it starts with a whole picture, and saving takes a moment. */
private const val EXTRA_SECONDS = 2

val RecordOptions.keepUs: Long get() = (seconds + EXTRA_SECONDS) * 1_000_000L

/** A tenth more than the bits per second, because the encoder doesn't keep to them exactly. */
fun RecordOptions.replayBytes(soundTracks: Int): Int =
    ((pictureBits.toLong() + soundTracks * SOUND_BITS) / 8 * (seconds + EXTRA_SECONDS) * 11 / 10).toInt()

fun RecordOptions.replaySamples(soundTracks: Int): Int =
    (seconds + EXTRA_SECONDS) * (fps + soundTracks * (SOUND_RATE / SOUND_PACKET + 1)) * 5 / 4

/**
 * The picture's size for a screen of [width] by [height], in the same shape. Smaller than [short] if
 * the phone's encoder can't do that with a long screen. Null if it can't do any.
 */
fun pictureSize(width: Int, height: Int, short: Int, can: (Int, Int) -> Boolean): Pair<Int, Int>? {
    if (width <= 0 || height <= 0) return null
    var want = minOf(short, width, height)
    while (want >= 240) {
        val scale = want.toDouble() / minOf(width, height)
        // Encoders want even numbers, and many a multiple of 8.
        fun fit(side: Int) = ((side * scale) / 8).roundToInt() * 8
        val size = fit(width) to fit(height)
        if (can(size.first, size.second)) return size
        want -= 40
    }
    return null
}
