package io.github.famanias.metaltv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.util.Random
import kotlin.concurrent.thread

class ReplayBufferTest {
    private data class Sample(val track: Int, val timeUs: Long, val key: Boolean, val bytes: List<Byte>)

    private fun ReplayBuffer.put(track: Int, ms: Long, size: Int, key: Boolean = track != 0, fill: Int = ms.toInt()) =
        add(track, ms * 1000, key, ByteBuffer.wrap(ByteArray(size) { fill.toByte() }))

    private fun ReplayBuffer.get(clip: ReplayBuffer.Clip): List<Sample> {
        val all = mutableListOf<Sample>()
        read(clip) { track, timeUs, key, bytes -> all += Sample(track, timeUs, key, ByteArray(bytes.remaining()).also(bytes::get).toList()) }
        return all
    }

    /** Ten pictures a second, a whole one each second. */
    private fun ReplayBuffer.play(fromMs: Long, toMs: Long, size: Int = 100) {
        for (ms in fromMs until toMs step 100) put(0, ms, size, key = ms % 1000 == 0L)
    }

    @Test fun `a clip starts with a whole picture and has at least the length`() {
        val replay = ReplayBuffer(1 shl 20, 10_000, 7_000_000)
        replay.play(0, 60_500)
        val clip = replay.pin(5_000_000)!!
        val got = replay.get(clip)
        assertTrue(got.first().key)
        // The last picture is at 60.4 s, so 55 s is the last whole one that is early enough.
        assertEquals(55_000_000L, got.first().timeUs)
        assertEquals(60_400_000L, got.last().timeUs)
        assertEquals(55, got.size)
    }

    @Test fun `early on there's less, and nothing before the first whole picture`() {
        val replay = ReplayBuffer(1 shl 20, 1000, 7_000_000)
        assertNull(replay.pin(5_000_000))
        assertFalse(replay.put(0, 100, 10))
        assertNull(replay.pin(5_000_000))
        replay.play(1000, 2500)
        val got = replay.get(replay.pin(5_000_000)!!)
        assertEquals(1_000_000L, got.first().timeUs)
        assertEquals(15, got.size)
    }

    @Test fun `sound that was encoded before its picture is in the clip, and older sound isn't`() {
        val replay = ReplayBuffer(1 shl 20, 1000, 7_000_000)
        replay.put(0, 0, 10, key = true)
        replay.put(1, 980, 5)
        replay.put(1, 1000, 5)
        replay.put(1, 1020, 5)
        replay.put(0, 950, 10)
        replay.put(0, 1000, 10, key = true)
        replay.put(1, 1040, 5)
        replay.put(0, 1100, 10)
        val got = replay.get(replay.pin(50_000)!!)
        assertEquals(listOf(1 to 1000L, 1 to 1020L, 0 to 1000L, 1 to 1040L, 0 to 1100L), got.map { it.track to it.timeUs / 1000 })
    }

    @Test fun `what goes in comes out, however the sizes fall`() {
        val random = Random(1)
        val replay = ReplayBuffer(50_000, 500, 60_000_000)
        val all = mutableListOf<Sample>()
        for (i in 0 until 20_000) {
            val bytes = ByteArray(1 + random.nextInt(2_000)).also(random::nextBytes)
            val sample = Sample(if (i % 3 == 0) 1 else 0, i * 1000L, i % 10 == 1, bytes.toList())
            assertTrue(replay.add(sample.track, sample.timeUs, sample.key, ByteBuffer.wrap(bytes)))
            all += sample
            if (i % 997 != 0 || i == 0) continue
            val got = replay.get(replay.pin(20_000)!!)
            replay.release()
            assertTrue(got.size >= 20)
            val from = got.first { it.track == 0 }.timeUs
            assertEquals(all.filter { it.timeUs >= from }, got)
        }
    }

    @Test fun `a clip being saved stays whole while the game goes on`() {
        val replay = ReplayBuffer(20_000, 1000, 60_000_000)
        replay.play(0, 15_000)
        val clip = replay.pin(5_000_000)!!
        val before = replay.get(clip)
        replay.play(15_000, 60_000)
        assertEquals(before, replay.get(clip))
        // There was no room for a while. After that it goes on with a whole picture.
        replay.release()
        assertFalse(replay.put(0, 60_100, 100))
        replay.play(61_000, 80_000)
        val next = replay.get(replay.pin(5_000_000)!!)
        assertTrue(next.first().key)
        assertEquals(74_000_000L, next.first().timeUs)
        assertEquals(60, next.size)
    }

    @Test fun `turning the phone waits for the clip, then starts again`() {
        val replay = ReplayBuffer(1 shl 20, 1000, 7_000_000)
        replay.play(0, 5_000)
        val clip = replay.pin(2_000_000)!!
        val clearing = thread { replay.clear() }
        clearing.join(200)
        assertTrue(clearing.isAlive)
        assertEquals(30, replay.get(clip).size)
        replay.release()
        clearing.join(2_000)
        assertFalse(clearing.isAlive)
        assertNull(replay.pin(2_000_000))
    }

    @Test fun `a still screen has a clip of the right length too`() {
        val replay = ReplayBuffer(1 shl 20, 10_000, 7_000_000)
        replay.play(0, 3_300)
        // Only sound for a minute.
        for (ms in 0L until 63_000 step 20) replay.put(1, ms, 5)
        val got = replay.get(replay.pin(5_000_000, 63_000_000)!!)
        val pictures = got.filter { it.track == 0 }
        assertTrue(pictures.first().key)
        assertEquals(listOf(58_000L, 58_001L, 58_002L, 58_003L).take(pictures.size), pictures.map { it.timeUs / 1000 }.take(4))
        assertEquals(58_000L, got.first { it.track == 1 }.timeUs / 1000)

        // It moves again near the end.
        replay.release()
        replay.play(62_000, 63_000)
        val next = replay.pin(5_000_000, 63_000_000)!!
        assertEquals(57_900_000L, next.startUs)
        val times = replay.get(next).filter { it.track == 0 }.map { it.timeUs }
        assertEquals(times.sorted().distinct(), times)
        assertEquals(62_900_000L, times.last())
    }

    @Test fun `the replay has room for the whole length at every setting`() {
        for (seconds in listOf(15, 30, 60)) for (height in listOf(720, 1080)) for (fps in listOf(30, 60)) for (microphone in listOf(false, true)) {
            val options = RecordOptions(seconds, height, fps, microphone)
            val tracks = SoundRecorder.most(options)
            val replay = ReplayBuffer(options.replayBytes(tracks), options.replaySamples(tracks), options.keepUs)
            val picture = ByteBuffer.wrap(ByteArray(options.pictureBits / 8 / fps))
            val sound = ByteBuffer.wrap(ByteArray(SOUND_BITS / 8 * SOUND_PACKET / SOUND_RATE))
            var nextSound = 0L
            for (i in 0L until 90L * fps) {
                val timeUs = i * 1_000_000 / fps
                replay.add(0, timeUs, i % fps == 0L, picture.duplicate())
                while (nextSound <= timeUs) {
                    for (track in 1..tracks) replay.add(track, nextSound, true, sound.duplicate())
                    nextSound += SOUND_PACKET * 1_000_000L / SOUND_RATE
                }
            }
            val clip = replay.pin(seconds * 1_000_000L)!!
            val long = (clip.endUs - clip.startUs) / 1e6
            assertTrue("$options: $long", long >= seconds && long < seconds + 1.1)
        }
        // What the plan promises, and a little for what the clip needs before its start.
        assertTrue(RecordOptions().replayBytes(1) < 24_000_000)
    }
}
