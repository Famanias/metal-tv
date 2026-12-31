package io.github.famanias.metaltv

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File

private fun countOf(clips: Int) = if (clips == 1) "1 clip" else "$clips clips"

@Composable
fun MontageScreen(
    state: MontageState, picture: (Clip) -> File?, onGame: (String?) -> Unit, onAlbum: (String?) -> Unit, onPeriod: (Period) -> Unit,
    onSeconds: (Int) -> Unit, onMake: () -> Unit, onBack: () -> Unit,
) = Page("Auto montage", onBack, bottom = {
    state.problem?.let { Text(it, style = Metal.Small.copy(color = Metal.Text), textAlign = TextAlign.Center) }
    MetalButton(
        if (state.making) "Making…" else "Make Montage", Modifier.fillMaxWidth(), R.drawable.ic_wand,
        main = true, enabled = state.picks.isNotEmpty() && !state.making, onTap = onMake,
    )
    Text("It opens in the editor, so you can change it.", style = Metal.Small, textAlign = TextAlign.Center)
}) {
    Section("Clips from") {
        SettingLine("Game") { Choice("All Games", state.games, state.game, onChoose = onGame) }
        Line()
        SettingLine("Album") { Choice("All Albums", state.albums, state.album, onChoose = onAlbum) }
        Line()
        SettingLine("Period") {
            DropDown(state.period.label) { close ->
                for (period in Period.entries) MenuLine(period.label, period == state.period) { close(); onPeriod(period) }
            }
        }
    }
    Labeled("Length") { Segments(listOf(30, 60, 90), state.seconds, Modifier.fillMaxWidth(), fill = true, label = { "$it s" }, onChoose = onSeconds) }
    Labeled("Picked for you", countOf(state.picks.size)) {
        if (state.picks.isEmpty()) Text("No clips match. Try another game, album or period.", style = Metal.Body.copy(color = Metal.TextSecondary))
        val width = with(LocalDensity.current) { 120.dp.roundToPx() }
        Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
            for (row in state.picks.chunked(3)) Row(horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                for (pick in row) Thumb(picture(pick.clip), width, Modifier.weight(1f).semantics { contentDescription = pick.clip.heading }) {
                    if (pick.best != null) Pill(Modifier.align(Alignment.BottomStart)) {
                        Text(pick.best.short.uppercase(), style = Metal.Title.copy(fontSize = 11.sp, lineHeight = 14.sp))
                    }
                }
                // The last row keeps the size of the others.
                repeat(3 - row.size) { Box(Modifier.weight(1f)) }
            }
        }
    }
}
