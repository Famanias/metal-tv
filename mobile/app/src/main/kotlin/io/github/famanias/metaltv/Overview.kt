package io.github.famanias.metaltv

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
