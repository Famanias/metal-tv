package io.github.famanias.metaltv

import org.junit.Assert.assertEquals
import org.junit.Test

class FiltersTest {
    private val clips = listOf(
        clip("new", "Ascent Clutch", "VALORANT", listOf("Clutch", "ranked"), "Quiet on the call", favorite = true),
        clip("middle", "Ring Wipe", "Apex Legends", listOf("clutch")),
        clip("old", "VALORANT_2026-12-20_18-30-00", "Valorant"),
        Clip("bare", "v", "Rocket League_2026-12-18_21-00-00.mp4", 1, "2026-12-18T21:05:00Z", null, NoDetails.Missing),
    )

    private fun clip(id: String, title: String, game: String, tags: List<String> = emptyList(), note: String = "", favorite: Boolean = false) =
        sampleClip(sampleDetails(id, title, game, tags = tags, note = note, favorite = favorite))

    private fun ids(filters: Filters) = filterClips(clips, filters).map { it.id }

    @Test fun every_word_has_to_be_somewhere() {
        assertEquals(listOf("new", "middle", "old", "bare"), ids(Filters()))
        assertEquals(listOf("new", "middle", "old", "bare"), ids(Filters("  # ")))
        assertEquals(listOf("new"), ids(Filters("valorant  #CLUTCH")))
        assertEquals(listOf("new"), ids(Filters("quiet ranked")))
        assertEquals(listOf("old"), ids(Filters("2026-12-20")))
        assertEquals(listOf("bare"), ids(Filters("rocket")))
        assertEquals(emptyList<String>(), ids(Filters("rocket clutch")))
    }

    @Test fun filters_go_together_and_ignore_capitals() {
        assertEquals(listOf("new", "old"), ids(Filters(game = "valorant")))
        assertEquals(listOf("new", "middle"), ids(Filters(collection = "CLUTCH")))
        assertEquals(listOf("new"), ids(Filters(favorites = true)))
        assertEquals(emptyList<String>(), ids(Filters(game = "Apex Legends", favorites = true)))
    }

    @Test fun lists_have_each_name_once() {
        assertEquals(listOf("Apex Legends", "Valorant"), gamesOf(clips))
        assertEquals(listOf("clutch", "ranked"), collectionsOf(clips))
    }

    @Test fun what_no_longer_exists_stops_filtering() {
        val filters = Filters("a", "VALORANT", "gone", true)
        assertEquals(Filters("a", "Valorant", null, true), filters.known(gamesOf(clips), collectionsOf(clips)))
    }
}
