package io.github.famanias.metaltv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Duration
import java.time.LocalDate
import java.time.ZonedDateTime

/** What goes into a montage, and the numbers. */
class OverviewTest {
    /** A Wednesday. */
    private val now = ZonedDateTime.parse("2026-12-30T12:00:00+01:00[Europe/Berlin]")
    private fun kill(at: Long, label: String = "Kill") = Moment(at, "kill", "valorant", label)
    private val triple = listOf(kill(10_000), kill(14_000, "Double Kill"), kill(18_000, "Triple Kill"))
    private val double = listOf(kill(10_000), kill(14_000, "Double Kill"))

    private fun clip(
        id: String, moments: List<Moment> = emptyList(), ago: Duration = Duration.ofHours(1), game: String = "VALORANT", tags: List<String> = emptyList(),
        favorite: Boolean = false, seconds: Double = 30.0, kind: Kind = Kind.Clip, edit: Edit? = sampleEdit(),
    ) = sampleClip(
        sampleDetails(id, id, game, seconds = seconds, tags = tags, favorite = favorite, edit = edit, kind = kind)
            .copy(createdAt = now.minus(ago).toInstant().toString(), moments = moments),
    )

    private fun montage(vararg clips: Clip, game: String? = null, album: String? = null, period: Period = Period.Always, seconds: Int = 30) =
        montageOf(clips.toList(), game, album, period, seconds, now)
    private val Montage.ids get() = clips.map { it.pick.clip.id }

    @Test fun the_biggest_multi_kill_comes_first() {
        val ace = triple + kill(20_000, "4 Kills") + kill(22_000, "Ace")
        val made = montage(
            clip("nothing"), clip("double", double), clip("ace", ace), clip("steal", listOf(Moment(9_000, "steal", label = "Baron Steal")), game = "League of Legends"),
            clip("triple", triple), seconds = 90,
        )
        assertEquals(listOf("ace", "steal", "triple", "double", "nothing"), made.ids)
        assertEquals(listOf(MomentIcon.Ace, MomentIcon.Steal, MomentIcon.Multi(3), MomentIcon.Multi(2), null), made.clips.map { it.pick.best })
        // A favorite is worth two kills more, and a tag decides between two that are the same.
        val far = Duration.ofDays(2)
        assertEquals(listOf("star", "triple", "tagged", "double"), montage(clip("double", double), clip("tagged", double, far.plusHours(1), tags = listOf("a")), clip("triple", triple), clip("star", double, far, favorite = true), seconds = 90).ids)
    }

    @Test fun only_what_was_chosen_is_in_it() {
        val clips = arrayOf(
            clip("monday", double, Duration.ofDays(2), tags = listOf("Ranked")), clip("sunday", double, Duration.ofDays(3)),
            clip("november", double, Duration.ofDays(31)), clip("2025", double, Duration.ofDays(364), game = "Apex Legends"),
        )
        assertEquals(listOf("monday"), montage(*clips, period = Period.Week).ids)
        assertEquals(listOf("monday", "sunday"), montage(*clips, period = Period.Month).ids)
        assertEquals(3, montage(*clips, period = Period.Year).ids.size)
        assertEquals(listOf("2025"), montage(*clips, game = "apex legends").ids)
        assertEquals(listOf("monday"), montage(*clips, album = "ranked").ids)
        assertEquals(emptyList<Cut>(), montage(*clips, game = "Dota 2").cuts)
    }

    @Test fun it_is_cut_around_the_moments() {
        // Enough others, so that nothing has to be made longer.
        val others = (1..6).map { clip("other$it", double, Duration.ofHours(5L + it)) }.toTypedArray()
        fun cuts(clip: Clip) = montage(clip, *others, seconds = 60).clips.first { it.pick.clip.id == clip.id }.cuts.map { it.startMs to it.endMs }
        assertEquals(listOf(6_000L to 20_000L), cuts(clip("a", triple)))
        // The wait between two kills is left out.
        val slow = listOf(kill(10_000), kill(40_000, "Double Kill"), kill(42_000, "Triple Kill"))
        assertEquals(listOf(6_000L to 12_000L, 36_000L to 44_000L), cuts(clip("a", slow, seconds = 60.0)))
        // At the edge of the clip.
        assertEquals(listOf(0L to 3_000L), cuts(clip("a", listOf(kill(1_000)), favorite = true)))
        // A single kill before the triple isn't part of it.
        assertEquals(listOf(6_000L to 20_000L), cuts(clip("a", listOf(kill(1_000)) + triple)))
        // Without moments, the end. With a bookmark, that.
        assertEquals(listOf(22_000L to 30_000L), cuts(clip("a", favorite = true)))
        assertEquals(listOf(1_000L to 7_000L), cuts(clip("a", listOf(Moment(5_000, "bookmark")), favorite = true)))
    }

    @Test fun what_the_user_cut_out_stays_out() {
        val trimmed = clip("a", triple, edit = sampleEdit(trim = listOf(12.0, 15.0)))
        val made = montage(trimmed)
        assertEquals(MomentIcon.Multi(2), made.clips.single().pick.best)
        assertTrue("${made.cuts}", made.cuts.isNotEmpty() && made.cuts.all { it.startMs >= 12_000 && it.endMs <= 15_000 })
        val parts = clip("b", triple, edit = sampleEdit(parts = listOf(Part("b", 16.0, 30.0), Part("b", 0.0, 11.0), Part("b", 0.0, 11.0))))
        assertTrue(montage(parts).cuts.let { all -> all.isNotEmpty() && all.none { it.startMs < 16_000 && it.endMs > 11_000 } && all == all.distinct() })
    }

    @Test fun it_is_about_as_long_as_chosen() {
        val many = (1..40).map { clip("$it", triple, Duration.ofHours(it.toLong())) }.toTypedArray()
        for (seconds in listOf(30, 60, 90)) {
            val made = montage(*many, seconds = seconds)
            assertTrue("${made.lengthMs}", made.lengthMs in seconds * 900L..seconds * 1000L)
            assertTrue(made.clips.all { it.lengthMs <= seconds * 1000L / 3 })
        }
        // A few clips are shown for longer, but never past their end.
        val few = montage(clip("a", triple), clip("b", triple, Duration.ofHours(5)), seconds = 90)
        assertEquals(2, few.clips.size)
        assertEquals(listOf(0L to 24_000L, 0L to 24_000L), few.cuts.map { it.startMs to it.endMs })
    }

    @Test fun clips_that_cannot_be_used_are_left_out() {
        val made = montage(
            clip("session", triple, kind = Kind.Session), clip("export", triple, kind = Kind.Export), clip("unknown", triple, edit = null),
            sampleClips.last(), clip("fine", triple), clip("replaced", triple, edit = sampleEdit(parts = listOf(Part("fine", 0.0, 5.0)))),
        )
        assertEquals(listOf("fine"), made.ids)
        // And the editor takes the rest.
        assertEquals(made.cuts.size, newVideo(made.cuts, listOf(clip("fine", triple))).parts.size)
    }

    @Test fun the_same_fight_is_shown_and_counted_once() {
        val byItself = clip("auto", triple, Duration.ofSeconds(100))
        val byHand = clip("hand", triple.map { it.copy(atMs = it.atMs + 5_003) }, Duration.ofSeconds(120))
        val next = clip("next", listOf(kill(10_000), kill(13_000, "Double Kill"), kill(18_000, "Triple Kill")), Duration.ofSeconds(60))
        assertEquals(listOf("next", "auto"), montage(byItself, byHand, next).ids)
        assertEquals(2, countMultiKills(listOf(byItself, byHand, next)))
        // The hotkey clip starts after the first kill.
        val late = clip("late", triple.drop(1).map { it.copy(atMs = it.atMs - 12_000) }, Duration.ofSeconds(120))
        assertEquals(1, countMultiKills(listOf(byItself, late)))
        assertEquals("two in one clip", 2, countMultiKills(listOf(clip("a", triple + triple.map { it.copy(atMs = it.atMs + 10_000) }, seconds = 60.0))))
        assertEquals(0, countMultiKills(listOf(clip("a", listOf(kill(1), Moment(5, "bookmark", label = "Ace"))))))
    }

    @Test fun the_numbers_are_for_the_weeks_that_are_shown() {
        val clips = listOf(
            clip("a", triple), clip("b", double, Duration.ofDays(2)), clip("c", ago = Duration.ofDays(3), game = "Apex Legends"),
            clip("session", triple, Duration.ofDays(1), kind = Kind.Session), clip("export", triple, kind = Kind.Export),
            clip("edge", ago = Duration.ofDays(37)), clip("before", triple, Duration.ofDays(38)), clip("nameless", ago = Duration.ofDays(3), game = ""),
        )
        val week = statsOf(clips, null, StatsBy.Week, now)
        assertEquals(listOf(1, 0, 0, 0, 2, 2), week.bars.map { it.clips })
        assertEquals(LocalDate.of(2026, 11, 23) to LocalDate.of(2026, 12, 28), week.bars.first().from to week.bars.last().from)
        assertEquals(5 to 2, week.clips to week.multiKills)
        assertEquals(listOf("VALORANT" to 3, "Apex Legends" to 1, "No game" to 1), week.byGame)
        val month = statsOf(clips, "valorant", StatsBy.Month, now)
        assertEquals(listOf(0, 0, 0, 0, 2, 2), month.bars.map { it.clips })
        assertEquals(LocalDate.of(2026, 7, 1), month.bars.first().from)
        assertEquals(4 to 3, month.clips to month.multiKills)
        assertNull(Period.Always.start(now.toLocalDate()))
    }
}
