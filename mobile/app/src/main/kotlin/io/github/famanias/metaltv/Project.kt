package io.github.famanias.metaltv

import kotlinx.serialization.Serializable

/** This much of a clip, to start a new video with. */
@Serializable
data class Cut(val clip: String, val startMs: Long, val endMs: Long)

/** What a clip plays with its own cuts, or all of it. Parts of other clips are left out. */
fun cutsOf(clip: Clip): List<Cut> {
    val length = clip.lengthMs
    val edit = clip.details?.edit
    val parts = edit?.parts.orEmpty().filter { it.clip == clip.id }.map { it.start to it.end }.ifEmpty { listOfNotNull(edit?.trim?.let { it.first() to it.last() }) }
    return parts.map { (start, end) -> Cut(clip.id, start.ms.coerceIn(0, length), end.ms.coerceIn(0, length)) }
        .filter { it.endMs > it.startMs }.ifEmpty { listOf(Cut(clip.id, 0, length)) }
}

/** What the clip's own cuts leave of its video, to play here. Empty if that's all of it, or if other clips are in it. */
fun playedCuts(clip: Clip): List<Cut> =
    if (clip.details?.edit?.parts.orEmpty().any { it.clip != clip.id }) emptyList()
    else cutsOf(clip).takeIf { it != listOf(Cut(clip.id, 0, clip.lengthMs)) }.orEmpty()

/** How long the clip is with its edit. */
val Clip.editedSecs: Double
    get() = details?.edit?.parts.orEmpty().ifEmpty { null }?.sumOf { it.end - it.start }
        ?: playedCuts(this).ifEmpty { null }?.sumOf { it.endMs - it.startMs }?.div(1000.0)
        ?: details?.durationSecs ?: 0.0

/** What to play here of a clip with parts of others in it, by [Clip.id]. Null if it has none, or if one isn't there. */
fun joinedOf(clip: Clip, all: List<Clip>): Movie? =
    if (clip.details?.edit?.parts.orEmpty().all { it.clip == clip.id }) null
    else try { movieOf(clip, all) { it.id } } catch (_: CannotMake) { null }

val Movie.cuts: List<Cut> get() = pieces.map { Cut(it.video, it.startMs, it.endMs) }

/** What's covered at [ms], and a little before and after as in [isOn]: the picture can already be the next clip's. */
fun Movie.hiddenAt(ms: Long): List<HiddenBox> {
    var from = 0L
    val near = ms - 300..ms + 300
    fun on(start: Long, end: Long) = start <= near.last && end >= near.first
    return (pieces.flatMap { piece ->
        val start = from
        from += piece.endMs - piece.startMs
        if (on(start, from)) piece.hidden else emptyList()
    } + areas.filter { on(it.fromMs, it.toMs) }.map { it.box }).distinct()
}

/** Where [ms] of the whole video is after [this], or null if it was cut away. With [of] it's a moment of that clip. */
fun List<Cut>.shownAt(ms: Long, of: String? = null): Long? {
    if (isEmpty()) return ms
    var from = 0L
    for (cut in this) {
        if ((of == null || cut.clip == of) && ms in cut.startMs..cut.endMs) return from + ms - cut.startMs
        from += cut.endMs - cut.startMs
    }
    return null
}

/** Which of these plays at [ms], and where in it. */
fun List<Cut>.placeOf(ms: Long): Pair<Int, Long> {
    var left = ms.coerceAtLeast(0)
    for ((i, cut) in withIndex()) {
        val length = cut.endMs - cut.startMs
        if (left < length || i == lastIndex) return i to left.coerceAtMost(length)
        left -= length
    }
    return 0 to left
}

/** Whose video is shown at [ms]. */
fun List<Cut>.clipAt(ms: Long): String? = if (isEmpty()) null else this[placeOf(ms).first].clip

/** The moment of the whole video that's shown at [ms]. */
fun List<Cut>.sourceAt(ms: Long): Long = if (isEmpty()) ms else placeOf(ms).let { (i, at) -> this[i].startMs + at }

val Clip.lengthMs: Long get() = (details?.durationSecs ?: 0.0).ms

/** A stretch of [clip]'s own video. */
@Serializable
data class Span(val clip: String, val fromMs: Long, val toMs: Long)

/**
 * A part of the picture that the user covers. It belongs to what's seen there, not to a place on the
 * timeline, so it stays on it whatever is cut. Null for [spans] is always.
 */
@Serializable
data class HiddenArea(val id: String, val box: HiddenBox, val spans: List<Span>? = null)

/**
 * What the editor changes: the edit of [clip], or without one a new video made of [parts]. What the
 * clips themselves hide or mute isn't in it, and stays that way in all that's made.
 */
@Serializable
data class Project(
    val clip: String?,
    val parts: List<EditPart>,
    val crop: CropTo = CropTo.Original,
    val cropAt: Float = 0.5f,
    /** Only what isn't at its normal volume. */
    val volumes: List<Volume> = emptyList(),
    val areas: List<HiddenArea> = emptyList(),
) {
    val lengthMs: Long get() = parts.sumOf { it.lengthMs }

    /** With parts of other clips in it, the PC can't tell when one of them is covered. Then it's always. */
    val canTimeAreas: Boolean get() = clip == null || parts.all { it.clip == clip }
}

/** The last [id][EditPart.id]s have to differ, also after a part is cut in two. */
private fun partsOf(cuts: List<Cut>, clips: Map<String, Clip>) =
    cuts.mapIndexed { i, cut -> EditPart("$i", cut.clip, cut.startMs, cut.endMs, clips.getValue(cut.clip).lengthMs) }

/** @throws CannotMake if one of them isn't there or has an unknown edit. */
fun newVideo(cuts: List<Cut>, all: List<Clip>): Project {
    val clips = clipsOf(cuts.map { it.clip }, all)
    clips.values.forEach(::knownEdit)
    return Project(null, partsOf(cuts, clips))
}

private fun clipsOf(ids: List<String>, all: List<Clip>): Map<String, Clip> = ids.distinct().associateWith { id ->
    all.find { it.id == id } ?: throw CannotMake("One of these clips isn't on Google Drive anymore.")
}

/** The clip's saved edit, to go on with. @throws CannotMake as [movieOf]. */
fun projectOf(clip: Clip, all: List<Clip>): Project {
    val edit = knownEdit(clip)
    val clips = clipsIn(clip, all).associateBy { it.id }
    clips.values.forEach(::knownEdit)
    val length = clip.lengthMs
    val cuts = edit.parts.map { Cut(it.clip!!, it.start.ms, it.end.ms) }.ifEmpty { listOf(Cut(clip.id, edit.trim?.first()?.ms ?: 0, edit.trim?.last()?.ms ?: length)) }
        .map { cut -> clips.getValue(cut.clip).lengthMs.let { cut.copy(startMs = cut.startMs.coerceIn(0, it), endMs = cut.endMs.coerceIn(0, it)) } }
        .filter { it.endMs > it.startMs }.ifEmpty { throw CannotMake("Nothing is left of this clip after the cuts.") }
    val areas = edit.blur.filter { it.phone }.groupBy { it.copy(during = null) }.entries.mapIndexed { i, (box, all) ->
        val spans = all.map { it.during?.let { during -> Span(clip.id, during.first().ms, during.last().ms) } }
        HiddenArea("area-$i", box, if (null in spans) null else spans.filterNotNull())
    }
    return Project(clip.id, partsOf(cuts, clips), edit.crop?.shape ?: CropTo.Original, edit.crop?.at ?: 0.5f, edit.volumes, areas)
}

/** To save with [clip], which is the project's own. */
fun Project.toEdit(clip: Clip): Edit {
    val old = knownEdit(clip)
    val only = parts.singleOrNull()?.takeIf { it.clip == clip.id }
    fun Long.secs() = this / 1000.0
    val new = Edit(
        parts = if (only != null) emptyList() else parts.map { Part(it.clip, it.startMs.secs(), it.endMs.secs()) },
        blur = areas.flatMap { area ->
            val box = area.box.copy(during = null, phone = true)
            if (area.spans == null || !canTimeAreas) listOf(box) else area.spans.map { box.copy(during = listOf(it.fromMs.secs(), it.toMs.secs())) }
        },
        volumes = volumes.map { new -> if (new in old.volumes) new else new.copy(phone = true) },
        trim = only?.takeIf { it.startMs > 0 || it.endMs < it.clipMs }?.let { listOf(it.startMs.secs(), it.endMs.secs()) },
        crop = if (crop == CropTo.Original) null else Crop(crop, cropAt),
    )
    return new.keeping(old)
}

/** The kinds of sound that a clip mutes for good: in a new video all it mutes, in its own edit what the PC did. */
private fun Project.locked(clip: Clip): Set<String> =
    clip.details?.edit?.volumes.orEmpty().filter { if (clip.id == this.clip) it.lockedByPc else it.heard == 0f }.map { it.kind }.toSet()

/** What a clip hides for good, in the same way. */
fun Project.lockedBoxes(clip: Clip): List<HiddenBox> = clip.details?.edit?.blur.orEmpty().filterNot { clip.id == this.clip && it.phone }

/**
 * What to make or to show. [all] says what each clip hides right now.
 * @throws CannotMake if that isn't known, or if a muted sound can't be left out.
 */
fun Project.movie(all: List<Clip>, videoOf: (Clip) -> String): Movie {
    val clips = clipsOf(parts.map { it.clip } + listOfNotNull(clip), all)
    // Everyone else's parts also hide what the clip itself always does, as on the PC.
    val everywhere = clip?.let { lockedBoxes(clips.getValue(it)).filter { box -> box.during == null } }.orEmpty()
    val canvas = shapeOf(clips.getValue(parts.first().clip))
    val build = MovieBuilder()
    for (part in parts) {
        val from = clips.getValue(part.clip)
        knownEdit(from)
        val mine = areas.flatMap { area ->
            // The PC puts a box on each video's own picture.
            val box = if (clip != null) area.box else area.box.onto(canvas, shapeOf(from))
            if (area.spans == null || !canTimeAreas) listOf(box.copy(during = null))
            else area.spans.filter { it.clip == part.clip }.map { box.copy(during = listOf(it.fromMs / 1000.0, it.toMs / 1000.0)) }
        }
        val hidden = everywhere + lockedBoxes(from) + mine
        build.add(videoOf(from), part.startMs, part.endMs, hidden.distinct(), soundsOf(from.details!!.tracks, volumes, locked(from)))
    }
    return build.movie(crop, cropAt)
}

fun shapeOf(clip: Clip): Float = clip.details?.takeIf { it.width > 0 && it.height > 0 }?.let { it.width.toFloat() / it.height } ?: (16 / 9f)

/**
 * A box on a [canvas] is somewhere else on a [picture] of another shape that's fitted into it. Both
 * are width divided by height.
 */
fun HiddenBox.onto(canvas: Float, picture: Float): HiddenBox {
    fun side(at: Float, size: Float, part: Float): Pair<Float, Float> {
        val from = ((at - (1 - part) / 2) / part).coerceIn(0f, 1f)
        return from to ((at + size - (1 - part) / 2) / part).coerceIn(0f, 1f) - from
    }
    val (newX, newW) = side(x, w, minOf(1f, picture / canvas))
    val (newY, newH) = side(y, h, minOf(1f, canvas / picture))
    return copy(x = newX, y = newY, w = newW, h = newH)
}

/** The sounds that can be changed. One that every clip mutes for good is shown as muted. */
fun Project.sounds(all: List<Clip>): List<EditSound> {
    val clips = clipsOf(parts.map { it.clip } + listOfNotNull(clip), all).values
    fun kinds(clip: Clip) = clip.details?.tracks.orEmpty().let { tracks -> if (tracks.size == 1) tracks else tracks.filter { it.kind != "mix" } }.map { it.kind }
    return listOf("game" to "Game", "voice" to "Voice chat", "mic" to "Microphone", "mix" to "All sound").mapNotNull { (kind, label) ->
        val having = clips.filter { kind in kinds(it) }.ifEmpty { return@mapNotNull null }
        val volume = volumes.find { it.kind == kind }
        EditSound(kind, label, volume?.gain ?: 1f, volume?.let { it.heard == 0f } == true || having.all { kind in locked(it) })
    }
}

fun Project.isLocked(kind: String, all: List<Clip>): Boolean {
    val having = parts.map { it.clip }.distinct().mapNotNull { id -> all.find { it.id == id } }.filter { clip -> clip.details?.tracks.orEmpty().any { it.kind == kind } }
    return having.isNotEmpty() && having.all { kind in locked(it) }
}

/** From when to when an area is seen on the timeline. Null if what it covers was cut out. */
fun Project.whenShown(area: HiddenArea): Pair<Long, Long>? {
    if (area.spans == null || !canTimeAreas) return 0L to lengthMs
    var before = 0L
    var from: Long? = null
    var to = 0L
    for (part in parts) {
        for (span in area.spans) if (span.clip == part.clip) {
            val start = maxOf(span.fromMs, part.startMs)
            val end = minOf(span.toMs, part.endMs)
            if (start >= end) continue
            if (from == null) from = before + start - part.startMs
            to = maxOf(to, before + end - part.startMs)
        }
        before += part.lengthMs
    }
    return from?.let { it to to }
}

/**
 * The area from [fromMs] to [toMs] on the timeline. Where it reaches the edge of a part, it also covers
 * what was cut off there: if that comes back, it isn't suddenly seen.
 */
fun Project.timed(area: HiddenArea, fromMs: Long, toMs: Long): HiddenArea {
    if (!canTimeAreas || (fromMs <= 0 && toMs >= lengthMs)) return area.copy(spans = null)
    val spans = mutableListOf<Span>()
    var before = 0L
    for (part in parts) {
        val from = maxOf(fromMs - before, 0)
        val to = minOf(toMs - before, part.lengthMs)
        if (from < to) spans += Span(
            part.clip,
            if (from > 0) part.startMs + from else parts.filter { it.clip == part.clip && it.endMs <= part.startMs }.maxOfOrNull { it.endMs } ?: 0,
            if (to < part.lengthMs) part.startMs + to else parts.filter { it.clip == part.clip && it.startMs >= part.endMs }.minOfOrNull { it.startMs } ?: part.clipMs,
        )
        before += part.lengthMs
    }
    return area.copy(spans = spans)
}
