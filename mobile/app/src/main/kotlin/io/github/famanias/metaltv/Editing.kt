package io.github.famanias.metaltv

import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

enum class EditTool { Cut, Crop, Sound, Hide }

/** [shape] is width divided by height. Null keeps the video's own. */
@Serializable
enum class CropTo(val label: String, val shape: Float?) {
    @SerialName("original") Original("Original", null),
    @SerialName("tall") Tall("9:16", 9 / 16f),
    @SerialName("square") Square("1:1", 1f),
}

/** One piece of the timeline: this much of a video. [id] stays the same while it's trimmed. */
@Serializable
data class EditPart(val id: String, val clip: String, val startMs: Long, val endMs: Long, val clipMs: Long) {
    val lengthMs: Long get() = endMs - startMs
}

/** [kind] is game, voice, mic or mix. [gain] is from 0 to 1, or up to 2 if the PC made it louder. */
data class EditSound(val kind: String, val label: String, val gain: Float = 1f, val muted: Boolean = false)

/** Covered from [fromMs] to [toMs] on the timeline. */
data class EditArea(val id: String, val box: HiddenBox, val fromMs: Long, val toMs: Long)

data class EditorState(
    val parts: List<EditPart>,
    /** [EditPart.id] */
    val chosenPart: String? = parts.firstOrNull()?.id,
    val positionMs: Long = 0,
    val playing: Boolean = false,
    val tool: EditTool = EditTool.Cut,
    /** Of the video: width divided by height. */
    val shape: Float = 16 / 9f,
    val crop: CropTo = CropTo.Original,
    /** The middle of the crop, as a fraction of the room it has: 0 is at the left or top, 1 at the other side. */
    val cropAt: Float = 0.5f,
    val sounds: List<EditSound> = emptyList(),
    val areas: List<EditArea> = emptyList(),
    /** [EditArea.id] */
    val chosenArea: String? = null,
    val canUndo: Boolean = false,
    val canRedo: Boolean = false,
    val saving: Boolean = false,
    /** A whole sentence for the user. */
    val problem: String? = null,
) {
    val lengthMs: Long get() = parts.sumOf { it.lengthMs }
}

/**
 * What the editor asks for. While a finger is down, the same call comes again and again, and then
 * [settle] once: that's one step to undo.
 */
interface EditorActions {
    fun close()
    fun save()
    fun undo()
    fun redo()
    fun togglePlay()
    fun seek(ms: Long)
    fun choose(tool: EditTool)
    fun choosePart(id: String)
    fun trim(id: String, startMs: Long, endMs: Long)
    /** At the playhead. */
    fun split()
    fun removePart()
    /** Trades places with the part before it, or with 1 after it. */
    fun movePart(by: Int)
    /** Asks which ones, to put them after the chosen part. */
    fun addClips()
    fun crop(to: CropTo)
    fun moveCrop(at: Float)
    fun setGain(kind: String, gain: Float)
    fun setMuted(kind: String, muted: Boolean)
    fun addArea()
    fun removeArea()
    fun chooseArea(id: String)
    fun moveArea(id: String, box: HiddenBox)
    fun timeArea(id: String, fromMs: Long, toMs: Long)
    fun settle()

    /** A small picture of [clip] at [atMs] for the timeline, or null while there's none. */
    fun frame(clip: String, atMs: Long): ImageBitmap? = null
}

/** A clip in a video made of several. [id] tells two of the same clip apart. */
data class JoinItem(val id: String, val clip: Clip, val lengthMs: Long)
