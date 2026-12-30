package io.github.famanias.metaltv

import java.nio.ByteBuffer

/**
 * The last seconds of a game, compressed, in one block of memory that never grows. The oldest go
 * when there's no room or when they're older than [keepUs]. Track 0 is the picture. The encoders'
 * threads add to it while another one saves a clip.
 */
@Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN") // Only Java's Object can wait.
class ReplayBuffer(bytes: Int, private val maxSamples: Int, private val keepUs: Long) {
    private val data = ByteBuffer.allocateDirect(bytes)
    private val at = IntArray(maxSamples)
    private val size = IntArray(maxSamples)
    private val time = LongArray(maxSamples)
    private val track = ByteArray(maxSamples)
    private val key = BooleanArray(maxSamples)

    // Samples are counted from the start of the recording. What one has is at its number modulo [maxSamples].
    private var first = 0L
    private var next = 0L

    /** The whole pictures, oldest first, as a ring of its own. */
    private val keys = LongArray(maxSamples)
    private var firstKey = 0L
    private var nextKey = 0L

    /** From here on nothing may be overwritten, because it's being saved. */
    private var pinned = Long.MAX_VALUE
    /** A picture is missing, so the ones after it are useless until the next whole one. */
    private var broken = true

    /** A part of the replay, from [startUs] to [endUs]. It stays there until [release]. */
    class Clip internal constructor(internal val from: Long, internal val until: Long, internal val firstPicture: Long, val startUs: Long, val endUs: Long, val bytes: Long)

    private fun slot(sample: Long) = (sample % maxSamples).toInt()

    /** Where [length] bytes fit now, or -1. */
    private fun room(length: Int): Int {
        if (next == first) return if (length <= data.capacity()) 0 else -1
        if (next - first == maxSamples.toLong()) return -1
        val head = at[slot(first)]
        val tail = slot(next - 1).let { at[it] + size[it] }
        return when {
            tail <= head -> if (length <= head - tail) tail else -1
            length <= data.capacity() - tail -> tail
            length <= head -> 0
            else -> -1
        }
    }

    /** Copies what's between the position and the limit of [from]. False if it had to be left out. */
    @Synchronized
    fun add(track: Int, timeUs: Long, key: Boolean, from: ByteBuffer): Boolean {
        val length = from.remaining()
        if (length == 0) return false
        val picture = track == 0
        if (picture && broken && !key) return false
        val old = timeUs - keepUs
        // While nothing moves, an old picture is still what's on the screen. So it goes when the next whole one is old too.
        while (nextKey - firstKey > 1 && time[slot(keys[slot(firstKey + 1)])] <= old) firstKey++
        val needed = if (firstKey < nextKey) keys[slot(firstKey)] else next
        while (first < needed && first < pinned && time[slot(first)] < old) first++
        var place = room(length)
        while (place < 0 && first < next && first < pinned) {
            first++
            place = room(length)
        }
        if (place < 0) {
            if (picture) broken = true
            return false
        }
        if (picture) broken = false
        while (firstKey < nextKey && keys[slot(firstKey)] < first) firstKey++
        if (picture && key) keys[slot(nextKey++)] = next
        data.limit(place + length).position(place)
        data.put(from)
        data.clear()
        val slot = slot(next++)
        at[slot] = place
        size[slot] = length
        time[slot] = timeUs
        this.track[slot] = track.toByte()
        this.key[slot] = key
        return true
    }

    /** The last [lengthUs] until [nowUs], or a little more, because it has to start with a whole picture. Null if there's nothing yet. */
    @Synchronized
    fun pin(lengthUs: Long, nowUs: Long = 0): Clip? {
        check(pinned == Long.MAX_VALUE) { "Only one clip at a time" }
        var last = next - 1
        while (last >= first && track[slot(last)] != 0.toByte()) last--
        if (last < first) return null
        // The encoder is always a little behind. If it's more than that, nothing moved on the screen.
        val endUs = time[slot(last)].let { if (nowUs - it > STILL) nowUs else it }
        var start = -1L
        for (i in last downTo first) {
            if (track[slot(i)] != 0.toByte() || !key[slot(i)]) continue
            start = i
            if (time[slot(i)] <= endUs - lengthUs) break
        }
        if (start < 0) return null
        // After a still screen, the last picture from before the start is what was on it.
        val startUs = time[slot(start)].let { if (it < endUs - lengthUs - 2 * STILL) endUs - lengthUs else it }
        // Sound is often encoded sooner than the picture of the same moment.
        var from = start
        for (i in first until start) if (track[slot(i)] != 0.toByte() && time[slot(i)] >= startUs) { from = i; break }
        var bytes = 0L
        for (i in from until next) bytes += size[slot(i)]
        pinned = from
        return Clip(from, next, start, startUs, endUs, bytes)
    }

    /** In the order they came, without copying. [use] must not keep the bytes. */
    fun read(clip: Clip, use: (track: Int, timeUs: Long, key: Boolean, bytes: ByteBuffer) -> Unit) {
        val view = data.duplicate()
        var last = clip.startUs - TICK
        for (i in clip.from until clip.until) {
            // No lock: it's pinned, so nothing changes these.
            val slot = slot(i)
            val picture = track[slot] == 0.toByte()
            if (if (picture) i < clip.firstPicture else time[slot] < clip.startUs) continue
            // Older pictures are only there because the next ones build on them, so they pass at once.
            val timeUs = if (picture) maxOf(time[slot], last + TICK).also { last = it } else time[slot]
            view.clear()
            view.limit(at[slot] + size[slot]).position(at[slot])
            use(track[slot].toInt(), timeUs, key[slot], view.slice())
        }
    }

    @Synchronized
    fun release() {
        pinned = Long.MAX_VALUE
        (this as Object).notifyAll()
    }

    /** For when the picture gets another shape. Waits for a clip that is being saved. */
    @Synchronized
    fun clear() {
        while (pinned != Long.MAX_VALUE) (this as Object).wait()
        first = next
        firstKey = nextKey
        broken = true
    }

    private companion object {
        /** Without a new picture for this long, the screen is still. In microseconds. */
        const val STILL = 1_000_000L
        /** The shortest time between two pictures that every player accepts. */
        const val TICK = 1_000L
    }
}
