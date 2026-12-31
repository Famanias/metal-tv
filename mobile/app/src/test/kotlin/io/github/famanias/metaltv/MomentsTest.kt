package io.github.famanias.metaltv

import androidx.activity.ComponentActivity
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = PHONE)
class MomentsTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private fun kill(label: String, at: Long = 0) = Moment(at, "kill", "game", label)

    @Test fun every_kind_has_its_icon() {
        // The words of `Moment::label` on the PC.
        val words = mapOf(
            "Kill" to "Kill", "KO" to "Kill", "Double Kill" to "2K", "Double" to "2K", "Triple Kill" to "3K", "4 Kills" to "4K",
            "Ultra Kill" to "4K", "Quadra Kill" to "4K", "Quad" to "4K", "Ace" to "Ace", "Rampage" to "5K", "Pentakill" to "5K",
            "Penta" to "5K", "Hexa" to "6K", "6 Kills" to "6K", "" to "Kill",
        )
        for ((label, short) in words) assertEquals(label, short, kill(label).icon.short)
        assertEquals(MomentIcon.Steal, Moment(0, "steal", label = "Baron Steal").icon)
        assertEquals(MomentIcon.Bookmark, Moment(0, "bookmark", label = "Ace").icon)
        assertEquals("Bookmark", Moment(0, "bookmark").name)
        val all = listOf(
            MomentIcon.Bookmark, MomentIcon.Kill, MomentIcon.Multi(2), MomentIcon.Multi(3), MomentIcon.Multi(4), MomentIcon.Ace,
            MomentIcon.Steal, MomentIcon.Multi(5), MomentIcon.Group(3), MomentIcon.Group(12),
        )
        compose.show {
            Column(Modifier.padding(16.dp), Arrangement.spacedBy(16.dp)) {
                for (size in listOf(28.dp, 56.dp)) for (chosen in listOf(false, true)) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (icon in all) {
                        val text = rememberTextMeasurer()
                        Canvas(Modifier.size(size)) { drawMoment(icon, center, this.size.minDimension / 2, chosen, text) }
                    }
                }
            }
        }
        compose.shot("moment-icons")
    }

    @Test fun moments_that_would_overlap_become_one() {
        val moments = listOf(kill("Kill", 10_000), kill("Double Kill", 12_000), kill("Triple Kill", 14_000), kill("Ace", 60_000), kill("Kill", 130_000))
        val marks = markMoments(moments, 120_000, width = 360f, gap = 13f)
        assertEquals(listOf(MomentIcon.Group(3), MomentIcon.Ace), marks.map { it.icon })
        assertEquals(10_000, marks[0].atMs)
        assertEquals(4, markMoments(moments, 120_000, width = 3600f, gap = 13f).size)
        assertEquals(emptyList<MomentMark>(), markMoments(moments, 0, 360f, 13f))
    }
}
