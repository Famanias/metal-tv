package io.github.famanias.metaltv

import java.time.DayOfWeek
import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.temporal.TemporalAdjusters
import kotlin.math.abs

// Which clips go into an automatic montage, and which parts of them.

/** A [pick] with the parts of it to show, in the order they're played. */
data class MontageClip(val pick: MontagePick, val cuts: List<Cut>) {
    val lengthMs: Long get() = cuts.sumOf { it.endMs - it.startMs }
}

/** The clips in it, best first. That's also the order they're played in. */
data class Montage(val clips: List<MontageClip>) {
    val cuts: List<Cut> get() = clips.flatMap { it.cuts }
    val lengthMs: Long get() = clips.sumOf { it.lengthMs }
}

/** The first day in it, or null for all of them. Weeks start on Monday. */
fun Period.start(today: LocalDate): LocalDate? = when (this) {
    Period.Week -> weekOf(today)
    Period.Month -> today.withDayOfMonth(1)
    Period.Year -> today.withDayOfYear(1)
    Period.Always -> null
}

fun weekOf(day: LocalDate): LocalDate = day.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))

fun Clip.dayIn(zone: ZoneId): LocalDate = createdAt.atZone(zone).toLocalDate()

/**
 * How much there is to see: the kills in a row, or 0. A steal is worth as much as on the PC
 * (`Pending::with` in `highlights.rs`).
 */
val MomentIcon.worth: Int
    get() = when (this) {
        MomentIcon.Kill -> 1
        is MomentIcon.Multi -> kills
        MomentIcon.Ace -> 5
        MomentIcon.Steal -> 4
        MomentIcon.Bookmark, is MomentIcon.Group -> 0
    }

/** Something to show of a clip: [at] are the times of what happened, the best thing last. */
private data class Highlight(val at: List<Long>, val icon: MomentIcon?)

/**
 * The multi-kills, single kills and steals in [moments]. The PC marks each kill with how many it
 * makes in a row, so a triple kill is a Kill, a Double Kill and a Triple Kill. When the number
 * doesn't grow, another row has started.
 */
private fun highlightsOf(moments: List<Moment>): List<Highlight> {
    val found = mutableListOf<Highlight>()
    val row = mutableListOf<Moment>()
    fun end() {
        if (row.isNotEmpty()) found += Highlight(row.map { it.atMs }, row.last().icon)
        row.clear()
    }
    for (moment in moments.sortedBy { it.atMs }) when (moment.kind) {
        "kill" -> {
            if (row.isNotEmpty() && moment.icon.worth <= row.last().icon.worth) end()
            row += moment
        }
        "steal" -> found += Highlight(listOf(moment.atMs), MomentIcon.Steal)
    }
    end()
    return found
}

/** A [highlight] of a [clip] that was saved [at] this time. */
private class Seen(val clip: Clip, val at: Instant, val highlight: Highlight) {
    /**
     * Whether both clips show the same fight, such as one saved by itself and one with the hotkey.
     * The PC doesn't say when a clip starts, but the time between the kills is the same in both.
     */
    fun sameAs(other: Seen): Boolean {
        val apart = Duration.between(at, other.at).abs()
        val icon = highlight.icon
        if (apart > SAVED_TWICE || clip.id == other.clip.id || icon == null || icon == MomentIcon.Bookmark) return false
        if (icon != other.highlight.icon || !clip.game.equals(other.clip.game, true)) return false
        fun gaps(of: Highlight) = of.at.zipWithNext { a, b -> b - a }.asReversed()
        val gaps = gaps(highlight).zip(gaps(other.highlight))
        return if (gaps.isEmpty()) apart < SAVED_TWICE.dividedBy(4) else gaps.all { (a, b) -> abs(a - b) < 100 }
    }
}

/** An automatic clip waits for the fight to end, so it's saved up to a replay's length later than the other one. */
private val SAVED_TWICE = Duration.ofMinutes(2)

/** The multi-kills in [clips]. One that is in two of them counts once. */
fun countMultiKills(clips: List<Clip>): Int {
    val counted = mutableListOf<Seen>()
    for ((clip, at) in clips.map { it to it.createdAt }.sortedBy { it.second }) {
        for (highlight in highlightsOf(clip.moments).filter { it.icon is MomentIcon.Multi || it.icon == MomentIcon.Ace }) {
            val seen = Seen(clip, at, highlight)
            if (counted.takeLastWhile { Duration.between(it.at, at) <= SAVED_TWICE }.none(seen::sameAs)) counted += seen
        }
    }
    return counted.size
}

/** How much is shown around each moment. */
private data class Around(val beforeMs: Long, val afterMs: Long)

/** Wider if there's too little to fill the montage otherwise. */
private val AROUND = listOf(Around(4_000, 2_000), Around(7_000, 3_500), Around(12_000, 6_000))

/** Of a clip without moments. The Clip button is pressed when it's over, so the end is what it's about. */
private const val END_MS = 8_000L

/** A shorter gap than this is played too, because a jump over it only looks like a mistake. */
private const val SMALL_GAP_MS = 1_500L

/** What the clip is about: its best multi-kill or steal, or else the last bookmark, or else nothing that's marked. */
private fun best(clip: Clip, kept: List<Cut>): Highlight {
    // Not what the user cut out.
    val moments = clip.moments.filter { moment -> kept.any { moment.atMs in it.startMs..it.endMs } }
    return highlightsOf(moments).asReversed().maxByOrNull { it.icon!!.worth }
        ?: moments.lastOrNull { it.isBookmark }?.let { Highlight(listOf(it.atMs), MomentIcon.Bookmark) }
        ?: Highlight(emptyList(), null)
}

/** At most [mostMs] of the clip around [highlight]. If that's too little for all of it, the end of it stays. */
private fun cutAround(clip: Clip, kept: List<Cut>, highlight: Highlight, around: Around, mostMs: Long): List<Cut> {
    val wanted = highlight.at.map { it - around.beforeMs to it + around.afterMs }.ifEmpty {
        val end = kept.maxOf { it.endMs }
        listOf(end - END_MS * around.beforeMs / AROUND[0].beforeMs to end)
    }
    val joined = mutableListOf<Pair<Long, Long>>()
    for (next in wanted) {
        val last = joined.lastOrNull()
        if (last != null && next.first - last.second < SMALL_GAP_MS) joined[joined.lastIndex] = last.first to maxOf(last.second, next.second)
        else joined += next
    }
    val cuts = joined.flatMap { (from, to) -> kept.map { Cut(clip.id, maxOf(from, it.startMs), minOf(to, it.endMs)) } }
        .filter { it.endMs - it.startMs >= SHORTEST_PART }.sortedBy { it.startMs }
    var room = mostMs
    return cuts.asReversed().mapNotNull { cut ->
        val length = minOf(cut.endMs - cut.startMs, room)
        room -= length
        if (length >= SHORTEST_PART) cut.copy(startMs = cut.endMs - length) else null
    }.asReversed()
}

/**
 * Whether the clip can be in a montage at all. A session is hours long, and it and an export show
 * what is in a clip already. What's hidden or muted in a clip stays that way in the editor, but only if
 * the phone knows what that is.
 */
private fun canUse(clip: Clip): Boolean =
    clip.details?.kind == Kind.Clip && clip.lengthMs >= SHORTEST_PART && try {
        // Of a clip that only has parts of others left, nothing of its own is wanted.
        knownEdit(clip).parts.let { parts -> parts.isEmpty() || parts.any { it.clip == clip.id } }
    } catch (_: CannotMake) {
        false
    }

/** Being a favorite is worth two kills more. A tag only decides between clips with as much in them. */
private fun score(clip: Clip, best: MomentIcon?): Int =
    4 * (best?.worth ?: 0) + (if (clip.favorite) 8 else 0) + (if (best == MomentIcon.Bookmark) 2 else 0) + (if (clip.tags.isNotEmpty()) 1 else 0)

/** A first cut of about [seconds] with the best of [clips]. Shorter if there isn't more to show. */
fun montageOf(
    clips: List<Clip>, game: String?, album: String?, period: Period, seconds: Int, now: ZonedDateTime = ZonedDateTime.now(),
): Montage {
    val start = period.start(now.toLocalDate())?.atStartOfDay(now.zone)?.toInstant()
    val kept = mutableMapOf<String, List<Cut>>()
    val different = mutableListOf<Seen>()
    filterClips(clips, Filters(game = game, album = album)).filter(::canUse).map { it to it.createdAt }
        .filter { (_, at) -> start == null || at >= start }
        .map { (clip, at) -> Seen(clip, at, best(clip, kept.getOrPut(clip.id) { cutsOf(clip).distinct().sortedBy { it.startMs } })) }
        .sortedWith(compareByDescending<Seen> { score(it.clip, it.highlight.icon) }.thenByDescending { it.at })
        .forEach { seen -> if (different.none(seen::sameAs)) different += seen }

    val targetMs = seconds * 1000L
    var montage = Montage(emptyList())
    for (around in AROUND) {
        var room = targetMs
        montage = Montage(different.mapNotNull { seen ->
            if (room < SHORTEST_CLIP_MS) return@mapNotNull null
            // At most a third for each, so that it isn't all one clip.
            val cuts = cutAround(seen.clip, kept.getValue(seen.clip.id), seen.highlight, around, minOf(room, targetMs / 3))
            room -= cuts.sumOf { it.endMs - it.startMs }
            if (cuts.isEmpty()) null else MontageClip(MontagePick(seen.clip, seen.highlight.icon), cuts)
        })
        if (room <= targetMs / 10) break
    }
    return montage
}

/** With less room than this at the end, no other clip is started. */
private const val SHORTEST_CLIP_MS = 3_000L
