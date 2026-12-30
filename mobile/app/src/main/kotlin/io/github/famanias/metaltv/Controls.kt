package io.github.famanias.metaltv

import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import kotlinx.coroutines.delay

// ---- Pages ----

/** A page with [Header] on top, what scrolls under it, and [bottom] always in reach. */
@Composable
fun Page(title: String, onBack: () -> Unit, bottom: (@Composable ColumnScope.() -> Unit)? = null, content: @Composable ColumnScope.() -> Unit) =
    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))) {
        Header(title, onBack)
        val inset = if (bottom == null) Modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)) else Modifier
        Column(
            Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Metal.Margin, vertical = 18.dp).then(inset),
            Arrangement.spacedBy(26.dp), content = content,
        )
        if (bottom != null) Bottom(content = bottom)
    }

/** The bottom of a page, with a line above it. It moves up with the keyboard. */
@Composable
fun Bottom(color: Color = Metal.Canvas, content: @Composable ColumnScope.() -> Unit) = Column(
    Modifier.fillMaxWidth().background(color).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)),
) {
    HorizontalDivider(color = Metal.Border)
    Column(
        Modifier.fillMaxWidth().padding(horizontal = Metal.Margin, vertical = 16.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally, content = content,
    )
}

/** Up to five things to do or choose, side by side at the bottom. */
@Composable
fun BottomBar(content: @Composable RowScope.() -> Unit) = Column(
    Modifier.fillMaxWidth().background(Metal.Surface).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)),
) {
    HorizontalDivider(color = Metal.Border)
    Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min).heightIn(min = 62.dp), content = content)
}

/** In a [BottomBar]. [chosen] is null if it isn't a choice but something to do. */
@Composable
fun RowScope.BarItem(@DrawableRes icon: Int, text: String, chosen: Boolean? = null, color: Color = Metal.TextSecondary, enabled: Boolean = true, onTap: () -> Unit) {
    val shown = if (chosen == true) Metal.Amber else color
    val tap = if (chosen != null) Modifier.selectable(chosen, role = Role.Tab, onClick = onTap) else Modifier.clickable(enabled, role = Role.Button, onClick = onTap)
    Column(
        Modifier.weight(1f).fillMaxHeight().alpha(if (enabled) 1f else 0.5f).then(tap).padding(vertical = 9.dp),
        Arrangement.spacedBy(3.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        MetalIcon(icon, null, shown)
        Text(text, style = Metal.Small.copy(color = shown), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** Comes up from the bottom. Pulling it down or tapping beside it closes it. Without [scrolls] its content does that itself. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Sheet(title: String, onClose: () -> Unit, scrolls: Boolean = true, content: @Composable ColumnScope.() -> Unit) = ModalBottomSheet(
    onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    shape = RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp), containerColor = Metal.Surface,
    dragHandle = { Box(Modifier.padding(top = 14.dp, bottom = 18.dp).size(32.dp, 4.dp).background(Metal.BorderStrong, CircleShape)) },
) {
    Column(
        (if (scrolls) Modifier.verticalScroll(rememberScrollState()) else Modifier).imePadding().padding(horizontal = Metal.Margin).padding(bottom = 16.dp),
        Arrangement.spacedBy(16.dp),
    ) {
        Text(title, Modifier.fillMaxWidth().semantics { heading() }, style = Metal.Heading)
        content()
    }
}

/** Something to choose in a [Sheet] or a panel. */
@Composable
fun SheetRow(@DrawableRes icon: Int?, title: String, sub: String? = null, end: String? = null, enabled: Boolean = true, inside: Dp = 0.dp, onTap: () -> Unit) = Row(
    Modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.5f).clickable(enabled, role = Role.Button, onClick = onTap)
        .heightIn(min = 45.dp).padding(horizontal = inside, vertical = 9.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    if (icon != null) MetalIcon(icon, null, if (sub != null) Metal.Text else Metal.TextSecondary)
    Column(Modifier.weight(1f)) {
        Text(title, style = if (sub != null) Metal.Title else Metal.Body)
        if (sub != null) Text(sub, style = Metal.Small)
    }
    if (end != null) Text(end, Modifier.widthIn(max = 170.dp), style = Metal.Small, textAlign = TextAlign.End)
}

@Composable
fun Line(inside: Dp = 0.dp) = HorizontalDivider(Modifier.padding(horizontal = inside), color = Metal.Border)

/** A small grey heading, with something at its other end. */
@Composable
fun Label(title: String, end: String? = null) = Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    Text(title.uppercase(), Modifier.semantics { heading() }, style = Metal.Small.copy(fontWeight = Metal.Title.fontWeight))
    if (end != null) Text(end, style = Metal.Small)
}

/** A [Label] with what it's about under it. */
@Composable
fun Labeled(title: String, end: String? = null, content: @Composable ColumnScope.() -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    Label(title, end)
    content()
}

/** A row of a panel: what it is, and its setting at the end. */
@Composable
fun SettingLine(title: String, modifier: Modifier = Modifier, end: @Composable () -> Unit) = Row(
    Modifier.fillMaxWidth().then(modifier).heightIn(min = 58.dp).padding(horizontal = 18.dp, vertical = 10.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text(title, Modifier.weight(1f), style = Metal.Title)
    end()
}

// ---- Choosing ----

/** Only the look: the whole row is what's tapped. */
@Composable
fun Switch(on: Boolean) = Box(
    Modifier.size(42.dp, 24.dp).background(if (on) Metal.Amber else Metal.Border, CircleShape).padding(3.dp),
    if (on) Alignment.CenterEnd else Alignment.CenterStart,
) { Box(Modifier.size(18.dp).background(if (on) Color.White else Metal.TextSecondary, CircleShape)) }

/** Only the look, on a picture that can be picked. */
@Composable
fun Tick(on: Boolean, modifier: Modifier = Modifier) = Box(
    modifier.size(24.dp).background(if (on) Metal.Amber else Metal.Canvas.copy(alpha = 0.45f), CircleShape)
        .border(2.dp, if (on) Metal.Amber else Metal.TextSecondary, CircleShape),
    Alignment.Center,
) { if (on) MetalIcon(R.drawable.ic_check, null, Metal.Canvas, 18.dp) }

/** 36 dp high, but it can be tapped in 48 dp: Compose sees to that. */
fun Modifier.chip(on: Boolean): Modifier {
    val shape = RoundedCornerShape(Metal.Radius)
    return clip(shape).background(if (on) Metal.AmberTint else Metal.Control).border(1.dp, if (on) Metal.Amber else Metal.BorderStrong, shape)
}

/** A few choices side by side. With [fill] they share the whole width. */
@Composable
fun <T> Segments(options: List<T>, chosen: T, modifier: Modifier = Modifier, fill: Boolean = false, enabled: Boolean = true, label: (T) -> String = { "$it" }, onChoose: (T) -> Unit) = Row(
    modifier.alpha(if (enabled) 1f else 0.5f).clip(RoundedCornerShape(Metal.Radius)).background(Metal.Control)
        // Behind the chosen one, which has a border of its own.
        .drawBehind { drawRoundRect(Metal.BorderStrong, Offset(0.5.dp.toPx(), 0.5.dp.toPx()), Size(size.width - 1.dp.toPx(), size.height - 1.dp.toPx()), CornerRadius(Metal.Radius.toPx()), Stroke(1.dp.toPx())) }
        .height(IntrinsicSize.Min).heightIn(min = 36.dp),
) {
    for ((i, option) in options.withIndex()) {
        val on = option == chosen
        val start = if (i == 0) Metal.Radius else 0.dp
        val end = if (i == options.lastIndex) Metal.Radius else 0.dp
        val shape = RoundedCornerShape(start, end, end, start)
        Box(
            (if (fill) Modifier.weight(1f) else Modifier).fillMaxHeight()
                .then(if (on) Modifier.background(Metal.AmberTint, shape).border(1.dp, Metal.Amber, shape) else Modifier)
                .selectable(on, enabled, Role.RadioButton) { onChoose(option) }.padding(horizontal = 13.dp, vertical = 7.dp),
            Alignment.Center,
        ) { Text(label(option), style = Metal.Body.copy(color = if (on) Metal.Amber else Metal.TextSecondary), maxLines = 1) }
    }
}

/** A button with a list that drops down. [content] gets what closes it. */
@Composable
fun DropDown(text: String, modifier: Modifier = Modifier, on: Boolean = false, wide: Boolean = false, enabled: Boolean = true, content: @Composable ColumnScope.(close: () -> Unit) -> Unit) = Box(modifier) {
    var open by remember { mutableStateOf(false) }
    val color = if (on) Metal.Amber else Metal.Text
    Row(
        Modifier.alpha(if (enabled) 1f else 0.5f).then(if (wide) Modifier.fillMaxWidth() else Modifier)
            .chip(on).clickable(enabled, role = Role.DropdownList) { open = true }
            .heightIn(min = if (wide) 42.dp else 36.dp).padding(start = 13.dp, end = 9.dp),
        Arrangement.spacedBy(5.dp), Alignment.CenterVertically,
    ) {
        Text(text, Modifier.weight(1f, fill = wide), style = Metal.Body.copy(color = color), maxLines = 1, overflow = TextOverflow.Ellipsis)
        MetalIcon(R.drawable.ic_chevron_down, null, if (on) color else Metal.TextSecondary)
    }
    DropdownMenu(
        open, { open = false },
        shape = RoundedCornerShape(Metal.Radius), containerColor = Metal.Control, border = BorderStroke(1.dp, Metal.BorderStrong),
    ) { content { open = false } }
}

/** A line of a [DropDown] or another menu. [on] is null if it isn't a choice but something to do. */
@Composable
fun MenuLine(text: String, on: Boolean? = null, @DrawableRes icon: Int? = null, color: Color = Metal.Text, onTap: () -> Unit) = DropdownMenuItem(
    { Text(text, style = Metal.Body.copy(color = if (on == true) Metal.Amber else color)) },
    onTap,
    if (on != null) Modifier.semantics { selected = on } else Modifier,
    leadingIcon = if (icon != null) ({ MetalIcon(icon, null, if (color == Metal.Text) Metal.TextSecondary else color, 20.dp) }) else null,
    trailingIcon = if (on == true) ({ MetalIcon(R.drawable.ic_check, null, Metal.Amber, 20.dp) }) else null,
)

/** One of [names], or null for [all] of them. */
@Composable
fun Choice(all: String, names: List<String>, chosen: String?, more: @Composable ColumnScope.(close: () -> Unit) -> Unit = {}, onChoose: (String?) -> Unit) =
    DropDown(chosen ?: all, on = chosen != null) { close ->
        for (name in listOf(null) + names) MenuLine(name ?: all, name == chosen) {
            close()
            onChoose(name)
        }
        if (names.isEmpty()) Text("Games and tags come from your PC.", Modifier.padding(horizontal = 12.dp, vertical = 8.dp), style = Metal.Small)
        more(close)
    }

// ---- Writing ----

/** [says] is what a screen reader says, and what's shown while it's empty if there's no [hint]. */
@Composable
fun Field(
    text: String, onType: (String) -> Unit, says: String, modifier: Modifier = Modifier, hint: String = "", limit: Int = 200,
    lines: Int = 1, small: Boolean = false, focus: FocusRequester? = null, options: KeyboardOptions = KeyboardOptions.Default, onDone: (() -> Unit)? = null,
) {
    var typing by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(Metal.Radius)
    BasicTextField(
        text, { onType(if (lines == 1) it.replace('\n', ' ').take(limit) else it.take(limit)) },
        modifier.fillMaxWidth().then(if (focus != null) Modifier.focusRequester(focus) else Modifier)
            .onFocusChanged { typing = it.isFocused }.semantics { contentDescription = says },
        textStyle = Metal.Body, singleLine = lines == 1, minLines = lines, cursorBrush = SolidColor(Metal.Amber),
        keyboardOptions = options.let { if (it == KeyboardOptions.Default) it.copy(capitalization = KeyboardCapitalization.Sentences, imeAction = if (lines == 1) ImeAction.Done else ImeAction.Default) else it },
        keyboardActions = if (onDone != null) KeyboardActions { onDone() } else KeyboardActions.Default,
    ) { field ->
        Box(
            Modifier.clip(shape).background(Metal.Control).border(1.dp, if (typing) Metal.Amber else Metal.BorderStrong, shape)
                .heightIn(min = if (small) 42.dp else 48.dp).padding(horizontal = if (small) 13.dp else 18.dp, vertical = if (lines > 1) 14.dp else 8.dp),
            if (lines > 1) Alignment.TopStart else Alignment.CenterStart,
        ) {
            if (text.isEmpty() && hint.isNotEmpty()) Text(hint, style = Metal.Body.copy(color = Metal.TextSecondary), maxLines = 1, overflow = TextOverflow.Ellipsis)
            field()
        }
    }
}

const val TAG_LIMIT = 32

/** With a new tag, unless it's there already: capitals don't matter. */
fun List<String>.withTag(tag: String): List<String> {
    val new = tag.trim().trimStart('#').trim().take(TAG_LIMIT)
    return if (new.isEmpty() || any { it.equals(new, ignoreCase = true) }) this else this + new
}

/** Tags to take away and add to. [known] are the ones to choose from while typing. */
@Composable
fun Tags(tags: List<String>, known: List<String>, onChange: (List<String>) -> Unit) {
    var adding by remember { mutableStateOf<String?>(null) }
    fun add(tag: String) {
        onChange(tags.withTag(tag))
        adding = null
    }
    FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(9.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
        for (tag in tags) Row(
            Modifier.clip(CircleShape).background(Metal.Control).border(1.dp, Metal.BorderStrong, CircleShape)
                .clickable(onClickLabel = "Remove", role = Role.Button) { onChange(tags - tag) }
                .heightIn(min = 36.dp).padding(start = 13.dp, end = 9.dp),
            Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
        ) {
            Text(tag, Modifier.weight(1f, fill = false), style = Metal.Body, maxLines = 1, overflow = TextOverflow.Ellipsis)
            MetalIcon(R.drawable.ic_close, null, size = 18.dp)
        }
        if (adding == null) Row(
            Modifier.clip(CircleShape).border(1.dp, Metal.BorderStrong, CircleShape).clickable(role = Role.Button) { adding = "" }
                .heightIn(min = 36.dp).padding(start = 9.dp, end = 13.dp),
            Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
        ) {
            MetalIcon(R.drawable.ic_plus, null, size = 18.dp)
            Text("Add tag", style = Metal.Body.copy(color = Metal.TextSecondary))
        }
    }
    val typed = adding ?: return
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
        Field(typed, { adding = it }, "New tag", Modifier.weight(1f), "New tag", TAG_LIMIT, small = true, focus = focus) { add(typed) }
        MetalButton(if (typed.isBlank()) "Cancel" else "Add") { add(typed) }
    }
    val fits = known.filter { name -> typed.trim().trimStart('#').lowercase() in name.lowercase() && tags.none { it.equals(name, ignoreCase = true) } }.take(6)
    if (fits.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalArrangement = Arrangement.spacedBy(9.dp)) {
        for (name in fits) Text(
            name, Modifier.chip(false).clickable(role = Role.Button) { add(name) }.padding(horizontal = 11.dp, vertical = 7.dp),
            style = Metal.Small.copy(color = Metal.Text), maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}

// ---- Pictures ----

/** On a picture, so it has its own dark background. */
@Composable
fun Pill(modifier: Modifier, amber: Boolean = false, content: @Composable () -> Unit) = Box(
    modifier.padding(7.dp).clip(CircleShape)
        .background(if (amber) Metal.AmberTint else Metal.Canvas.copy(alpha = 0.85f))
        .border(1.dp, if (amber) Metal.Amber else Metal.Border, CircleShape)
        .padding(horizontal = 8.dp, vertical = 3.dp),
) { content() }

@Composable
fun DurationPill(seconds: Double, modifier: Modifier) =
    Pill(modifier) { Text(formatDuration(seconds), style = Metal.Numbers.copy(fontSize = 12.sp, lineHeight = 14.sp)) }

/** A clip's picture with round corners, [width] pixels wide. */
@Composable
fun Thumb(file: File?, width: Int, modifier: Modifier = Modifier, on: Boolean = false, content: @Composable BoxScope.() -> Unit = {}) {
    val shape = RoundedCornerShape(Metal.Radius)
    Box(modifier.aspectRatio(16f / 9f).clip(shape)) {
        ClipPicture(file, width, Modifier.fillMaxSize())
        content()
        Box(Modifier.matchParentSize().border(if (on) 2.dp else 1.dp, if (on) Metal.Amber else Metal.Border, shape))
    }
}

/** [Thumb] to pick or leave out. */
@Composable
fun PickThumb(clip: Clip, file: File?, width: Int, on: Boolean, modifier: Modifier = Modifier, onPick: (Boolean) -> Unit) = Thumb(
    file, width,
    modifier.toggleable(on, role = Role.Checkbox, onValueChange = onPick).semantics { contentDescription = clip.heading }, on,
) {
    Tick(on, Modifier.align(Alignment.TopEnd).padding(7.dp))
    if (clip.details != null) DurationPill(clip.editedSecs, Modifier.align(Alignment.BottomEnd))
}

/** How far something is, or with null only that it's still going. */
@Composable
fun ProgressLine(fraction: Float?, modifier: Modifier = Modifier) {
    val line = modifier.fillMaxWidth().height(4.dp).clip(CircleShape)
    if (fraction == null) LinearProgressIndicator(line, Metal.Amber, Metal.BorderStrong, gapSize = 0.dp)
    else LinearProgressIndicator({ fraction }, line, Metal.Amber, Metal.BorderStrong, gapSize = 0.dp, drawStopIndicator = {})
}

/** Something that was done, for [SaidBar]. Not a data class: the same words can be said again. */
class Said(val what: String)

/** Says for a moment that something was done, over the screen that comes next. Taps go through it. */
@Composable
fun SaidBar(said: Said, modifier: Modifier = Modifier, onGone: () -> Unit) {
    val time = LocalAccessibilityManager.current?.calculateRecommendedTimeoutMillis(3_000, containsIcons = true, containsText = true) ?: 3_000
    val shown = remember(said) { MutableTransitionState(false) }
    LaunchedEffect(said) {
        shown.targetState = true
        delay(time)
        shown.targetState = false
        delay(400)
        onGone()
    }
    AnimatedVisibility(shown, modifier.safeDrawingPadding().padding(Metal.Margin), fadeIn(), fadeOut()) {
        Row(
            Modifier.background(Metal.Control, RoundedCornerShape(Metal.Radius)).border(1.dp, Metal.BorderStrong, RoundedCornerShape(Metal.Radius))
                .padding(horizontal = 14.dp, vertical = 11.dp).semantics { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
        ) {
            MetalIcon(R.drawable.ic_check, null, Metal.Amber, 20.dp)
            Text(said.what, style = Metal.Body)
        }
    }
}
