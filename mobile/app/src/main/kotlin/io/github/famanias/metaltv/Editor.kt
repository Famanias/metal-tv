package io.github.famanias.metaltv

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap

/** Plays what's being edited. The areas and the crop are drawn over it, so it doesn't have them. */
interface EditPreview {
    /** More clips that a movie can have. */
    fun add(more: Map<String, EditSource>) {}
    /** Shows [movie] from now on, at [atMs]. */
    fun show(movie: Movie, atMs: Long)
    fun play()
    fun pause()
    fun seek(ms: Long)
    fun frame(clip: String, atMs: Long): ImageBitmap? = null
}

/** The real editor. `all` has every clip of [first], and what the clips hide. */
class Editor(
    first: Project,
    all: List<Clip>,
    private val preview: EditPreview,
    private val onSave: (Project) -> Unit,
    /** Finds out which clips to add, for [add]. */
    private val onAdd: () -> Unit = {},
    private val onClose: () -> Unit,
) : EditorActions {
    /** Also those that were taken out again: Undo brings them back. */
    var all = all; private set
    var project = first; private set
    var state by mutableStateOf(stateOf(first)); private set
    private val before = ArrayDeque<Project>()
    private val after = ArrayDeque<Project>()

    /** How it was when the finger went down. */
    private var held: Project? = null
    private var shown: Movie? = null
    /** For new IDs. A project that comes back can have some already. */
    private var made = 1 + ((first.parts.map { it.id } + first.areas.map { it.id }).mapNotNull { it.substringAfterLast('-').toIntOrNull() }.maxOrNull() ?: 0)

    init { showMovie() }

    private fun stateOf(project: Project, old: EditorState? = null): EditorState {
        val areas = project.areas.mapNotNull { area -> project.whenShown(area)?.let { (from, to) -> EditArea(area.id, area.box, from, to) } }
        return (old ?: EditorState(project.parts)).copy(
            parts = project.parts,
            chosenPart = old?.chosenPart.takeIf { id -> project.parts.any { it.id == id } } ?: project.parts.first().id,
            positionMs = (old?.positionMs ?: 0).coerceIn(0, project.lengthMs),
            shape = all.find { it.id == project.parts.first().clip }?.let(::shapeOf) ?: (16 / 9f),
            crop = project.crop, cropAt = project.cropAt, sounds = project.sounds(all), areas = areas,
            chosenArea = old?.chosenArea.takeIf { id -> areas.any { it.id == id } } ?: areas.lastOrNull()?.id,
            problem = null,
        )
    }

    private fun show(to: Project) {
        project = to
        state = stateOf(to, state).copy(canUndo = before.isNotEmpty(), canRedo = after.isNotEmpty())
    }

    /** The player starts again for this, so only once the finger is up. */
    private fun showMovie() {
        val movie = try {
            project.copy(areas = emptyList(), crop = CropTo.Original, cropAt = 0.5f).movie(all) { it.id }
        } catch (e: CannotMake) {
            return say(e.message)
        }
        if (movie == shown) return
        shown = movie
        preview.show(movie, state.positionMs)
    }

    /** One step to undo. */
    private fun step(to: Project) {
        settle()
        if (to == project) return
        keep(project)
        show(to)
        showMovie()
    }

    private fun keep(old: Project) {
        before += old
        if (before.size > MOST_STEPS) before.removeFirst()
        after.clear()
    }

    private fun drag(to: Project) {
        if (held == null) {
            held = project
            preview.pause()
        }
        show(to)
    }

    override fun settle() {
        val old = held ?: return
        held = null
        if (old == project) return
        keep(old)
        show(project)
        showMovie()
    }

    private fun go(from: ArrayDeque<Project>, to: ArrayDeque<Project>) {
        settle()
        val next = from.removeLastOrNull() ?: return
        to += project
        show(next)
        showMovie()
    }

    private fun say(problem: String?) { state = state.copy(problem = problem) }

    /** Nothing can be tapped twice meanwhile. */
    fun saving() { state = state.copy(saving = true, problem = null) }

    /** With why it didn't work, if it didn't. */
    fun saved(problem: String?) { state = state.copy(saving = false, problem = problem) }

    override fun close() = onClose()
    override fun save() {
        settle()
        preview.pause()
        onSave(project)
    }
    override fun undo() = go(before, after)
    override fun redo() = go(after, before)
    override fun togglePlay() = if (state.playing) preview.pause() else preview.play()
    override fun seek(ms: Long) {
        state = state.copy(positionMs = ms.coerceIn(0, project.lengthMs))
        preview.seek(state.positionMs)
    }
    override fun choose(tool: EditTool) {
        settle()
        state = state.copy(tool = tool, problem = null)
    }
    override fun choosePart(id: String) { state = state.copy(chosenPart = id) }

    override fun trim(id: String, startMs: Long, endMs: Long) {
        drag(project.copy(parts = project.parts.map { if (it.id == id) it.copy(startMs = startMs, endMs = endMs) else it }))
    }

    override fun split() {
        settle()
        if (project.parts.size >= MOST_PARTS) return say(FULL)
        var from = 0L
        for ((i, part) in project.parts.withIndex()) {
            val at = part.startMs + state.positionMs - from
            if (at in part.startMs + SHORTEST_PART..part.endMs - SHORTEST_PART) {
                val second = part.copy(id = "part-${made++}", startMs = at)
                step(project.copy(parts = project.parts.toMutableList().apply { set(i, part.copy(endMs = at)); add(i + 1, second) }))
                state = state.copy(chosenPart = second.id)
                return
            }
            from += part.lengthMs
        }
        say("Move the white line further from the ends of a part to split it.")
    }

    override fun removePart() {
        settle()
        val at = project.parts.indexOfFirst { it.id == state.chosenPart }
        if (at < 0 || project.parts.size < 2) return
        val parts = project.parts.filterIndexed { i, _ -> i != at }
        val start = parts.take(at).sumOf { it.lengthMs }
        // What's after it moves to its place, so that's where to look.
        state = state.copy(positionMs = start.coerceAtMost(parts.sumOf { it.lengthMs }), chosenPart = parts[at.coerceAtMost(parts.lastIndex)].id)
        step(project.copy(parts = parts))
    }

    override fun movePart(by: Int) {
        settle()
        val at = project.parts.indexOfFirst { it.id == state.chosenPart }
        val to = at + by
        if (at < 0 || to !in project.parts.indices) return
        val parts = project.parts.toMutableList().apply { add(to, removeAt(at)) }
        state = state.copy(positionMs = parts.take(to).sumOf { it.lengthMs })
        step(project.copy(parts = parts))
    }

    override fun addClips() {
        settle()
        preview.pause()
        if (project.parts.size >= MOST_PARTS) say(FULL) else onAdd()
    }

    /**
     * With what [clips] play, after the chosen part. [all] has them.
     * @throws CannotMake with why they don't fit.
     */
    fun with(clips: List<String>, all: List<Clip>): Project {
        val new = newVideo(clips.flatMap { id -> cutsOf(all.find { it.id == id } ?: throw CannotMake("This clip isn't on Google Drive anymore.")) }, all)
            .parts.map { it.copy(id = "part-${made++}") }
        val at = project.parts.indexOfFirst { it.id == state.chosenPart }.let { if (it < 0) project.parts.size else it + 1 }
        val joined = project.copy(parts = project.parts.take(at) + new + project.parts.drop(at))
        if (joined.parts.size > MOST_PARTS) throw CannotMake(FULL)
        try {
            joined.movie(all) { it.id }
        } catch (_: CannotMake) {
            // Each of them can be made by itself, so it's what was changed here.
            throw CannotMake("This clip has all its sounds in one, so the sounds you changed can't be changed in it. Set them back to normal first, on your PC if you changed them there.")
        }
        return joined
    }

    /** One step to undo. [to] is from [with], and the videos of [clips] are here now. */
    fun add(to: Project, clips: List<Clip>) {
        settle()
        val ids = clips.map { it.id }.toSet()
        all = all.filter { it.id !in ids } + clips
        val first = to.parts.indexOfFirst { part -> project.parts.none { it.id == part.id } }
        val timed = project.canTimeAreas && !to.canTimeAreas && project.areas.any { it.spans != null }
        // To see what was added right away.
        state = state.copy(positionMs = to.parts.take(first.coerceAtLeast(0)).sumOf { it.lengthMs })
        keep(project)
        show(to)
        state = state.copy(chosenPart = to.parts.getOrNull(first)?.id ?: state.chosenPart)
        showMovie()
        if (timed) say("With another clip in it, what you hid is hidden all the time.")
    }

    override fun crop(to: CropTo) { if (to != project.crop) step(project.copy(crop = to, cropAt = 0.5f)) }
    override fun moveCrop(at: Float) = drag(project.copy(cropAt = at))

    /** Null if it can't be changed, after saying why. */
    private fun volume(kind: String, gain: Float, muted: Boolean): Project? {
        if (project.isLocked(kind, all)) {
            say(if (project.clip != null) "You muted this on your PC, so it stays muted." else "It's muted in these clips, so it stays muted.")
            return null
        }
        val new = Volume(kind, gain, muted, phone = true)
        val changed = project.copy(volumes = project.volumes.filter { it.kind != kind } + listOfNotNull(new.takeIf { muted || gain != 1f }))
        return try {
            changed.also { it.movie(all) { clip -> clip.id } }
        } catch (_: CannotMake) {
            say("One of the clips has all its sounds in one, so this can't be changed by itself. Change “All sound” instead.")
            null
        }
    }

    override fun setGain(kind: String, gain: Float) {
        volume(kind, gain, muted = gain == 0f)?.let(::drag)
    }
    override fun setMuted(kind: String, muted: Boolean) {
        val gain = project.volumes.find { it.kind == kind }?.gain ?: 1f
        volume(kind, if (!muted && gain == 0f) 1f else gain, muted)?.let(::step)
    }

    override fun addArea() {
        val area = HiddenArea("area-${made++}", HiddenBox(0.35f, 0.35f, 0.3f, 0.3f))
        step(project.copy(areas = project.areas + area))
        state = state.copy(chosenArea = area.id)
    }

    override fun removeArea() = step(project.copy(areas = project.areas.filterNot { it.id == state.chosenArea }))
    override fun chooseArea(id: String) { state = state.copy(chosenArea = id) }
    private fun area(id: String, change: (HiddenArea) -> HiddenArea) =
        drag(project.copy(areas = project.areas.map { if (it.id == id) change(it) else it }))
    override fun moveArea(id: String, box: HiddenBox) = area(id) { it.copy(box = box) }
    override fun timeArea(id: String, fromMs: Long, toMs: Long) {
        if (!project.canTimeAreas) return say("This clip has parts of other clips, so an area is hidden all the time.")
        area(id) { project.timed(it, fromMs, toMs) }
    }

    override fun frame(clip: String, atMs: Long): ImageBitmap? = preview.frame(clip, atMs)

    /** From the player. A finger on the timeline knows better where it is. */
    fun follow(playing: Boolean, positionMs: Long?) {
        if (held != null) return
        state = state.copy(playing = playing, positionMs = positionMs?.coerceIn(0, project.lengthMs) ?: state.positionMs)
    }

    fun cannotShow() = say("This phone can't show a preview of this. You can still save it.")

    private companion object {
        const val MOST_STEPS = 100
        const val FULL = "A video can have $MOST_PARTS parts at most."
    }
}

/** In milliseconds. */
const val SHORTEST_PART = 500L

/** As many as the PC takes. */
const val MOST_PARTS = 100
