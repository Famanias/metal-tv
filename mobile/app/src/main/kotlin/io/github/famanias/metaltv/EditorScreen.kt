package io.github.famanias.metaltv

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlin.math.roundToInt

/** The least that an area covers, as a fraction of the picture. */
private const val SMALLEST_AREA = 0.05f

/** [video] fills the room it gets with the picture at the playhead. */
@Composable
fun EditorScreen(state: EditorState, actions: EditorActions, video: @Composable () -> Unit) {
    val leave = askBeforeLeaving(state.canUndo && !state.saving, actions::close)
    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))) {
        EditorHeader(state, actions, leave)
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            val height = minOf(maxWidth / state.shape, maxHeight * 0.55f)
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                Box(Modifier.fillMaxWidth().height(height).background(Color.Black), Alignment.Center) {
                    Box(Modifier.aspectRatio(state.shape)) {
                        video()
                        Areas(state, actions)
                        if (state.tool == EditTool.Crop || state.crop != CropTo.Original) CropFrame(state, actions)
                    }
                }
                PlayRow(state, actions)
                Strip(state, actions)
                Column(
                    Modifier.fillMaxWidth().padding(horizontal = Metal.Margin, vertical = 18.dp),
                    Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally,
                ) {
                    state.problem?.let { Text(it, style = Metal.Small.copy(color = Metal.Text), textAlign = TextAlign.Center) }
                    when (state.tool) {
                        EditTool.Cut -> {
                            Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                                MetalButton("Split", Modifier.weight(1f), R.drawable.ic_cut, onTap = actions::split)
                                MetalButton("Remove", Modifier.weight(1f), R.drawable.ic_delete, enabled = state.parts.size > 1, onTap = actions::removePart)
                            }
                            if (state.parts.size > 1) {
                                val at = state.parts.indexOfFirst { it.id == state.chosenPart }
                                Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                                    MetalButton("Move Left", Modifier.weight(1f), enabled = at > 0) { actions.movePart(-1) }
                                    MetalButton("Move Right", Modifier.weight(1f), enabled = at in 0 until state.parts.lastIndex) { actions.movePart(1) }
                                }
                            }
                            MetalButton("Add Clip", Modifier.fillMaxWidth(), R.drawable.ic_plus, onTap = actions::addClips)
                        }
                        EditTool.Crop -> {
                            Segments(CropTo.entries, state.crop, Modifier.width(270.dp), fill = true, label = { it.label }, onChoose = actions::crop)
                            if (state.crop != CropTo.Original) Text("Drag the frame to choose what stays in view.", style = Metal.Small)
                        }
                        EditTool.Sound -> Sounds(state.sounds, actions)
                        EditTool.Hide -> {
                            Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                                MetalButton("Add Area", Modifier.weight(1f), R.drawable.ic_plus, onTap = actions::addArea)
                                MetalButton("Remove", Modifier.weight(1f), R.drawable.ic_delete, enabled = state.chosenArea != null, onTap = actions::removeArea)
                            }
                            Text(
                                if (state.areas.isEmpty()) "Cover a part of the picture, such as a name." else "Drag the bar to choose when it's hidden.",
                                style = Metal.Small, textAlign = TextAlign.Center,
                            )
                        }
                    }
                }
            }
        }
        BottomBar {
            for ((tool, icon) in Tools) BarItem(icon, tool.name, tool == state.tool) { actions.choose(tool) }
        }
    }
}

private val Tools = listOf(
    EditTool.Cut to R.drawable.ic_cut, EditTool.Crop to R.drawable.ic_crop,
    EditTool.Sound to R.drawable.ic_sound, EditTool.Hide to R.drawable.ic_hide,
)

@Composable
private fun EditorHeader(state: EditorState, actions: EditorActions, onLeave: () -> Unit) = Column {
    Row(
        Modifier.fillMaxWidth().height(60.dp).padding(start = 4.dp, end = Metal.Margin),
        Arrangement.spacedBy(2.dp), Alignment.CenterVertically,
    ) {
        IconTap(R.drawable.ic_close, "Close", onTap = onLeave)
        Text("Edit clip", Modifier.weight(1f).semantics { heading() }, style = Metal.Heading, maxLines = 1, overflow = TextOverflow.Ellipsis)
        StepTap(R.drawable.ic_undo, "Undo", state.canUndo, actions::undo)
        StepTap(R.drawable.ic_redo, "Redo", state.canRedo, actions::redo)
        Box(
            Modifier.padding(start = 6.dp).alpha(if (state.saving) 0.5f else 1f).clip(RoundedCornerShape(Metal.Radius)).background(Metal.Amber)
                .clickable(!state.saving, role = Role.Button, onClick = actions::save).heightIn(min = 36.dp).padding(horizontal = 13.dp),
            Alignment.Center,
        ) { Text(if (state.saving) "Saving…" else "Save", style = Metal.Title.copy(fontSize = 15.sp, color = Metal.Canvas)) }
    }
    HorizontalDivider(color = Metal.Border)
}

@Composable
private fun StepTap(icon: Int, says: String, enabled: Boolean, onTap: () -> Unit) = Box(
    Modifier.size(40.dp, 48.dp).clip(CircleShape).clickable(enabled, role = Role.Button, onClick = onTap), Alignment.Center,
) { MetalIcon(icon, says, if (enabled) Metal.TextSecondary else Metal.BorderStrong) }

@Composable
private fun PlayRow(state: EditorState, actions: EditorActions) = Box(Modifier.fillMaxWidth().padding(horizontal = Metal.Margin, vertical = 8.dp)) {
    Text(
        buildAnnotatedString {
            append(formatDuration(state.positionMs / 1000.0))
            withStyle(SpanStyle(Metal.TextSecondary)) { append(" / ${formatDuration(state.lengthMs / 1000.0)}") }
        },
        Modifier.align(Alignment.CenterStart), style = Metal.Numbers,
    )
    Box(Modifier.align(Alignment.Center).size(48.dp).clip(CircleShape).clickable(role = Role.Button, onClick = actions::togglePlay), Alignment.Center) {
        Box(Modifier.size(34.dp).background(Metal.Text, CircleShape), Alignment.Center) {
            val (icon, says) = if (state.playing) R.drawable.ic_pause to "Pause" else R.drawable.ic_play to "Play"
            MetalIcon(icon, says, Metal.Canvas, 20.dp)
        }
    }
}

/** What to write above the strip: a few round times. */
fun ticksFor(lengthMs: Long): List<Long> {
    val step = longArrayOf(1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600).map { it * 1000 }.firstOrNull { lengthMs / it < 4 } ?: 3_600_000
    return (0..lengthMs step step).toList()
}

private val Handle = 13.dp
private val StripHeight = 55.dp

/** The parts side by side with their times above, the playhead over them, and when an area is hidden below. */
@Composable
private fun Strip(state: EditorState, actions: EditorActions) = BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = Metal.Margin)) {
    val total = state.lengthMs.coerceAtLeast(1)
    val wide = with(LocalDensity.current) { maxWidth.toPx() }
    // What the fingers read while they're down, though the state changes under them.
    val now by rememberUpdatedState(state)
    fun at(x: Float) = (x / wide * total).toLong().coerceIn(0, state.lengthMs)
    Column {
        Layout({ for (tick in ticksFor(state.lengthMs)) Text(formatDuration(tick / 1000.0), style = Metal.Numbers.copy(fontSize = 12.sp, color = Metal.TextSecondary)) }) { texts, limits ->
            val boxes = texts.map { it.measure(Constraints()) }
            layout(limits.maxWidth, (boxes.maxOfOrNull { it.height } ?: 0) + 8.dp.roundToPx()) {
                var end = -1
                for ((box, tick) in boxes.zip(ticksFor(state.lengthMs))) {
                    val x = (limits.maxWidth * tick / total).toInt()
                    if (x <= end || x + box.width > limits.maxWidth) continue
                    box.place(x, 0)
                    end = x + box.width
                }
            }
        }
        Box(
            Modifier.fillMaxWidth().height(StripHeight + 12.dp).systemGestureExclusion()
                .semantics {
                    contentDescription = "Timeline"
                    stateDescription = "${formatDuration(state.positionMs / 1000.0)} of ${formatDuration(state.lengthMs / 1000.0)}"
                    progressBarRangeInfo = ProgressBarRangeInfo((state.positionMs.toFloat() / total).coerceIn(0f, 1f), 0f..1f)
                    setProgress { actions.seek((it * total).toLong()); true }
                }
                .pointerInput(total, wide) { detectHorizontalDragGestures { change, _ -> actions.seek(at(change.position.x)) } }
                .pointerInput(total, wide) {
                    detectTapGestures { tap ->
                        val ms = at(tap.x)
                        partAt(now.parts, ms)?.let { actions.choosePart(it.id) }
                        actions.seek(ms)
                    }
                },
            Alignment.CenterStart,
        ) {
            Row(Modifier.fillMaxWidth().height(StripHeight), Arrangement.spacedBy(3.dp)) {
                for (part in state.parts) Part(
                    part, part.id == state.chosenPart, actions, wide / total,
                    Modifier.weight((part.lengthMs.toFloat() / total).coerceAtLeast(0.02f)),
                ) { now.parts.find { it.id == part.id } ?: part }
            }
            Canvas(Modifier.fillMaxSize()) {
                val x = state.positionMs.toFloat() / total * size.width
                val half = 1.dp.toPx()
                drawRoundRect(Metal.Text, Offset((x - half).coerceIn(0f, size.width - 2 * half), 0f), Size(2 * half, size.height), CornerRadius(half))
            }
        }
        val area = state.areas.find { it.id == state.chosenArea }
        if (state.tool == EditTool.Hide && area != null) AreaBar(area, state.lengthMs, wide, actions) { now.areas.find { it.id == area.id } ?: area }
    }
}

/** The part that plays at [ms] on the timeline. */
fun partAt(parts: List<EditPart>, ms: Long): EditPart? {
    var end = 0L
    return parts.firstOrNull { end += it.lengthMs; ms < end } ?: parts.lastOrNull()
}

@Composable
private fun Part(part: EditPart, chosen: Boolean, actions: EditorActions, pxPerMs: Float, modifier: Modifier, now: () -> EditPart) {
    val shape = RoundedCornerShape(Metal.Radius)
    BoxWithConstraints(modifier.fillMaxHeight().clip(shape).background(Metal.Control).semantics { selected = chosen; contentDescription = "Part of ${formatDuration(part.lengthMs / 1000.0)}" }) {
        // As many pictures as fit in their own shape. They're only as big as shown.
        val count = (maxWidth / (StripHeight * 1.6f)).roundToInt().coerceIn(1, 12)
        Row(Modifier.fillMaxSize().alpha(if (chosen) 1f else 0.6f)) {
            for (i in 0 until count) {
                val frame = actions.frame(part.clip, part.startMs + part.lengthMs * (2 * i + 1) / (2 * count))
                Box(Modifier.weight(1f).fillMaxHeight()) { if (frame != null) Image(frame, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
            }
        }
        Box(Modifier.matchParentSize().border(if (chosen) 2.dp else 1.dp, if (chosen) Metal.Amber else Metal.BorderStrong, shape))
        if (chosen && maxWidth > Handle * 3) {
            TrimHandle(Alignment.CenterStart, "Start", actions::settle) { move ->
                val it = now()
                actions.trim(it.id, (it.startMs + (move / pxPerMs).toLong()).coerceIn(0, (it.endMs - SHORTEST_PART).coerceAtLeast(0)), it.endMs)
            }
            TrimHandle(Alignment.CenterEnd, "End", actions::settle) { move ->
                val it = now()
                actions.trim(it.id, it.startMs, (it.endMs + (move / pxPerMs).toLong()).coerceIn(minOf(it.startMs + SHORTEST_PART, it.clipMs), it.clipMs))
            }
        }
    }
}

/** An end of the chosen part to drag. */
@Composable
private fun BoxScope.TrimHandle(side: Alignment, says: String, onDone: () -> Unit, onMove: (Float) -> Unit) {
    val move by rememberUpdatedState(onMove)
    val done by rememberUpdatedState(onDone)
    Box(
        Modifier.align(side).width(Handle).fillMaxHeight().background(Metal.Amber).semantics { contentDescription = says }
            .pointerInput(Unit) {
                detectHorizontalDragGestures(onDragEnd = { done() }, onDragCancel = { done() }) { change, by -> change.consume(); move(by) }
            },
        Alignment.Center,
    ) { Box(Modifier.size(3.dp, 16.dp).background(Metal.Canvas, CircleShape)) }
}

/** When an area is hidden: its ends can be dragged, and in between all of it. */
@Composable
private fun AreaBar(area: EditArea, totalMs: Long, wide: Float, actions: EditorActions, now: () -> EditArea) {
    val total = totalMs.coerceAtLeast(1)
    val latest by rememberUpdatedState(now)
    Canvas(
        Modifier.fillMaxWidth().height(28.dp).systemGestureExclusion()
            .semantics { contentDescription = "Hidden from ${formatDuration(area.fromMs / 1000.0)} to ${formatDuration(area.toMs / 1000.0)}" }
            .pointerInput(area.id, total, wide) {
                var grip = 0
                var moved = 0f
                var start = area
                detectHorizontalDragGestures(
                    onDragStart = { at ->
                        start = latest()
                        moved = 0f
                        val (from, to) = start.fromMs * wide / total to start.toMs * wide / total
                        val reach = minOf(20.dp.toPx(), (to - from) / 3)
                        grip = if (at.x < from + reach) -1 else if (at.x > to - reach) 1 else 0
                    },
                    onDragEnd = actions::settle, onDragCancel = actions::settle,
                ) { change, by ->
                    change.consume()
                    moved += by
                    val ms = (moved / wide * total).toLong()
                    val length = start.toMs - start.fromMs
                    val from = if (grip == 1) start.fromMs else (start.fromMs + ms).coerceIn(0, (if (grip == 0) total - length else start.toMs - SHORTEST_PART).coerceAtLeast(0))
                    val to = when (grip) {
                        -1 -> start.toMs
                        0 -> from + length
                        else -> (start.toMs + ms).coerceIn(minOf(start.fromMs + SHORTEST_PART, total), total)
                    }
                    actions.timeArea(start.id, from, to)
                }
            },
    ) {
        val thick = 6.dp.toPx()
        val (from, to) = area.fromMs.toFloat() / total * size.width to area.toMs.toFloat() / total * size.width
        val y = 5.dp.toPx()
        drawRoundRect(Metal.BorderStrong, Offset(0f, y + thick / 3), Size(size.width, thick / 3), CornerRadius(thick))
        drawRoundRect(Metal.Amber, Offset(from, y), Size((to - from).coerceAtLeast(thick), thick), CornerRadius(thick))
    }
}

/** How much of the picture's width and height the crop keeps. */
fun cropSize(shape: Float, crop: CropTo): Pair<Float, Float> {
    val to = crop.shape ?: return 1f to 1f
    return if (to < shape) to / shape to 1f else 1f to shape / to
}

/** The part of the picture that stays. The rest is darker. */
@Composable
private fun CropFrame(state: EditorState, actions: EditorActions) {
    val latest by rememberUpdatedState(state)
    val dragging = state.tool == EditTool.Crop && state.crop != CropTo.Original
    Canvas(
        Modifier.fillMaxSize().then(
            if (!dragging) Modifier
            else Modifier.semantics { contentDescription = "What stays in view" }.pointerInput(state.crop, state.shape) {
                detectDragGestures(onDragEnd = actions::settle, onDragCancel = actions::settle) { change, by ->
                    change.consume()
                    val (w, h) = cropSize(latest.shape, latest.crop)
                    val room = if (w < 1) size.width * (1 - w) else size.height * (1 - h)
                    if (room > 0) actions.moveCrop((latest.cropAt + (if (w < 1) by.x else by.y) / room).coerceIn(0f, 1f))
                }
            },
        ),
    ) {
        val (w, h) = cropSize(state.shape, state.crop)
        val box = Size(size.width * w, size.height * h)
        val from = Offset((size.width - box.width) * state.cropAt, (size.height - box.height) * state.cropAt)
        val dark = Color.Black.copy(alpha = 0.6f)
        if (w < 1) {
            drawRect(dark, size = Size(from.x, size.height))
            drawRect(dark, Offset(from.x + box.width, 0f), Size(size.width - from.x - box.width, size.height))
        } else if (h < 1) {
            drawRect(dark, size = Size(size.width, from.y))
            drawRect(dark, Offset(0f, from.y + box.height), Size(size.width, size.height - from.y - box.height))
        }
        if (!dragging) return@Canvas
        for (i in 1..2) {
            val thin = Metal.Text.copy(alpha = 0.35f)
            drawLine(thin, from + Offset(box.width * i / 3, 0f), from + Offset(box.width * i / 3, box.height))
            drawLine(thin, from + Offset(0f, box.height * i / 3), from + Offset(box.width, box.height * i / 3))
        }
        val line = 1.5.dp.toPx()
        drawRect(Metal.Amber, from + Offset(line / 2, line / 2), Size(box.width - line, box.height - line), style = Stroke(line))
        val (long, thick) = 20.dp.toPx() to 4.dp.toPx()
        for (right in listOf(false, true)) for (low in listOf(false, true)) {
            val corner = from + Offset(if (right) box.width else 0f, if (low) box.height else 0f)
            drawRect(Metal.Amber, corner - Offset(if (right) long else 0f, if (low) thick else 0f), Size(long, thick))
            drawRect(Metal.Amber, corner - Offset(if (right) thick else 0f, if (low) long else 0f), Size(thick, long))
        }
    }
}

/** Covers what's hidden at the playhead. With the Hide tool, tapping one chooses it, and the chosen one can be moved. */
@Composable
private fun Areas(state: EditorState, actions: EditorActions) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val hiding = state.tool == EditTool.Hide
    val latest by rememberUpdatedState(state)
    for (area in state.areas) {
        val chosen = hiding && area.id == state.chosenArea
        if (!chosen && state.positionMs !in area.fromMs..area.toMs) continue
        val box = area.box
        // The chosen one lets through a little of what's under it, to put it in the right place.
        Box(
            Modifier.offset(maxWidth * box.x, maxHeight * box.y).size(maxWidth * box.w, maxHeight * box.h)
                .background(Color.Black.copy(alpha = if (chosen) 0.75f else 1f))
                .then(if (hiding && !chosen) Modifier.clickable(onClickLabel = "Choose") { actions.chooseArea(area.id) } else Modifier),
        )
        if (chosen) Canvas(
            Modifier.fillMaxSize().semantics { contentDescription = "Hidden area" }.pointerInput(area.id) {
                var grip: Pair<Int, Int>? = null
                detectDragGestures(
                    onDragStart = { at ->
                        val it = latest.areas.find { it.id == area.id }?.box ?: return@detectDragGestures
                        val reach = 24.dp.toPx()
                        val (left, right) = it.x * size.width to (it.x + it.w) * size.width
                        val (top, bottom) = it.y * size.height to (it.y + it.h) * size.height
                        // The nearest corner, if one is close. Otherwise all of it, from inside.
                        val x = if (abs(at.x - left) < abs(at.x - right)) -1 else 1
                        val y = if (abs(at.y - top) < abs(at.y - bottom)) -1 else 1
                        val corner = abs(at.x - if (x < 0) left else right) < reach && abs(at.y - if (y < 0) top else bottom) < reach
                        grip = if (corner) x to y else if (at.x in left..right && at.y in top..bottom) 0 to 0 else null
                    },
                    onDragEnd = actions::settle, onDragCancel = actions::settle,
                ) { change, by ->
                    val (x, y) = grip ?: return@detectDragGestures
                    val it = latest.areas.find { it.id == area.id }?.box ?: return@detectDragGestures
                    change.consume()
                    actions.moveArea(area.id, it.dragged(x, y, by.x / size.width, by.y / size.height))
                }
            },
        ) {
            val from = Offset(box.x * size.width, box.y * size.height)
            val area = Size(box.w * size.width, box.h * size.height)
            drawRect(Metal.Amber, from, area, style = Stroke(1.5.dp.toPx()))
            for (x in 0..1) for (y in 0..1) drawCircle(Metal.Text, 5.dp.toPx(), from + Offset(area.width * x, area.height * y))
        }
    }
}

/** Moved by the corner [x], [y] (-1 or 1 each), or as a whole with 0, 0. It stays in the picture. */
fun HiddenBox.dragged(x: Int, y: Int, byX: Float, byY: Float): HiddenBox {
    fun side(at: Float, size: Float, grip: Int, by: Float): Pair<Float, Float> = when (grip) {
        0 -> (at + by).coerceIn(0f, 1 - size) to size
        -1 -> (at + by).coerceIn(0f, at + size - SMALLEST_AREA).let { it to at + size - it }
        else -> at to (size + by).coerceIn(SMALLEST_AREA, 1 - at)
    }
    val (newX, newW) = side(this.x, w, x, byX)
    val (newY, newH) = side(this.y, h, y, byY)
    return HiddenBox(newX, newY, newW, newH)
}

@Composable
private fun Sounds(sounds: List<EditSound>, actions: EditorActions) = Column(Modifier.fillMaxWidth().panel()) {
    if (sounds.isEmpty()) Text("This video has no sound.", Modifier.padding(18.dp), style = Metal.Body.copy(color = Metal.TextSecondary))
    for ((i, sound) in sounds.withIndex()) {
        if (i > 0) Line(Metal.Margin)
        Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(start = 6.dp, end = Metal.Margin), verticalAlignment = Alignment.CenterVertically) {
            val mic = sound.kind == "mic"
            val icon = if (mic) (if (sound.muted) R.drawable.ic_mic_off else R.drawable.ic_mic) else if (sound.muted) R.drawable.ic_sound_off else R.drawable.ic_sound
            IconTap(icon, if (sound.muted) "Unmute ${sound.label}" else "Mute ${sound.label}", Metal.Text) { actions.setMuted(sound.kind, !sound.muted) }
            Text(sound.label, Modifier.width(100.dp), style = Metal.Title.copy(fontSize = 15.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Slider(if (sound.muted) 0f else sound.gain.coerceAtMost(1f), "Volume of ${sound.label}", Modifier.weight(1f), actions::settle) { actions.setGain(sound.kind, it) }
            Text(
                if (sound.muted) "Muted" else "${(sound.gain * 100).roundToInt()}%", Modifier.width(56.dp),
                style = Metal.Body.copy(color = if (sound.muted) Metal.TextSecondary else Metal.Text), textAlign = TextAlign.End, maxLines = 1,
            )
        }
    }
}

/** From 0 to 1. */
@Composable
private fun Slider(value: Float, says: String, modifier: Modifier, onDone: () -> Unit, onChange: (Float) -> Unit) {
    val change by rememberUpdatedState(onChange)
    val done by rememberUpdatedState(onDone)
    Canvas(
        modifier.height(48.dp).semantics {
            contentDescription = says
            progressBarRangeInfo = ProgressBarRangeInfo(value, 0f..1f)
            setProgress { change(it.coerceIn(0f, 1f)); done(); true }
        }.pointerInput(Unit) {
            val side = 7.dp.toPx()
            fun at(x: Float) = ((x - side) / (size.width - 2 * side)).coerceIn(0f, 1f)
            detectHorizontalDragGestures(onDragEnd = { done() }, onDragCancel = { done() }) { drag, _ -> drag.consume(); change(at(drag.position.x)) }
        }.pointerInput(Unit) {
            val side = 7.dp.toPx()
            detectTapGestures { change(((it.x - side) / (size.width - 2 * side)).coerceIn(0f, 1f)); done() }
        },
    ) {
        val side = 7.dp.toPx()
        val thick = 4.dp.toPx()
        val x = side + (size.width - 2 * side) * value
        drawRoundRect(Metal.BorderStrong, Offset(side, center.y - thick / 2), Size(size.width - 2 * side, thick), CornerRadius(thick))
        drawRoundRect(Metal.Amber, Offset(side, center.y - thick / 2), Size(x - side, thick), CornerRadius(thick))
        drawCircle(Metal.Text, 6.5.dp.toPx(), Offset(x, center.y))
    }
}
