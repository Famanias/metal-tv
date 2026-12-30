package io.github.famanias.metaltv

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** Edits that only live on the screen, until the real editor is built. Undo goes back one step at a time. */
class SketchEditor(clips: List<Clip>, private val onClose: () -> Unit) : EditorActions {
    var state by mutableStateOf(first(clips)); private set
    private val before = mutableListOf<EditorState>()
    private val after = mutableListOf<EditorState>()

    /** How it was when the finger went down. */
    private var held: EditorState? = null
    private var made = 0

    private fun step(to: EditorState) {
        before += state
        after.clear()
        show(to)
    }

    private fun drag(to: EditorState) {
        if (held == null) held = state
        show(to)
    }

    private fun show(to: EditorState) {
        state = to.copy(positionMs = to.positionMs.coerceIn(0, to.lengthMs), canUndo = before.isNotEmpty(), canRedo = after.isNotEmpty())
    }

    /** What's being looked at isn't an edit, so it stays. */
    private fun go(from: MutableList<EditorState>, to: MutableList<EditorState>) {
        val next = from.removeLastOrNull() ?: return
        to += state
        show(next.copy(tool = state.tool, positionMs = state.positionMs, playing = state.playing))
    }

    override fun settle() {
        held?.let {
            before += it
            after.clear()
            show(state)
        }
        held = null
    }

    override fun close() = onClose()
    override fun save() = onClose()
    override fun undo() = go(before, after)
    override fun redo() = go(after, before)
    override fun togglePlay() { state = state.copy(playing = !state.playing) }
    override fun seek(ms: Long) = show(state.copy(positionMs = ms))
    override fun choose(tool: EditTool) { state = state.copy(tool = tool) }
    override fun choosePart(id: String) { state = state.copy(chosenPart = id) }

    override fun trim(id: String, startMs: Long, endMs: Long) =
        drag(state.copy(parts = state.parts.map { if (it.id == id) it.copy(startMs = startMs, endMs = endMs) else it }))

    override fun split() {
        var from = 0L
        for ((i, part) in state.parts.withIndex()) {
            val at = part.startMs + state.positionMs - from
            if (at in part.startMs + SHORTEST_PART..part.endMs - SHORTEST_PART) {
                val second = part.copy(id = "${part.id}-${made++}", startMs = at)
                val parts = state.parts.toMutableList().apply { set(i, part.copy(endMs = at)); add(i + 1, second) }
                return step(state.copy(parts = parts, chosenPart = second.id))
            }
            from += part.lengthMs
        }
    }

    override fun removePart() {
        val at = state.parts.indexOfFirst { it.id == state.chosenPart }
        if (at < 0 || state.parts.size < 2) return
        val parts = state.parts.filterIndexed { i, _ -> i != at }
        step(state.copy(parts = parts, chosenPart = parts[at.coerceAtMost(parts.lastIndex)].id))
    }

    override fun crop(to: CropTo) = step(state.copy(crop = to, cropAt = 0.5f))
    override fun moveCrop(at: Float) = drag(state.copy(cropAt = at))
    private fun sound(kind: String, change: (EditSound) -> EditSound) =
        state.copy(sounds = state.sounds.map { if (it.kind == kind) change(it) else it })
    override fun setGain(kind: String, gain: Float) = drag(sound(kind) { it.copy(gain = gain, muted = gain == 0f) })
    override fun setMuted(kind: String, muted: Boolean) =
        step(sound(kind) { it.copy(muted = muted, gain = if (!muted && it.gain == 0f) 1f else it.gain) })

    override fun addArea() {
        val area = EditArea("area-${made++}", HiddenBox(0.35f, 0.35f, 0.3f, 0.3f), 0, state.lengthMs)
        step(state.copy(areas = state.areas + area, chosenArea = area.id))
    }

    override fun removeArea() {
        val areas = state.areas.filterNot { it.id == state.chosenArea }
        if (areas.size < state.areas.size) step(state.copy(areas = areas, chosenArea = areas.lastOrNull()?.id))
    }

    override fun chooseArea(id: String) { state = state.copy(chosenArea = id) }
    private fun area(id: String, change: (EditArea) -> EditArea) =
        drag(state.copy(areas = state.areas.map { if (it.id == id) change(it) else it }))
    override fun moveArea(id: String, box: HiddenBox) = area(id) { it.copy(box = box) }
    override fun timeArea(id: String, fromMs: Long, toMs: Long) = area(id) { it.copy(fromMs = fromMs, toMs = toMs) }

    private companion object {
        fun first(clips: List<Clip>) = EditorState(
            clips.mapIndexed { i, clip ->
                val ms = ((clip.details?.durationSecs ?: 0.0) * 1000).toLong()
                EditPart("$i ${clip.id}", clip.id, 0, ms, ms)
            },
            sounds = listOf(EditSound("game", "Game"), EditSound("mic", "Microphone")),
        )
    }
}

/** In milliseconds. */
const val SHORTEST_PART = 500L
