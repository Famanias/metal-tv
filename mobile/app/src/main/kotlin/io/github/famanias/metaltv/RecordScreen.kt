package io.github.famanias.metaltv

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** [icon] is asked for once for each game on the screen. */
@Composable
fun RecordScreen(
    state: RecorderState, icon: suspend (Game) -> ImageBitmap?, onOptions: (RecordOptions) -> Unit, onPlay: (Game) -> Unit,
    onStart: () -> Unit, onStop: () -> Unit, onBack: () -> Unit,
) {
    val recording = state.recording
    val off = recording is Recording.Off
    val options = state.options
    Page("Record a game", onBack, bottom = {
        (recording as? Recording.Off)?.problem?.let {
            Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, style = Metal.Small.copy(color = Metal.Text), textAlign = TextAlign.Center)
        }
        when (recording) {
            is Recording.Off -> MetalButton("Start Recorder", Modifier.fillMaxWidth(), R.drawable.ic_dot, main = true, onTap = onStart)
            Recording.Starting -> MetalButton("Starting…", Modifier.fillMaxWidth(), main = true, enabled = false) {}
            is Recording.On -> MetalButton("Stop Recorder", Modifier.fillMaxWidth(), R.drawable.ic_stop, onTap = onStop)
        }
        Text(
            when {
                (recording !is Recording.On || recording.saved == 0) && !options.button -> "Save clips from the recorder's notification."
                recording !is Recording.On || recording.saved == 0 -> "Tap the floating button in your game to save a clip."
                recording.saved == 1 -> "1 clip saved"
                else -> "${recording.saved} clips saved"
            },
            style = Metal.Small, textAlign = TextAlign.Center,
        )
    }) {
        Section("Games") {
            if (state.games.isEmpty()) Text(
                "No games found on this phone. Start the recorder, then open any app.",
                Modifier.padding(18.dp), style = Metal.Body.copy(color = Metal.TextSecondary),
            )
            for ((i, game) in state.games.withIndex()) {
                if (i > 0) Line(18.dp)
                GameRow(game, icon, enabled = recording != Recording.Starting) { onPlay(game) }
            }
        }
        Section("Clips") {
            OptionLine("Clip length") { Segments(listOf(15, 30, 60), options.seconds, enabled = off, label = { "$it s" }) { onOptions(options.copy(seconds = it)) } }
            Line(18.dp)
            OptionLine("Quality") { Segments(listOf(720, 1080), options.height, enabled = off, label = { "${it}p" }) { onOptions(options.copy(height = it)) } }
            Line(18.dp)
            OptionLine("Frame rate") { Segments(listOf(30, 60), options.fps, enabled = off, label = { "$it fps" }) { onOptions(options.copy(fps = it)) } }
            Line(18.dp)
            SwitchLine("Record microphone", options.microphone, off) { onOptions(options.copy(microphone = it)) }
            Line(18.dp)
            SwitchLine("Show Clip button", options.button, off) { onOptions(options.copy(button = it)) }
        }
    }
}

@Composable
private fun OptionLine(title: String, choice: @Composable () -> Unit) = SettingLine(title, Modifier.heightIn(min = 68.dp), choice)

@Composable
private fun SwitchLine(title: String, on: Boolean, enabled: Boolean, onChange: (Boolean) -> Unit) = SettingLine(
    title, Modifier.alpha(if (enabled) 1f else 0.5f).heightIn(min = 64.dp).toggleable(on, enabled, Role.Switch, onValueChange = onChange),
) { Switch(on) }

@Composable
private fun GameRow(game: Game, icon: suspend (Game) -> ImageBitmap?, enabled: Boolean, onPlay: () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = 70.dp).padding(horizontal = 18.dp, vertical = 10.dp),
    Arrangement.spacedBy(13.dp), Alignment.CenterVertically,
) {
    val picture by produceState<ImageBitmap?>(null, game.id) { value = icon(game) }
    Box(Modifier.size(36.dp).clip(RoundedCornerShape(6.dp)).background(Metal.Control)) {
        picture?.let { Image(it, null, Modifier.fillMaxSize()) }
    }
    Text(game.name, Modifier.weight(1f), style = Metal.Title, maxLines = 2, overflow = TextOverflow.Ellipsis)
    MetalButton("Play", icon = R.drawable.ic_play, enabled = enabled, onTap = onPlay)
}
