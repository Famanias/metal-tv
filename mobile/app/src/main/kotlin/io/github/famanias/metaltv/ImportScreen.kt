package io.github.famanias.metaltv

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/** The game can be one of [games] or typed. [notice] is a whole sentence, such as that uploads wait for Wi-Fi. */
@Composable
fun ImportScreen(
    items: List<ImportItem>, games: List<String>, knownTags: List<String>, onChange: (ImportItem) -> Unit, onRemove: (id: String) -> Unit,
    onImport: () -> Unit, onBack: () -> Unit, notice: String? = null,
) = Page(if (items.size == 1) "Import 1 video" else "Import ${items.size} videos", onBack, bottom = {
    Text(notice ?: "They upload to Google Drive, then download to your PC.", style = Metal.Small, textAlign = TextAlign.Center)
    MetalButton("Import", Modifier.fillMaxWidth(), R.drawable.ic_upload, main = true, enabled = items.isNotEmpty() && items.all { it.title.isNotBlank() }, onTap = onImport)
}) {
    if (items.isEmpty()) Text("No videos picked.", style = Metal.Body.copy(color = Metal.TextSecondary))
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        for (item in items) key(item.id) { ItemPanel(item, games, knownTags, onChange) { onRemove(item.id) } }
    }
}

@Composable
private fun ItemPanel(item: ImportItem, games: List<String>, knownTags: List<String>, onChange: (ImportItem) -> Unit, onRemove: () -> Unit) = Column(
    Modifier.fillMaxWidth().panel().padding(16.dp), Arrangement.spacedBy(9.dp),
) {
    Row(Modifier.fillMaxWidth().padding(bottom = 6.dp), Arrangement.SpaceBetween) {
        Box(Modifier.width(150.dp).aspectRatio(16 / 9f).clip(RoundedCornerShape(6.dp)).background(Metal.Control), Alignment.Center) {
            if (item.picture != null) Image(remember(item.picture) { item.picture.asImageBitmap() }, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            else MetalIcon(R.drawable.ic_play, null, Metal.BorderStrong, 32.dp)
            DurationPill(item.durationSecs, Modifier.align(Alignment.BottomEnd))
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(formatBytes(item.sizeBytes), style = Metal.Small)
            IconTap(R.drawable.ic_close, "Leave out ${item.title}", size = 20.dp, onTap = onRemove)
        }
    }
    Field(item.title, { onChange(item.copy(title = it)) }, "Title", hint = "Title", small = true)
    GameField(item.game, games) { onChange(item.copy(game = it)) }
    Tags(item.tags, knownTags) { onChange(item.copy(tags = it)) }
}

/** One of the games that are there already, or another one to type. */
@Composable
private fun GameField(game: String, games: List<String>, onChange: (String) -> Unit) {
    var typing by remember { mutableStateOf(false) }
    if (typing) Field(game, onChange, "Game", hint = "Name of the game", limit = 100, small = true) { typing = false }
    else DropDown(game.ifBlank { "Choose a game" }, Modifier.fillMaxWidth(), wide = true) { close ->
        for (name in games) MenuLine(name, name == game) { close(); onChange(name) }
        MenuLine("Another game", icon = R.drawable.ic_edit) { close(); onChange(""); typing = true }
    }
}
