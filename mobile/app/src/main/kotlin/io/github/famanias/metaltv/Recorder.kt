package io.github.famanias.metaltv

/** [seconds] is 15, 30 or 60, [height] 720 or 1080, and [fps] 30 or 60. */
data class RecordOptions(val seconds: Int = 30, val height: Int = 720, val fps: Int = 30, val microphone: Boolean = false, val button: Boolean = true)

/** An installed game. [id] is its package. */
data class Game(val id: String, val name: String)

sealed interface Recording {
    /** [problem] is why it stopped or didn't start: a whole sentence for the user. */
    data class Off(val problem: String? = null) : Recording
    data object Starting : Recording
    data class On(val game: Game? = null, val saved: Int = 0) : Recording
}

data class RecorderState(
    val recording: Recording = Recording.Off(),
    val options: RecordOptions = RecordOptions(),
    val games: List<Game> = emptyList(),
)
