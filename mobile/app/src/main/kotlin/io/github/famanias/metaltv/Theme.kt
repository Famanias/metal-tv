package io.github.famanias.metaltv

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The desktop app's colours (`metal-ui/src/theme.rs`). */
object Metal {
    val Canvas = Color(0xFF0E0F12)
    val Surface = Color(0xFF16181D)
    val Control = Color(0xFF1E2128)
    val Border = Color(0xFF262A33)
    val BorderStrong = Color(0xFF343A46)
    val Text = Color(0xFFF1F3F5)
    val TextSecondary = Color(0xFF939BA8)
    /** The only accent: what's selected, favourites, and the one main button. */
    val Amber = Color(0xFFF59E0B)
    val AmberTint = Color(0xFF362B19)
    val Danger = Color(0xFFEF4444)

    val Inter = FontFamily(Font(R.font.inter_regular), Font(R.font.inter_semibold, FontWeight.SemiBold))
    val Mono = FontFamily(Font(R.font.jetbrains_mono))

    /** At the sides of every screen. */
    val Margin = 16.dp
    val Radius = 8.dp

    val Heading = TextStyle(fontFamily = Inter, fontWeight = FontWeight.SemiBold, fontSize = 20.sp, color = Text)
    val Title = TextStyle(fontFamily = Inter, fontWeight = FontWeight.SemiBold, fontSize = 16.sp, color = Text)
    val Body = TextStyle(fontFamily = Inter, fontSize = 15.sp, lineHeight = 21.sp, color = Text)
    val Small = TextStyle(fontFamily = Inter, fontSize = 13.sp, lineHeight = 18.sp, color = TextSecondary)
    /** For durations. */
    val Numbers = TextStyle(fontFamily = Mono, fontSize = 13.sp, color = Text)
}

@Composable
fun MetalTheme(content: @Composable () -> Unit) = MaterialTheme(
    colorScheme = darkColorScheme(
        primary = Metal.Amber, onPrimary = Metal.Canvas,
        background = Metal.Canvas, onBackground = Metal.Text,
        surface = Metal.Surface, onSurface = Metal.Text, onSurfaceVariant = Metal.TextSecondary,
        surfaceContainer = Metal.Surface, surfaceContainerLow = Metal.Surface, surfaceContainerHigh = Metal.Control,
        surfaceContainerHighest = Metal.Control,
        outline = Metal.BorderStrong, outlineVariant = Metal.Border, error = Metal.Danger,
    ),
    content = content,
)
