package io.github.famanias.metaltv

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp

private val ShareTo.look: Pair<Int, String>
    get() = when (this) {
        ShareTo.Phone -> R.drawable.ic_download to "Save to this phone"
        ShareTo.Library -> R.drawable.ic_upload to "Add to my clips"
        ShareTo.TikTok -> R.drawable.ic_note to "TikTok"
        ShareTo.YouTube -> R.drawable.ic_video to "YouTube"
        ShareTo.Discord -> R.drawable.ic_chat to "Discord"
        ShareTo.Link -> R.drawable.ic_link to "Copy link"
        ShareTo.MoreApps -> R.drawable.ic_share to "More apps"
    }

@Composable
fun ShareSheet(
    state: ShareState, onQuality: (Quality) -> Unit, onShare: (ShareTo) -> Unit, onCancel: () -> Unit, onWebhook: (String) -> Unit,
    onTurnOffLink: () -> Unit, onClose: () -> Unit, title: String = "Share clip",
) = Sheet(title, onClose) {
    val said = Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }
    when {
        state.work != null -> Column(Modifier.padding(vertical = 12.dp), Arrangement.spacedBy(16.dp)) {
            val percent = state.work.fraction?.let { " • ${(it * 100).toInt()}%" }.orEmpty()
            Text(state.work.what + percent, said, style = Metal.Body)
            ProgressLine(state.work.fraction)
            MetalButton("Cancel", Modifier.fillMaxWidth(), onTap = onCancel)
        }
        state.asksWebhook -> Webhook(state.problem, onWebhook, onCancel)
        else -> {
            Text("Parts you hid or muted are left out of the video.", style = Metal.Body.copy(color = Metal.TextSecondary))
            state.message?.let { message ->
                Row(said, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    MetalIcon(R.drawable.ic_check, null, Metal.Amber, 20.dp)
                    Text(message, style = Metal.Body)
                }
            }
            state.problem?.let { Text(it, said, style = Metal.Body) }
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                Text("Quality", style = Metal.Body)
                DropDown("${state.quality}", enabled = state.qualities.size > 1) { close ->
                    for (quality in state.qualities) MenuLine("$quality", quality == state.quality) { close(); onQuality(quality) }
                }
            }
            Column(Modifier.fillMaxWidth().panel()) {
                for ((i, to) in ShareTo.entries.filter { it in state.available }.withIndex()) {
                    if (i > 0) Line()
                    val (icon, name) = to.look
                    SheetRow(icon, name, end = when (to) { ShareTo.Link -> "Anyone with it can watch"; ShareTo.Library -> "Also on your PC"; else -> null }, inside = 14.dp) { onShare(to) }
                }
                if (state.linkOn) {
                    Line()
                    SheetRow(R.drawable.ic_close, "Turn off link", end = "It stops working", inside = 14.dp, onTap = onTurnOffLink)
                }
            }
        }
    }
}

/** Asked for once. The PC keeps its own copy to itself. */
@Composable
private fun Webhook(problem: String?, onSave: (String) -> Unit, onCancel: () -> Unit) {
    var address by remember { mutableStateOf("") }
    Text(
        "Enter your channel's webhook address once. In Discord it's in the channel's settings, under Integrations.",
        style = Metal.Body.copy(color = Metal.TextSecondary),
    )
    Field(address, { address = it }, "Webhook address", hint = "https://discord.com/api/webhooks/…", limit = 300, options = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri))
    if (problem != null) Text(problem, style = Metal.Small.copy(color = Metal.Text))
    Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        MetalButton("Cancel", Modifier.weight(1f), onTap = onCancel)
        MetalButton("Save", Modifier.weight(1f), main = true, enabled = address.isNotBlank()) { onSave(address.trim()) }
    }
}
