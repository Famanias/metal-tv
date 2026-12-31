package io.github.famanias.metaltv

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.serialization.Serializable

/** Something that happened in a clip, as the PC tells it. [kind] is bookmark, kill or steal. */
@Serializable
data class Moment(val atMs: Long, val kind: String, val source: String = "", val label: String = "") {
    val isBookmark: Boolean get() = kind == "bookmark"

    /** What it's called, in full. */
    val name: String get() = label.ifBlank { if (isBookmark) "Bookmark" else icon.short }

    val icon: MomentIcon
        get() = when (kind) {
            "bookmark" -> MomentIcon.Bookmark
            "steal" -> MomentIcon.Steal
            else -> killIcon(label)
        }
}

/** The same icons as on the PC (`metal-ui/src/moment_icons.rs`). */
sealed interface MomentIcon {
    data object Bookmark : MomentIcon
    data object Kill : MomentIcon
    data class Multi(val kills: Int) : MomentIcon
    data object Ace : MomentIcon
    data object Steal : MomentIcon

    /** Moments too close together to show each. */
    data class Group(val count: Int) : MomentIcon

    /** In as few letters as possible: `3K`. */
    val short: String
        get() = when (this) {
            Bookmark -> "Bookmark"
            Kill -> "Kill"
            is Multi -> "${kills}K"
            Ace -> "Ace"
            Steal -> "Steal"
            is Group -> "$count"
        }
}

/** The PC only says it in the words of the game (`Moment::label` in `metal-core/src/highlights.rs`). */
private fun killIcon(label: String): MomentIcon {
    val word = label.lowercase().removeSuffix(" kill").removeSuffix(" kills")
    val kills = when (word) {
        "ace" -> return MomentIcon.Ace
        "double" -> 2
        "triple" -> 3
        "quad", "quadra", "ultra" -> 4
        "penta", "pentakill", "rampage" -> 5
        "hexa" -> 6
        "unstoppable" -> 7
        else -> word.toIntOrNull() ?: 1
    }
    return if (kills > 1) MomentIcon.Multi(kills) else MomentIcon.Kill
}

/** What's in a clip, sorted by time. An older version of Metal on the PC only sends the bookmarks. */
val Clip.moments: List<Moment>
    get() = details?.run { moments.ifEmpty { bookmarks.map { Moment(it.atMs, "bookmark", label = it.label) } } }.orEmpty()

/** Moments at one place of a timeline. More than one is shown as a number. */
data class MomentMark(val moments: List<Moment>) {
    val atMs: Long get() = moments.first().atMs
    val icon: MomentIcon get() = moments.singleOrNull()?.icon ?: MomentIcon.Group(moments.size)
}

/** Puts together what would overlap: everything closer than [gap] to the first one. [width] is in the same unit. */
fun markMoments(moments: List<Moment>, durationMs: Long, width: Float, gap: Float): List<MomentMark> {
    if (durationMs <= 0 || width <= 0) return emptyList()
    val marks = mutableListOf<MutableList<Moment>>()
    for (moment in moments.filter { it.atMs in 0..durationMs }.sortedBy { it.atMs }) {
        val first = marks.lastOrNull()?.first()
        if (first != null && (moment.atMs - first.atMs) * width / durationMs < gap) marks.last() += moment
        else marks += mutableListOf(moment)
    }
    return marks.map(::MomentMark)
}

private fun path(data: String) = PathParser().parsePathString(data).toPath().apply { fillType = PathFillType.EvenOdd }

// On the same 24-unit grid as the other icons.
private val BookmarkPath by lazy { path("M7.5,4h9a1.2,1.2 0,0 1,1.2 1.2v15l-5.7,-4.2l-5.7,4.2v-15a1.2,1.2 0,0 1,1.2 -1.2z") }
private val KillPath by lazy {
    path(
        "M12,2.8c-4.9,0 -8.5,3.3 -8.5,7.8c0,2.6 1.3,4.8 3.3,6.1v2.8a1.5,1.5 0,0 0,1.5 1.5h1.3v-2.4h1.4v2.4h2v-2.4h1.4v2.4h1.3" +
            "a1.5,1.5 0,0 0,1.5 -1.5v-2.8c2,-1.3 3.3,-3.5 3.3,-6.1c0,-4.5 -3.6,-7.8 -8.5,-7.8z" +
            "M6.6,11.2a2.1,2.1 0,1 0,4.2 0a2.1,2.1 0,1 0,-4.2 0zM13.2,11.2a2.1,2.1 0,1 0,4.2 0a2.1,2.1 0,1 0,-4.2 0z" +
            " M12,13.6l1.2,2.2h-2.4z",
    )
}
private val AcePath by lazy {
    path(
        "M12,2.5c-1.2,2.8 -7.8,6.2 -7.8,11c0,2.5 1.8,4.2 4,4.2c1.2,0 2.2,-0.5 2.9,-1.3c-0.2,1.9 -0.9,3.5 -2.1,4.8h6" +
            "c-1.2,-1.3 -1.9,-2.9 -2.1,-4.8c0.7,0.8 1.7,1.3 2.9,1.3c2.2,0 4,-1.7 4,-4.2c0,-4.8 -6.6,-8.2 -7.8,-11z",
    )
}
private val StealPath by lazy { path("M14,2l-8.5,11.5h5.5l-1.2,8.5l8.7,-12h-5.6z") }

/** A round badge. [chosen] is amber. */
fun DrawScope.drawMoment(icon: MomentIcon, center: Offset, radius: Float, chosen: Boolean, text: TextMeasurer) {
    val color = if (chosen) Metal.Amber else Metal.TextSecondary
    val line = 1.5.dp.toPx()
    drawCircle(Metal.Surface, radius, center)
    drawCircle(if (chosen) Metal.Amber else Metal.BorderStrong, radius - line / 2, center, style = Stroke(line))
    val glyph = when (icon) {
        MomentIcon.Bookmark -> BookmarkPath
        MomentIcon.Kill -> KillPath
        MomentIcon.Ace -> AcePath
        MomentIcon.Steal -> StealPath
        is MomentIcon.Multi, is MomentIcon.Group -> null
    }
    if (glyph != null) return drawGlyph(glyph, center, radius * 1.2f, color)
    // Part of the icon, so it doesn't grow with the text.
    val size = (radius * if (icon.short.length > 2) 0.72f else 0.88f).toSp()
    val word = text.measure(icon.short, Metal.Title.copy(color = color, fontSize = size, lineHeight = size))
    drawText(word, topLeft = center - Offset(word.size.width / 2f, word.size.height / 2f))
}

private fun DrawScope.drawGlyph(glyph: Path, center: Offset, size: Float, color: Color) =
    translate(center.x - size / 2, center.y - size / 2) { scale(size / 24, Offset.Zero) { drawPath(glyph, color) } }

/** The badge on its own, for lists. */
@Composable
fun MomentBadge(icon: MomentIcon, modifier: Modifier = Modifier, chosen: Boolean = false, size: Dp = 28.dp) {
    val text = rememberTextMeasurer()
    Canvas(modifier.size(size).semantics { contentDescription = icon.short }) {
        drawMoment(icon, center, this.size.minDimension / 2, chosen, text)
    }
}
