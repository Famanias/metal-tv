package io.github.famanias.metaltv

import kotlinx.serialization.Serializable
import java.time.Instant
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale

/** A video on Drive, with what the PC says about it. */
@Serializable
data class Clip(
    /** The PC's ID for it. */
    val id: String,
    val videoId: String,
    val fileName: String,
    val sizeBytes: Long,
    /** When it got to Drive. */
    val uploadedAt: String,
    val details: ClipDetails? = null,
    val noDetails: NoDetails? = null,
    /** Recorded on this phone and not on Drive, so this is the only copy. */
    val onlyHere: Boolean = false,
) {
    val createdAt: Instant get() = Instant.parse(details?.createdAt ?: uploadedAt)
    val game: String get() = details?.game.orEmpty()
    val tags: List<String> get() = details?.tags.orEmpty()
    val favorite: Boolean get() = details?.favorite == true

    private val title: String get() = details?.title ?: fileName.removeSuffix(".mp4")

    /** Without the date, or null if the title is the user's. */
    private val autoName: String?
        get() = AUTO_TITLE.matchEntire(title)?.groupValues?.get(1)?.takeIf { game.isNotEmpty() }

    /**
     * The title, or if the PC made it up from the file name, the game with what happened in an
     * automatic clip: `VALORANT Triple Kill`. The same rule as `FsLibraryStore::heading` on the PC.
     */
    val heading: String
        get() {
            val name = autoName ?: return title
            return if (name.startsWith(game.replace(NOT_IN_FILES, "_") + " ")) name else game
        }

    val headingHasGame: Boolean get() = autoName != null || heading == game
}

/** `<Game>_YYYY-MM-DD…`, the name a clip is saved with. An automatic one has `<Game> <What happened>`. */
private val AUTO_TITLE = Regex("""(.+?)_\d{4}-\d{2}-\d{2}.*""")

/** What the PC replaces in a file name. */
private val NOT_IN_FILES = Regex("""[<>:"/\\|?*]""")

/** `Counter-Strike 2 • Mirage • Today 15:34`. The game is left out if it's in the heading already. */
fun Clip.subline(now: ZonedDateTime = ZonedDateTime.now()): String =
    listOf(if (headingHasGame) "" else game, details?.map.orEmpty(), formatWhen(createdAt, now)).filter { it.isNotEmpty() }.joinToString(" • ")

fun formatDuration(seconds: Double): String {
    val total = Math.round(seconds.coerceAtLeast(0.0))
    return String.format(Locale.ROOT, "%02d:%02d", total / 60, total % 60)
}

/** As on the PC: `Today 21:14`, `Yesterday 19:02`, `Dec 19 08:30`, `Dec 19, 2025`. */
fun formatWhen(at: Instant, now: ZonedDateTime = ZonedDateTime.now()): String {
    val local = at.atZone(now.zone)
    fun say(pattern: String) = DateTimeFormatter.ofPattern(pattern, Locale.ENGLISH).format(local)
    return when {
        local.toLocalDate() == now.toLocalDate() -> say("'Today' HH:mm")
        local.toLocalDate() == now.toLocalDate().minusDays(1) -> say("'Yesterday' HH:mm")
        local.year == now.year -> say("MMM dd HH:mm")
        else -> say("MMM dd, yyyy")
    }
}

fun formatBytes(bytes: Long): String {
    val mb = bytes / (1024.0 * 1024.0)
    return when {
        mb >= 1024 -> String.format(Locale.ROOT, "%.1f GB", mb / 1024)
        mb >= 1 -> String.format(Locale.ROOT, "%.0f MB", mb)
        else -> "${(bytes + 1023) / 1024} KB"
    }
}
