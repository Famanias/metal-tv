package io.github.famanias.metaltv

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant
import java.time.ZoneOffset
import java.time.ZonedDateTime
import kotlin.math.abs

class RecordingTest {
    @Test fun `the picture keeps the screen's shape`() {
        assertEquals(1280 to 720, pictureSize(1920, 1080, 720) { _, _ -> true })
        assertEquals(720 to 1608, pictureSize(1080, 2412, 720) { _, _ -> true })
        assertEquals(2416 to 1080, pictureSize(2412, 1080, 1080) { _, _ -> true })
        // A screen with less than what was asked for isn't blown up.
        assertEquals(1600 to 720, pictureSize(1600, 720, 1080) { _, _ -> true })
    }

    @Test fun `it gets smaller if the video chip can't do that much`() {
        val (width, height) = pictureSize(2412, 1080, 1080) { w, h -> w <= 1920 && h <= 1088 }!!
        assertTrue("$width x $height", width in 1700..1920 && abs(width.toDouble() / height - 2412 / 1080.0) < 0.02)
        assertNull(pictureSize(2412, 1080, 1080) { _, _ -> false })
        assertNull(pictureSize(0, 0, 720) { _, _ -> true })
    }

    private val packet = SOUND_PACKET * 1_000_000L / SOUND_RATE

    @Test fun `sound follows evenly though the phone's times jump around`() {
        val clock = SoundClock(SOUND_RATE)
        var last = -packet
        for (i in 0 until 1_000) {
            val real = i * packet
            val time = clock.next(real + if (i % 2 == 0) 3_000 else -3_000, real + packet + 5_000, SOUND_PACKET)
            assertTrue("$i: ${time - last}", time - last in packet - 700..packet + 700 || i == 0)
            assertTrue(abs(time - real) < 4_000)
            last = time
        }
    }

    @Test fun `sound stays with the picture for half an hour, and catches up after a gap`() {
        val clock = SoundClock(SOUND_RATE)
        // The sound chip's clock is 100 millionths slower.
        val slow = { i: Long -> i * packet * 10_001 / 10_000 }
        for (i in 0L until 84_375) assertTrue(abs(clock.next(slow(i), slow(i) + packet, SOUND_PACKET) - slow(i)) < 2_000)
        val later = slow(84_375) + 400_000
        assertEquals(later, clock.next(later, later + packet, SOUND_PACKET))
    }

    @Test fun `nonsense from the phone is ignored`() {
        assertEquals(1_000_000L, SoundClock(SOUND_RATE).next(5L, 1_000_000 + packet, SOUND_PACKET))
        assertEquals(1_000_000L, SoundClock(SOUND_RATE).next(null, 1_000_000 + packet, SOUND_PACKET))
    }

    @Test fun `the mix is first and doesn't wrap around`() {
        assertEquals(listOf("mix", "game", "mic"), kindsOf(game = true, mic = true))
        assertEquals(listOf("mix"), kindsOf(game = true, mic = false))
        val mixed = ShortArray(3)
        mix(shortArrayOf(30_000, -30_000, 5), shortArrayOf(30_000, -30_000, 6), mixed)
        assertArrayEquals(shortArrayOf(32_767, -32_768, 11), mixed)
    }

    @Test fun `clips are named as on the PC`() {
        val at = Instant.parse("2026-12-30T09:14:08Z")
        val title = titleOf(Game("a", "Mobile Legends: Bang Bang"), at, ZoneOffset.UTC)
        assertEquals("Mobile Legends_ Bang Bang_2026-12-30_09-14-08", title)
        assertEquals("Phone Clip", titleOf(null, at, ZoneOffset.UTC))
        val clip = sampleClip(sampleDetails("x", title, "Mobile Legends: Bang Bang").copy(createdAt = at.toString()))
        assertEquals("Mobile Legends: Bang Bang", clip.heading)
        assertEquals("Today 09:14", clip.subline(ZonedDateTime.of(2026, 12, 30, 10, 0, 0, 0, ZoneOffset.UTC)))
    }

    @Test fun `the message says the length that was asked for`() {
        assertEquals("30 s", formatSeconds(30.7, 30))
        assertEquals("12 s", formatSeconds(12.6, 30))
        assertEquals("1 s", formatSeconds(0.2, 30))
    }
}
