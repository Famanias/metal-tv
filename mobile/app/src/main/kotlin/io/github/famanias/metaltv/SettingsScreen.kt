package io.github.famanias.metaltv

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

@Composable
fun SettingsScreen(store: ClipStore, state: StoreState, onConnect: () -> Unit, onBack: () -> Unit) {
    var disconnecting by rememberSaveable { mutableStateOf(false) }
    var removing by rememberSaveable { mutableStateOf(false) }
    val downloads = state.downloads.values.filterIsInstance<Download.Done>()
    val count = if (downloads.size == 1) "1 clip" else "${downloads.size} clips"
    val size = shortBytes(downloads.sumOf { it.bytes })

    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        Header("Settings", onBack)
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Metal.Margin),
            Arrangement.SpaceBetween,
        ) {
            Column(Modifier.padding(vertical = 28.dp), Arrangement.spacedBy(28.dp)) {
                Section("Google Drive") {
                    AccountRow(state.account, onConnect) { disconnecting = true }
                    state.space?.let { SpaceRow(it) }
                }
                Section("Downloads") {
                    SettingRow(
                        "On this phone",
                        if (downloads.isEmpty()) Modifier
                        else Modifier.clickable(onClickLabel = "Remove all downloads", role = Role.Button) { removing = true },
                    ) {
                        Text(if (downloads.isEmpty()) "No clips" else "$count • $size", style = Metal.Small)
                    }
                    HorizontalDivider(Modifier.padding(horizontal = Inside), color = Metal.Border)
                    SettingRow(
                        "Download only on Wi-Fi",
                        Modifier.toggleable(state.wifiOnly, role = Role.Switch, onValueChange = store::setWifiOnly),
                    ) { Switch(state.wifiOnly) }
                }
            }
            Column(Modifier.fillMaxWidth().padding(bottom = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(
                    "Recording, clipping and editing are in Metal TV on your PC.\nVersion ${appVersion()}",
                    style = Metal.Small, textAlign = TextAlign.Center,
                )
                PrivacyLink()
            }
        }
    }

    if (disconnecting) Question(
        "Disconnect Google Drive?",
        "The clips and downloads on this phone are removed. Google Drive and your PC stay as they are.",
        "Disconnect", store::disconnect, onClose = { disconnecting = false },
    )
    if (removing) Question(
        "Remove all downloads?",
        "This removes $count ($size) from this phone. Google Drive and your PC stay as they are.",
        "Remove", store::removeAllDownloads, onClose = { removing = false },
    )
}

/** Between the edge of a panel and what's in it. */
private val Inside = 18.dp

@Composable
private fun AccountRow(account: Account, onConnect: () -> Unit, onDisconnect: () -> Unit) {
    val expired = account is Account.Expired
    val email = when (account) {
        is Account.Connected -> account.email
        is Account.Expired -> account.email
        else -> return
    }
    val who = @Composable { modifier: Modifier ->
        Column(modifier, Arrangement.spacedBy(3.dp)) {
            Text(email, style = Metal.Title)
            Text(if (expired) "Sign in again" else "Connected", style = if (expired) Metal.Small.copy(color = Metal.Text) else Metal.Small)
        }
    }
    // Two buttons or large text leave no room for the address beside them.
    if (expired || LocalDensity.current.fontScale > 1.2f) {
        Column(Modifier.padding(horizontal = Inside, vertical = 16.dp), Arrangement.spacedBy(14.dp)) {
            who(Modifier)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (expired) MetalButton("Connect", main = true, onTap = onConnect)
                MetalButton("Disconnect", onTap = onDisconnect)
            }
        }
    } else {
        Row(
            Modifier.padding(horizontal = Inside, vertical = 14.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            who(Modifier.weight(1f))
            MetalButton("Disconnect", onTap = onDisconnect)
        }
    }
}

@Composable
private fun SpaceRow(space: DriveSpace) {
    HorizontalDivider(color = Metal.Border)
    Column(Modifier.padding(horizontal = Inside, vertical = 18.dp), Arrangement.spacedBy(8.dp)) {
        val limit = space.limit?.takeIf { it > 0 }
        if (limit != null) Box(Modifier.fillMaxWidth().height(9.dp).clip(CircleShape).background(Metal.Border)) {
            val part = (space.used.toFloat() / limit).coerceIn(0f, 1f)
            Box(Modifier.fillMaxWidth(part).fillMaxHeight().background(Metal.Amber, CircleShape))
        }
        Text(shortBytes(space.used) + (if (limit != null) " of ${shortBytes(limit)}" else "") + " used", style = Metal.Small)
    }
}

@Composable
private fun SettingRow(title: String, modifier: Modifier, end: @Composable () -> Unit) = Row(
    Modifier.fillMaxWidth().then(modifier).heightIn(min = 58.dp).padding(horizontal = Inside, vertical = 12.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text(title, Modifier.weight(1f), style = Metal.Title)
    end()
}

/** Only the look: the whole row is what's tapped. */
@Composable
private fun Switch(on: Boolean) = Box(
    Modifier.size(42.dp, 24.dp).background(if (on) Metal.Amber else Metal.Border, CircleShape).padding(3.dp),
    if (on) Alignment.CenterEnd else Alignment.CenterStart,
) { Box(Modifier.size(18.dp).background(if (on) Color.White else Metal.TextSecondary, CircleShape)) }

/** `15 GB`, not `15.0 GB`. */
private fun shortBytes(bytes: Long) = formatBytes(bytes).replace(".0 GB", " GB")

@Composable
private fun appVersion(): String {
    val context = LocalContext.current
    return remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty() }
}
