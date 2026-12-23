package io.github.famanias.metaltv

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog

/** Asks before something is gone. [yes] is what the button does, in a word. */
@Composable
fun Question(title: String, text: String, yes: String, onYes: () -> Unit, onClose: () -> Unit) = Dialog(onClose) {
    Column(
        Modifier.fillMaxWidth().panel().verticalScroll(rememberScrollState()).padding(20.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        Text(title, Modifier.semantics { heading() }, style = Metal.Title.copy(fontSize = 18.sp))
        Text(text, style = Metal.Body.copy(color = Metal.TextSecondary))
        FlowRow(
            Modifier.padding(top = 10.dp).align(Alignment.End),
            Arrangement.spacedBy(10.dp, Alignment.End),
            Arrangement.spacedBy(10.dp),
        ) {
            MetalButton("Cancel", onTap = onClose)
            MetalButton(yes, main = true) {
                onClose()
                onYes()
            }
        }
    }
}
