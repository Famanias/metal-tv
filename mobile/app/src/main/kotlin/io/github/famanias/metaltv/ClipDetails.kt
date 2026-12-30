package io.github.famanias.metaltv

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNamingStrategy
import java.time.Instant

/** Goes up when an older reader would get something wrong, as on the PC (`metal-cloud/src/details.rs`). */
const val DETAILS_VERSION = 1

/** What the PC says about a clip, in the `.json` file beside the video on Drive. */
@Serializable
data class ClipDetails(
    val version: Int,
    val id: String,
    val title: String,
    val game: String,
    val createdAt: String,
    val durationSecs: Double,
    val width: Int,
    val height: Int,
    val tracks: List<Track>,
    val tags: List<String>,
    val note: String,
    val favorite: Boolean,
    val bookmarks: List<Bookmark>,
    /** Null if the PC couldn't read it. It may say what has to stay hidden. */
    val edit: Edit?,
    val editUnreadable: Boolean,
    /** An export with something in it that is hidden or muted by now. */
    val outdatedExport: Boolean,
    /** Drive ID of the preview. Null while there's none that is safe to show. */
    val picture: String?,
    val kind: Kind = Kind.Clip,
    /** Everything that was marked, also the bookmarks. Empty from a PC that only sent those. */
    val events: List<Moment> = emptyList(),
) {
    val moments: List<Moment>
        get() = events.ifEmpty { bookmarks.map { Moment(it.atMs, BOOKMARK, label = it.label) } }.sortedBy { it.atMs }

    init {
        Instant.parse(createdAt) // or it can't be sorted
    }
}

@Serializable
enum class Kind {
    @SerialName("clip") Clip,
    @SerialName("session") Session,
    @SerialName("export") Export,
}

/** [kind] is mix, game, voice or mic. */
@Serializable
data class Track(val kind: String, val stream: Int)

@Serializable
data class Bookmark(val atMs: Long, val label: String = "")

const val BOOKMARK = "bookmark"

/** A bookmark, `kill` or `steal`. [label] is a bookmark's name, or what happened, such as `Triple Kill`. */
@Serializable
data class Moment(val atMs: Long, val kind: String, val source: String = "", val label: String = "")

/** Saved on the PC, never put in the video. */
@Serializable
data class Edit(
    val parts: List<Part>,
    val blur: List<HiddenBox>,
    val volumes: List<Volume>,
    val trim: List<Double>?,
)

@Serializable
data class Part(val clip: String?, val start: Double, val end: Double)

/** As fractions of the picture's width and height. */
@Serializable
data class HiddenBox(val x: Float, val y: Float, val w: Float, val h: Float)

@Serializable
data class Volume(val kind: String, val gain: Float, val muted: Boolean)

/** Why a clip has no [ClipDetails]. It may have hidden parts then, and must not be shared. */
@Serializable
enum class NoDetails { Missing, Unreadable, NeedsUpdate }

@OptIn(ExperimentalSerializationApi::class)
val metalJson = Json {
    ignoreUnknownKeys = true
    namingStrategy = JsonNamingStrategy.SnakeCase
}

@Serializable
private data class VersionOnly(val version: Int)

/** Exactly one of the two is null. */
fun readDetails(json: String): Pair<ClipDetails?, NoDetails?> = try {
    if (metalJson.decodeFromString<VersionOnly>(json).version > DETAILS_VERSION) null to NoDetails.NeedsUpdate
    else metalJson.decodeFromString<ClipDetails>(json) to null
} catch (_: IllegalArgumentException) {
    null to NoDetails.Unreadable
} catch (_: java.time.DateTimeException) {
    null to NoDetails.Unreadable
}
