package io.github.famanias.metaltv

/**
 * A video to be made: pieces of other videos one after another, with everything that's hidden or
 * muted left out. [makeVideo] makes it, and [previewOf] lets a player show it without making it.
 */
data class Movie(
    val pieces: List<Piece>,
    /** Covered for some of the time only, by the finished video's own clock. */
    val areas: List<EditArea> = emptyList(),
    val crop: CropTo = CropTo.Original,
    /** As in [EditorState.cropAt]. */
    val cropAt: Float = 0.5f,
) {
    val lengthMs: Long get() = pieces.sumOf { it.endMs - it.startMs }

    /**
     * Without what's past the end of the videos, which are a little shorter than their details say at
     * times. [areas] move along, or later ones would come too late.
     */
    fun within(lengthOf: (String) -> Long): Movie {
        val kept = mutableListOf<Piece>()
        val moved = mutableListOf<EditArea>()
        var before = 0L
        var now = 0L
        for (piece in pieces) {
            val length = piece.endMs - piece.startMs
            val start = piece.startMs.coerceAtLeast(0)
            val less = piece.copy(startMs = start, endMs = minOf(piece.endMs, lengthOf(piece.video)))
            val left = less.endMs - start
            if (left > 0) {
                for (area in areas) if (area.fromMs < before + length && area.toMs > before) {
                    val by = now - before - (start - piece.startMs)
                    moved += area.copy(fromMs = (area.fromMs + by).coerceIn(now, now + left), toMs = (area.toMs + by).coerceIn(now, now + left))
                }
                kept += less
                now += left
            }
            before += length
        }
        return copy(pieces = kept, areas = moved)
    }
}

/** This much of [video], a URI. [hidden] is covered all the time. Only [sounds] are heard. */
data class Piece(
    val video: String,
    val startMs: Long,
    val endMs: Long,
    val hidden: List<HiddenBox> = emptyList(),
    val sounds: List<Sound> = emptyList(),
)

/** One sound track of a video. The first is [stream] 0. A [gain] of 1 leaves it as it is, 2 is the most. */
data class Sound(val stream: Int, val gain: Float = 1f)

/** [message] is a whole sentence for the user. */
class CannotMake(override val message: String) : Exception(message)

/** What each volume means, as `AudioTrack::volume` on the PC. */
val Volume.heard: Float get() = if (muted || gain < 0.005f) 0f else gain.coerceAtMost(2f)

/** A clip that [clip]'s edit takes a piece of, or [clip] itself: these have to be downloaded first. */
fun clipsIn(clip: Clip, all: List<Clip>): List<Clip> {
    val parts = clip.details?.edit?.parts.orEmpty()
    if (parts.isEmpty()) return listOf(clip)
    return parts.map { it.clip ?: throw CannotMake("This clip has a part from another clip that was deleted. Cut it again with Metal TV on your PC.") }.distinct().map { id ->
        if (id == clip.id) clip
        else all.find { it.id == id } ?: throw CannotMake("This clip has a part from another clip that isn't on Google Drive. Upload that one from Metal TV on your PC too.")
    }
}

/**
 * [clip] as the PC's editor would export it. The same rules as `render.rs` there: each video also
 * keeps hidden and silent what its own edit says. Anything unknown is an error, never a guess.
 * [videoOf] is where a clip's video is.
 */
fun movieOf(clip: Clip, all: List<Clip>, videoOf: (Clip) -> String): Movie {
    val edit = knownEdit(clip)
    val length = clip.details!!.durationSecs
    val sources = clipsIn(clip, all).associateBy { it.id }
    val parts = edit.parts.ifEmpty { listOf(Part(clip.id, edit.trim?.getOrNull(0) ?: 0.0, edit.trim?.getOrNull(1) ?: length)) }
    val build = MovieBuilder()
    for (part in parts) {
        val from = sources.getValue(part.clip!!)
        val own = knownEdit(from)
        val muted = own.volumes.filter { it.heard == 0f }.map { it.kind }.toSet()
        // When something is hidden goes by the clock of its own clip.
        val hidden = if (from.id == clip.id) edit.blur else edit.blur.filter { it.during == null } + own.blur
        build.add(videoOf(from), part.start.ms, part.end.ms, hidden, soundsOf(from.details!!.tracks, edit.volumes, muted))
    }
    return build.movie(edit.crop?.shape ?: CropTo.Original, edit.crop?.at ?: 0.5f)
}

val Double.ms: Long get() = Math.round(this * 1000)

/** Puts pieces one after another, and what's hidden for some time only on the finished video's clock. */
class MovieBuilder {
    private val pieces = mutableListOf<Piece>()
    private val areas = mutableListOf<EditArea>()
    private var length = 0L

    fun add(video: String, startMs: Long, endMs: Long, hidden: List<HiddenBox>, sounds: List<Sound>) {
        // Less than a frame or two. Leaving it out hides nothing less.
        if (endMs - startMs <= 50) return
        fun HiddenBox.plain() = copy(during = null, phone = false)
        val (always, sometimes) = hidden.partition { it.during == null }
        for (box in sometimes) {
            val from = maxOf(box.during!!.first().ms, startMs)
            val to = minOf(box.during.last().ms, endMs)
            if (from < to) areas += EditArea("${areas.size}", box.plain(), length + from - startMs, length + to - startMs)
        }
        val new = Piece(video, startMs, endMs, always.map { it.plain() }.distinct(), sounds)
        val last = pieces.lastOrNull()
        // Split but not cut: it plays more smoothly in one go.
        if (last != null && last.copy(startMs = startMs, endMs = endMs) == new && last.endMs == startMs) pieces[pieces.lastIndex] = last.copy(endMs = endMs)
        else pieces += new
        length += endMs - startMs
    }

    fun movie(crop: CropTo, cropAt: Float): Movie {
        if (pieces.isEmpty()) throw CannotMake("Nothing is left of this clip after the cuts.")
        return Movie(pieces, areas, crop, cropAt)
    }
}

/** A clip's edit, if everything in it is known. */
fun knownEdit(clip: Clip): Edit {
    when (val why = notShareable(clip)) {
        null, NotShareable.Hidden, NotShareable.Sound, NotShareable.Cut -> {}
        else -> throw CannotMake(why.why)
    }
    return clip.details!!.edit!!
}

/**
 * The tracks to mix. The first one has everything in it, so it's only used if every sound is wanted
 * as it is. [muted] are kinds that stay out whatever [volumes] says.
 */
fun soundsOf(tracks: List<Track>, volumes: List<Volume>, muted: Set<String> = emptySet()): List<Sound> {
    val gains = volumes.associate { it.kind to it.heard } + muted.associateWith { 0f }
    val changed = gains.filterValues { it != 1f }.keys
    val mix = tracks.find { it.kind == "mix" }
    val alone = if (tracks.size == 1) tracks else tracks.filter { it.kind != "mix" }
    if (tracks.isNotEmpty() && alone.all { gains[it.kind] == 0f }) return emptyList()
    if (changed.isEmpty()) return if (tracks.isEmpty()) listOf(Sound(0)) else if (mix != null) listOf(Sound(mix.stream)) else alone.map { Sound(it.stream) }
    // A mix or an unknown track may have in it what was muted.
    if (tracks.isEmpty() || (alone.singleOrNull()?.kind == "mix" && changed.any { it != "mix" }))
        throw CannotMake("You muted or changed a sound that isn't separate in the video on Google Drive. Export this clip with Metal TV on your PC.")
    return alone.map { Sound(it.stream, gains[it.kind] ?: 1f) }.filter { it.gain > 0f }
}

/** Width and height, both even. Never bigger than the video itself is. */
fun sizeFor(width: Int, height: Int, crop: CropTo, short: Int): Pair<Int, Int> {
    val (shownW, shownH) = shown(crop, width.toFloat() / height).let { width * it.first to height * it.second }
    val scale = minOf(1f, short / minOf(shownW, shownH))
    fun even(side: Float) = (Math.round(side * scale / 2) * 2).coerceAtLeast(2)
    return even(shownW) to even(shownH)
}

/** How much of a picture's width and height the crop keeps, as fractions. [shape] is the picture's. */
fun shown(crop: CropTo, shape: Float): Pair<Float, Float> {
    val wanted = crop.shape ?: return 1f to 1f
    return if (wanted < shape) wanted / shape to 1f else 1f to shape / wanted
}

/** In bits per second: what looks good, or less if [maxBytes] is the most the file can have. Null if that's too little to look at. */
fun bitrateFor(short: Int, fps: Int, lengthMs: Long, maxBytes: Long? = null): Int? {
    val good = (short.toLong() * short * 16 / 9 * fps * 0.19).toInt().coerceAtLeast(1_000_000)
    if (maxBytes == null) return good
    val room = maxBytes * 8.0 * 0.93 / (lengthMs.coerceAtLeast(1) / 1000.0) - SOUND_BITRATE
    return if (room < 250_000) null else minOf(good.toDouble(), room).toInt()
}

const val SOUND_BITRATE = 160_000

/** A small file looks better with fewer pixels. */
fun shortFor(bitrate: Int): Int = when {
    bitrate >= 4_000_000 -> 1080
    bitrate >= 1_500_000 -> 720
    else -> 480
}
