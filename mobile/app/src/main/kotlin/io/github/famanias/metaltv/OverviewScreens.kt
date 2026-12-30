package io.github.famanias.metaltv

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import java.time.LocalDate
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale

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

/** The numbers, and all [clips] by date on the other tab. [clips] are of the chosen game only, newest first. */
@Composable
fun StatsScreen(
    state: StatsState, clips: List<Clip>, picture: (Clip) -> File?, onGame: (String?) -> Unit, onBy: (StatsBy) -> Unit,
    onOpen: (Clip) -> Unit, onBack: () -> Unit,
) = Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))) {
    var byDate by rememberSaveable { mutableStateOf(false) }
    Header("Stats", onBack)
    Column(Modifier.padding(start = Metal.Margin, top = 18.dp, end = Metal.Margin, bottom = 9.dp), Arrangement.spacedBy(21.dp)) {
        Segments(listOf(false, true), byDate, Modifier.fillMaxWidth(), fill = true, label = { if (it) "Timeline" else "Stats" }) { byDate = it }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { Choice("All Games", state.games, state.game, onChoose = onGame) }
            if (!byDate) Segments(StatsBy.entries, state.by, label = { it.label }, onChoose = onBy)
        }
    }
    if (byDate) ByDate(clips, picture, onOpen) else Numbers(state)
}

@Composable
private fun Numbers(state: StatsState) = LazyColumn(
    contentPadding = PaddingValues(Metal.Margin, 12.dp, Metal.Margin, 18.dp + WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues().calculateBottomPadding()),
    verticalArrangement = Arrangement.spacedBy(28.dp),
) {
    item {
        Row(Modifier.height(IntrinsicSize.Min), Arrangement.spacedBy(14.dp)) {
            for ((count, what) in listOf(state.clips to "Clips", state.multiKills to "Multi-kills")) Column(
                Modifier.weight(1f).fillMaxHeight().panel().padding(horizontal = 17.dp, vertical = 18.dp), Arrangement.spacedBy(4.dp),
            ) {
                Text("$count", style = Metal.Heading.copy(fontSize = 27.sp))
                Text(what, style = Metal.Small)
            }
        }
    }
    if (state.bars.isNotEmpty()) item {
        Labeled(if (state.by == StatsBy.Week) "Clips per week" else "Clips per month") { Bars(state.bars, state.by) }
    }
    if (state.byGame.isNotEmpty()) item {
        Labeled("By game") {
            Column(Modifier.fillMaxWidth().panel()) {
                for ((i, entry) in state.byGame.withIndex()) {
                    if (i > 0) Line(17.dp)
                    Row(Modifier.fillMaxWidth().heightIn(min = 47.dp).padding(horizontal = 17.dp, vertical = 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                        Text(entry.first, Modifier.weight(1f), style = Metal.Body, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(countOf(entry.second), style = Metal.Body.copy(color = Metal.TextSecondary))
                    }
                }
            }
        }
    }
}

private fun LocalDate.say(pattern: String) = DateTimeFormatter.ofPattern(pattern, Locale.ENGLISH).format(this)

/** One bar for each week or month. Now is amber. */
@Composable
private fun Bars(bars: List<StatsBar>, by: StatsBy) = Row(
    Modifier.fillMaxWidth().panel().padding(horizontal = 11.dp, vertical = 18.dp), Arrangement.spacedBy(5.dp), Alignment.Bottom,
) {
    val most = bars.maxOf { it.clips }.coerceAtLeast(1)
    for ((i, bar) in bars.withIndex()) {
        val from = bar.from.say(if (by == StatsBy.Week) "MMM d" else "MMM")
        Column(
            Modifier.weight(1f).semantics(mergeDescendants = true) { contentDescription = "$from: ${countOf(bar.clips)}" },
            Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally,
        ) {
            Text("${bar.clips}", style = Metal.Title.copy(fontSize = 14.sp))
            Box(
                Modifier.fillMaxWidth(0.76f).height(maxOf(104.dp * bar.clips / most, 2.dp))
                    .background(if (i == bars.lastIndex) Metal.Amber else Metal.BorderStrong, RoundedCornerShape(topStart = 4.dp, topEnd = 4.dp)),
            )
            Text(from, Modifier.padding(top = 2.dp), style = Metal.Small.copy(fontSize = 12.sp), maxLines = 1, softWrap = false)
        }
    }
}

/** `Today`, `Yesterday`, `Dec 28`, or with the year if it's another one. */
fun sayDay(day: LocalDate, today: LocalDate): String = when {
    day == today -> "Today"
    day == today.minusDays(1) -> "Yesterday"
    day.year == today.year -> day.say("MMM d")
    else -> day.say("MMM d, yyyy")
}

/** All clips under the day they're from, along a line. */
@Composable
private fun ByDate(clips: List<Clip>, picture: (Clip) -> File?, onOpen: (Clip) -> Unit) {
    val now = remember { ZonedDateTime.now() }
    val days = remember(clips) { clips.groupBy { it.createdAt.atZone(now.zone).toLocalDate() }.toList() }
    val width = with(LocalDensity.current) { 130.dp.roundToPx() }
    if (clips.isEmpty()) return Text("No clips yet.", Modifier.padding(Metal.Margin), style = Metal.Body.copy(color = Metal.TextSecondary))
    LazyColumn(contentPadding = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues()) {
        for ((d, entry) in days.withIndex()) {
            val (day, here) = entry
            item(key = "$day") {
                OnLine(above = d > 0, dot = true, now = d == 0) {
                    Text(sayDay(day, now.toLocalDate()), Modifier.padding(vertical = 12.dp).semantics { heading() }, style = Metal.Title.copy(fontSize = 17.sp))
                }
            }
            items(here, key = { it.videoId }) { clip ->
                OnLine(above = true, dot = false, now = false) {
                    Row(
                        Modifier.padding(bottom = 16.dp).fillMaxWidth().panel().clickable(role = Role.Button) { onOpen(clip) }.padding(9.dp),
                        Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
                    ) {
                        Thumb(picture(clip), width, Modifier.width(130.dp))
                        Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
                            Text(clip.heading, style = Metal.Title.copy(fontSize = Metal.Body.fontSize), maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Line()
                            val time = DateTimeFormatter.ofPattern("HH:mm", Locale.ENGLISH).format(clip.createdAt.atZone(now.zone))
                            val game = clip.game.takeIf { it.isNotEmpty() && !clip.headingHasGame }
                            Text(listOfNotNull(game, time).joinToString(" • "), style = Metal.Small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        }
    }
}

/** Beside the line that joins the days, with a [dot] on it for a new one. */
@Composable
private fun OnLine(above: Boolean, dot: Boolean, now: Boolean, content: @Composable () -> Unit) = Row(
    Modifier.fillMaxWidth().height(IntrinsicSize.Min).padding(start = Metal.Margin, end = Metal.Margin),
) {
    Box(Modifier.width(27.dp).fillMaxHeight()) {
        Column(Modifier.fillMaxHeight().padding(start = 7.dp)) {
            Box(Modifier.width(2.dp).weight(1f).background(if (above) Metal.Border else Metal.Canvas))
            Box(Modifier.width(2.dp).weight(1f).background(Metal.Border))
        }
        if (dot) Box(Modifier.align(Alignment.CenterStart).size(16.dp).background(Metal.Canvas, CircleShape), Alignment.Center) {
            Box(Modifier.size(11.dp).background(if (now) Metal.Amber else Metal.TextSecondary, CircleShape))
        }
    }
    Box { content() }
}
