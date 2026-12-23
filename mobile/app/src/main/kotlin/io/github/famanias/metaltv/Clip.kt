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
) {
    val createdAt: Instant get() = Instant.parse(details?.createdAt ?: uploadedAt)
    val game: String get() = details?.game.orEmpty()
    val tags: List<String> get() = details?.tags.orEmpty()
    val favorite: Boolean get() = details?.favorite == true

    /** The title, or the game if the PC made the title up from the file name. */
    val heading: String
        get() {
            val title = details?.title ?: fileName.removeSuffix(".mp4")
            return if (AUTO_TITLE.matches(title) && game.isNotEmpty()) game else title
        }
}

/** `<Game>_YYYY-MM-DD�`, the name a clip is saved with. */
private val AUTO_TITLE = Regex(""".+_\d{4}-\d{2}-\d{2}.*""")

/** `VALORANT • Today 15:34`. The game is left out if it's the heading already. */
fun Clip.subline(now: ZonedDateTime = ZonedDateTime.now()): String =
    listOf(game.takeIf { it != heading }.orEmpty(), formatWhen(createdAt, now)).filter { it.isNotEmpty() }.joinToString(" • ")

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
