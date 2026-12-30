package io.github.famanias.metaltv

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Before signing in. [onRecord] is for recording games on this phone, which works without Drive. */
@Composable
fun StartScreen(account: Account, onRecord: (() -> Unit)? = null, onConnect: () -> Unit) = Column(
    Modifier.fillMaxSize().safeDrawingPadding().verticalScroll(rememberScrollState()).padding(horizontal = Metal.Margin),
    Arrangement.SpaceBetween,
    Alignment.CenterHorizontally,
) {
    Spacer(Modifier.height(24.dp))
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Image(painterResource(R.drawable.logo), null, Modifier.size(136.dp))
        Spacer(Modifier.height(24.dp))
        Text("METAL TV", style = Metal.Heading.copy(fontSize = 34.sp))
        Spacer(Modifier.height(8.dp))
        Text("Your clips, on your phone.", style = Metal.Body.copy(color = Metal.TextSecondary))
    }
    Column(Modifier.padding(vertical = 24.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
        val problem = (account as? Account.None)?.problem
        if (problem != null) Text(problem, style = Metal.Small.copy(color = Metal.Text), textAlign = TextAlign.Center)
        val busy = account is Account.Connecting
        MetalButton(
            if (busy) "Connecting…" else "Connect Google Drive",
            Modifier.fillMaxWidth(), main = true, enabled = !busy, onTap = onConnect,
        )
        if (onRecord != null) MetalButton("Record a Game", Modifier.fillMaxWidth(), R.drawable.ic_record, onTap = onRecord)
        Text(
            "Use the same Google account as in Metal TV on your PC. Metal TV only sees the files it made.",
            style = Metal.Small, textAlign = TextAlign.Center,
        )
        PrivacyLink()
    }
}
