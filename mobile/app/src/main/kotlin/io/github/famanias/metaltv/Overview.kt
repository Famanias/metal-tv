package io.github.famanias.metaltv

import java.time.LocalDate

enum class Period(val label: String) { Week("This week"), Month("This month"), Year("This year"), Always("Any time") }

/** A clip picked for a montage, and the best thing in it. */
data class MontagePick(val clip: Clip, val best: MomentIcon?)

data class MontageState(
    val games: List<String> = emptyList(),
    val albums: List<String> = emptyList(),
    /** Null is all of them, here and for the album. */
    val game: String? = null,
    val album: String? = null,
    val period: Period = Period.Month,
    /** 30, 60 or 90. */
    val seconds: Int = 60,
    val picks: List<MontagePick> = emptyList(),
    val making: Boolean = false,
    /** A whole sentence for the user. */
    val problem: String? = null,
)

enum class StatsBy(val label: String) { Week("Week"), Month("Month") }

/** The week or month that starts on [from]. */
data class StatsBar(val from: LocalDate, val clips: Int)

data class StatsState(
    val games: List<String> = emptyList(),
    val game: String? = null,
    val by: StatsBy = StatsBy.Week,
    val clips: Int = 0,
    val multiKills: Int = 0,
    /** Oldest first. The last one is now. */
    val bars: List<StatsBar> = emptyList(),
    /** Most clips first. */
    val byGame: List<Pair<String, Int>> = emptyList(),
)
