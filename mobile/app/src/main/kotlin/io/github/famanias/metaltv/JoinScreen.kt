package io.github.famanias.metaltv

import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import kotlinx.coroutines.flow.collectLatest
import java.io.File

@Composable
fun JoinScreen(
    items: List<JoinItem>, picture: (Clip) -> File?, onMove: (from: Int, to: Int) -> Unit, onRemove: (id: String) -> Unit,
    onAdd: () -> Unit, onContinue: () -> Unit, onClose: () -> Unit,
) {
    val list = rememberLazyListState()
    val drag = remember { RowDrag(list) }
    val now by rememberUpdatedState(items)
    val move by rememberUpdatedState(onMove)
    drag.onMove = { from, to -> move(from, to) }
    drag.count = { now.size }
    // Near an edge the list goes on by itself.
    LaunchedEffect(drag) {
        snapshotFlow { drag.overEdge() != 0f }.collectLatest { over ->
            while (over) {
                withFrameNanos { }
                drag.by(list.scrollBy(drag.overEdge()))
            }
        }
    }
    val width = with(LocalDensity.current) { 130.dp.roundToPx() }

    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))) {
        CloseHeader("Join clips", onClose)
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth(), list, PaddingValues(Metal.Margin, 16.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            item(key = "how") {
                Text(if (items.isEmpty()) "Add the clips you want in one video." else "Hold and drag to change the order.", style = Metal.Body.copy(color = Metal.TextSecondary))
            }
            itemsIndexed(items, key = { _, item -> item.id }) { i, item ->
                val held = drag.id == item.id
                Row(
                    (if (held) Modifier.zIndex(1f).graphicsLayer { translationY = drag.offset } else Modifier.animateItem())
                        .fillMaxWidth()
                        .then(if (held) Modifier.border(2.dp, Metal.Amber, RoundedCornerShape(Metal.Radius)) else Modifier).panel()
                        .semantics {
                            customActions = listOfNotNull(
                                CustomAccessibilityAction("Move up") { onMove(i, i - 1); true }.takeIf { i > 0 },
                                CustomAccessibilityAction("Move down") { onMove(i, i + 1); true }.takeIf { i < items.lastIndex },
                            )
                        }
                        .pointerInput(item.id) {
                            detectDragGesturesAfterLongPress({ drag.start(item.id) }, drag::stop, drag::stop) { change, by ->
                                change.consume()
                                drag.by(by.y)
                            }
                        }
                        .padding(start = 9.dp, top = 11.dp, end = 0.dp, bottom = 11.dp),
                    Arrangement.spacedBy(11.dp), Alignment.CenterVertically,
                ) {
                    MetalIcon(R.drawable.ic_drag, null)
                    Thumb(picture(item.clip), width, Modifier.width(120.dp))
                    Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                        Text(item.clip.heading, style = Metal.Title.copy(fontSize = Metal.Body.fontSize), maxLines = 2, overflow = TextOverflow.Ellipsis)
                        Text(formatDuration(item.lengthMs / 1000.0), style = Metal.Numbers.copy(color = Metal.TextSecondary))
                    }
                    IconTap(R.drawable.ic_close, "Leave out ${item.clip.heading}", size = 20.dp) { onRemove(item.id) }
                }
            }
            item(key = "add") { MetalButton("Add Clips", Modifier.fillMaxWidth(), R.drawable.ic_plus, onTap = onAdd) }
        }
        Bottom {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                Text(if (items.size == 1) "1 clip" else "${items.size} clips", style = Metal.Small)
                Text(formatDuration(items.sumOf { it.lengthMs } / 1000.0), style = Metal.Numbers)
            }
            MetalButton("Continue", Modifier.fillMaxWidth(), main = true, enabled = items.size > 1, onTap = onContinue)
        }
    }
}

/** A row that follows the finger, and trades places with the ones it passes. */
private class RowDrag(private val list: LazyListState) {
    var id by mutableStateOf<String?>(null); private set
    /** From where the row belongs right now. */
    var offset by mutableFloatStateOf(0f); private set
    var onMove: (Int, Int) -> Unit = { _, _ -> }
    var count: () -> Int = { 0 }

    /** The line of text above is an item of the list too. */
    private val above = 1
    private fun row() = list.layoutInfo.visibleItemsInfo.find { it.key == id }

    fun start(id: String) {
        this.id = id
        offset = 0f
    }

    fun stop() {
        id = null
        offset = 0f
    }

    fun by(y: Float) {
        val row = row() ?: return
        offset += y
        val middle = row.offset + offset + row.size / 2
        val other = list.layoutInfo.visibleItemsInfo.find {
            it.key != id && it.index in above until above + count() && middle.toInt() in it.offset..it.offset + it.size
        } ?: return
        // It belongs somewhere else after this, but stays under the finger.
        offset += row.offset - if (other.index > row.index) other.offset + other.size - row.size else other.offset
        onMove(row.index - above, other.index - above)
    }

    /** How far to scroll, in pixels for this frame. */
    fun overEdge(): Float {
        val row = row() ?: return 0f
        val top = row.offset + offset
        val info = list.layoutInfo
        return when {
            top < info.viewportStartOffset -> (top - info.viewportStartOffset) / 8
            top + row.size > info.viewportEndOffset -> (top + row.size - info.viewportEndOffset) / 8
            else -> 0f
        }.coerceIn(-24f, 24f)
    }
}
