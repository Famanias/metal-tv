package io.github.famanias.metaltv

import java.time.LocalDate
import java.time.ZonedDateTime

private const val BARS = 6

/** The first days of the last weeks or months, oldest first. The last one is the current one. */
private fun lastStarts(by: StatsBy, today: LocalDate): List<LocalDate> = (BARS - 1L downTo 0).map { ago ->
    when (by) {
        StatsBy.Week -> weekOf(today).minusWeeks(ago)
        StatsBy.Month -> today.withDayOfMonth(1).minusMonths(ago)
    }
}

/**
 * The numbers for the weeks or months that have a bar. They count what the PC's library shows under
 * "Clips": sessions and exports have the same moments in them again.
 */
fun statsOf(clips: List<Clip>, game: String?, by: StatsBy, now: ZonedDateTime = ZonedDateTime.now()): StatsState {
    val starts = lastStarts(by, now.toLocalDate())
    val counted = filterClips(clips, Filters(game = game)).filter { it.details == null || it.details.kind == Kind.Clip }
        .map { it to it.dayIn(now.zone) }.filter { (_, day) -> day >= starts.first() }
    val here = counted.map { it.first }
    val inBar = counted.groupingBy { (_, day) -> starts.last { it <= day } }.eachCount()
    val names = gamesOf(clips).associateBy { it.lowercase() }
    return StatsState(
        gamesOf(clips), game, by, here.size, countMultiKills(here), starts.map { StatsBar(it, inBar[it] ?: 0) },
        here.groupingBy { names[it.game.lowercase()] ?: "No game" }.eachCount().toList().sortedWith(compareByDescending<Pair<String, Int>> { it.second }.thenBy { it.first }),
    )
}
