package io.github.famanias.metaltv

import java.util.TreeMap

/** What the library shows. A collection is a tag. */
data class Filters(
    val query: String = "",
    val game: String? = null,
    val collection: String? = null,
    val favorites: Boolean = false,
) {
    /** Without a game or collection that no clip has anymore, and spelled as in the lists. */
    fun known(games: List<String>, collections: List<String>) = copy(
        game = games.find { same(it, game) },
        collection = collections.find { same(it, collection) },
    )
}

private fun same(a: String, b: String?) = a.lowercase() == b?.lowercase()

/** Every name once, sorted. The library has the newest clip first, and as on the PC the oldest decides the spelling. */
private fun once(names: List<String>): List<String> =
    TreeMap<String, String>().apply { for (name in names) if (name.isNotEmpty()) put(name.lowercase(), name) }.values.toList()

fun gamesOf(clips: List<Clip>) = once(clips.map { it.game })
fun collectionsOf(clips: List<Clip>) = once(clips.flatMap { it.tags })

private val SPACES = Regex("""\s+""")

/** The same rules as `filter_clips` on the PC. */
fun filterClips(clips: List<Clip>, filters: Filters): List<Clip> {
    val words = filters.query.lowercase().split(SPACES).map { it.trimStart('#') }
    return clips.filter { clip ->
        (filters.game == null || same(clip.game, filters.game)) &&
            (filters.collection == null || clip.tags.any { same(it, filters.collection) }) &&
            (clip.favorite || !filters.favorites) && run {
                // Every word has to be somewhere, so "valorant clutch" finds a game and a tag.
                val title = clip.details?.title ?: clip.heading
                val text = (listOf(title, clip.game, clip.details?.note.orEmpty()) + clip.tags).joinToString("\n").lowercase()
                words.all { it in text }
            }
    }
}
