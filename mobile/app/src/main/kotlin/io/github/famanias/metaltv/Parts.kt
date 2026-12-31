package io.github.famanias.metaltv

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

private val Rounded = RoundedCornerShape(Metal.Radius)

/** A panel with a thin border: cards, settings, details. */
fun Modifier.panel(): Modifier = clip(Rounded).background(Metal.Surface).border(1.dp, Metal.Border, Rounded)

/** [says] is what a screen reader says. Null if the text beside it does already. */
@Composable
fun MetalIcon(@DrawableRes icon: Int, says: String?, tint: Color = Metal.TextSecondary, size: Dp = 24.dp) =
    Icon(painterResource(icon), says, Modifier.size(size), tint)

/** An icon to tap, with enough room for a finger. */
@Composable
fun IconTap(@DrawableRes icon: Int, says: String, tint: Color = Metal.TextSecondary, size: Dp = 24.dp, onTap: () -> Unit) =
    Box(
        Modifier.size(48.dp).clip(RoundedCornerShape(24.dp)).clickable(role = Role.Button, onClick = onTap),
        Alignment.Center,
    ) { MetalIcon(icon, says, tint, size) }

const val SOURCE_CODE = "https://github.com/Famanias/metal-tv"
const val PRIVACY_POLICY = "https://github.com/Famanias/metal-tv/blob/main/docs/privacy.md"

/** Opens a page in the browser. Without one there's nothing to open it with. */
@Composable
fun openPage(address: String): () -> Unit {
    val browser = LocalUriHandler.current
    return {
        try {
            browser.openUri(address)
        } catch (_: IllegalArgumentException) {
        }
    }
}

/** Google Play wants the policy to be found in the app too. */
@Composable
fun PrivacyLink() {
    Box(
        Modifier.heightIn(min = 48.dp).clip(Rounded)
            .clickable(role = Role.Button, onClick = openPage(PRIVACY_POLICY))
            .padding(horizontal = 12.dp),
        Alignment.Center,
    ) { Text("Privacy policy", style = Metal.Small.copy(textDecoration = TextDecoration.Underline)) }
}

/** [main] is the solid amber one: at most one on a screen. [danger] is red, for what can't be undone. */
@Composable
fun MetalButton(
    text: String,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    main: Boolean = false,
    enabled: Boolean = true,
    danger: Boolean = false,
    onTap: () -> Unit,
) {
    val color = if (main) Metal.Canvas else Metal.Text
    Row(
        modifier
            .alpha(if (enabled) 1f else 0.5f)
            .heightIn(min = 48.dp)
            .clip(Rounded)
            .background(if (danger) Metal.Danger else if (main) Metal.Amber else Metal.Control)
            .border(1.dp, if (danger) Metal.Danger else if (main) Metal.Amber else Metal.BorderStrong, Rounded)
            .clickable(enabled, role = Role.Button, onClick = onTap)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        if (icon != null) MetalIcon(icon, null, color, 20.dp)
        Text(text, style = Metal.Title.copy(color = color), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** The top of a screen, with a line under it. With [onBack] it starts with an arrow. */
@Composable
fun Header(title: String?, onBack: (() -> Unit)? = null, start: @Composable () -> Unit = {}, end: @Composable RowScope.() -> Unit = {}) =
    Column {
        Row(
            Modifier.fillMaxWidth().height(60.dp).padding(start = if (onBack != null) 4.dp else Metal.Margin, end = 4.dp),
            Arrangement.spacedBy(if (onBack != null) 4.dp else 10.dp),
            Alignment.CenterVertically,
        ) {
            if (onBack != null) IconTap(R.drawable.ic_back, "Back", onTap = onBack)
            start()
            if (title == null) Spacer(Modifier.weight(1f))
            else Text(
                title, Modifier.weight(1f).semantics { heading() },
                style = Metal.Heading, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            end()
        }
        HorizontalDivider(color = Metal.Border)
    }

/** [Header] with a cross instead of an arrow, for what's put together and then finished. */
@Composable
fun CloseHeader(title: String, onClose: () -> Unit) = Column {
    Row(
        Modifier.fillMaxWidth().height(60.dp).padding(horizontal = 4.dp),
        Arrangement.spacedBy(4.dp), Alignment.CenterVertically,
    ) {
        IconTap(R.drawable.ic_close, "Close", onTap = onClose)
        Text(title, Modifier.weight(1f).semantics { heading() }, style = Metal.Heading, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    HorizontalDivider(color = Metal.Border)
}

/** A panel under a small grey heading. */
@Composable
fun Section(title: String, content: @Composable ColumnScope.() -> Unit) =
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            title.uppercase(), Modifier.semantics { heading() },
            style = Metal.Small.copy(fontWeight = Metal.Title.fontWeight),
        )
        Column(Modifier.fillMaxWidth().panel(), content = content)
    }
