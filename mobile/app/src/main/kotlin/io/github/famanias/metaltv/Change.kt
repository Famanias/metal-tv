package io.github.famanias.metaltv

import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Goes up when an older PC would get something wrong, as in `metal-core/src/changes.rs`. */
const val CHANGE_VERSION = 2

/** Of a change without an [Change.edit]. A PC from before those can make it too. */
private const val WITHOUT_EDIT = 1

const val MAX_TITLE = 200
const val MAX_NOTE = 10_000
const val MAX_TAG = 32
const val MAX_BOOKMARK = 60

/**
 * Something the user changed on the phone. It goes to Drive as a small file, and the PC makes the
 * same change in its library. Only the PC writes the details of its clips, so that the two never
 * overwrite each other's. What isn't in it stays as it is.
 */
@OptIn(ExperimentalSerializationApi::class)
@Serializable
data class Change(
    val at: String,
    /** By [Clip.id]. */
    val clips: List<String>,
    val title: String? = null,
    val note: String? = null,
    val favorite: Boolean? = null,
    val removeTags: List<String> = emptyList(),
    /** Added after the others are removed. */
    val addTags: List<String> = emptyList(),
    /** The PC changes the tags on every clip with this album, also on ones that aren't on Drive. */
    val renamedAlbum: String? = null,
    /** New ones, and new names for ones that are there. */
    val bookmarks: List<Bookmark> = emptyList(),
    val removeBookmarks: List<Long> = emptyList(),
    val delete: DeleteFrom? = null,
    /** All of it: the newest edit wins as a whole. What the PC hid or muted stays, see [Edit.keeping]. */
    val edit: Edit? = null,
    @EncodeDefault val version: Int = if (edit == null) WITHOUT_EDIT else CHANGE_VERSION,
)

@Serializable
enum class DeleteFrom {
    @SerialName("drive") Drive,
    @SerialName("drive_and_pc") DriveAndPc,
}

fun sameTag(a: String, b: String) = a.lowercase() == b.lowercase()

/** As a tag: without a leading `#`, on one line, and not too long. Empty if nothing is left. */
fun tidyTag(text: String) = oneLine(text.trim().trimStart('#'), MAX_TAG)

/** Never cuts an emoji in half, and counts them as the PC does. */
private fun String.first(most: Int) = if (codePointCount(0, length) <= most) this else substring(0, offsetByCodePoints(0, most))

private fun oneLine(text: String, most: Int) = text.trim().split(Regex("""\s+""")).joinToString(" ").first(most).trimEnd()

/** The clip as it will be once the PC has made the change. */
fun Clip.with(change: Change): Clip {
    val now = details ?: return this
    if (id !in change.clips) return this
    val tags = now.tags.filterNot { tag -> change.removeTags.any { sameTag(it, tag) } }.toMutableList()
    for (tag in change.addTags) if (tags.none { sameTag(it, tag) }) tags += tag
    val named = change.bookmarks.associateBy { it.atMs }
    val kept = moments.filterNot { it.isBookmark && it.atMs in change.removeBookmarks }
        .map { if (it.isBookmark) it.copy(label = named[it.atMs]?.label ?: it.label) else it }
    val there = kept.filter { it.isBookmark }.map { it.atMs }.toSet()
    val new = change.bookmarks.filter { it.atMs !in there }.map { Moment(it.atMs, "bookmark", "phone", it.label) }
    val marks = (kept + new).sortedBy { it.atMs }
    return copy(
        details = now.copy(
            title = change.title ?: now.title, note = change.note ?: now.note, favorite = change.favorite ?: now.favorite,
            edit = change.edit?.let { now.edit?.let(it::keeping) } ?: now.edit,
            tags = tags, moments = marks, bookmarks = marks.filter { it.isBookmark }.map { Bookmark(it.atMs, it.label) },
        ),
    )
}

/** This edit from the phone with everything that [old] hides or mutes from the PC. The same as `keeping` in `edit.rs`. */
fun Edit.keeping(old: Edit): Edit {
    val locked = old.volumes.filter { it.lockedByPc }
    return copy(
        blur = old.blur.filterNot { it.phone } + blur.filter { it.phone },
        volumes = locked + volumes.filter { new -> locked.none { it.kind == new.kind } },
    )
}

/** Muted on the PC, so it can't be heard on the phone either. */
val Volume.lockedByPc: Boolean get() = heard == 0f && !phone

/** What the user left different on the page with the details, or null if nothing is. */
fun Clip.edited(at: String, title: String, tags: List<String>, note: String, favorite: Boolean): Change? {
    val now = details ?: return null
    val wanted = tags.map(::tidyTag).filter { it.isNotEmpty() }
    val newTitle = oneLine(title, MAX_TITLE)
    val change = Change(
        at, listOf(id),
        title = newTitle.takeIf { it.isNotEmpty() && it != now.title },
        note = note.first(MAX_NOTE).takeIf { it != now.note },
        favorite = favorite.takeIf { it != now.favorite },
        removeTags = now.tags.filterNot { it in wanted },
        addTags = wanted.filterNot { it in now.tags },
    )
    return change.takeIf { it != Change(at, listOf(id)) }
}

fun bookmark(clip: Clip, at: String, atMs: Long, label: String): Change {
    val there = clip.moments.filter { it.isBookmark }.map { it.atMs }.toSet()
    var free = atMs.coerceAtLeast(0)
    // A bookmark goes by its time.
    while (free in there) free++
    return Change(at, listOf(clip.id), bookmarks = listOf(Bookmark(free, oneLine(label, MAX_BOOKMARK))))
}

fun renamed(clip: Clip, at: String, atMs: Long, label: String) =
    Change(at, listOf(clip.id), bookmarks = listOf(Bookmark(atMs, oneLine(label, MAX_BOOKMARK))))
