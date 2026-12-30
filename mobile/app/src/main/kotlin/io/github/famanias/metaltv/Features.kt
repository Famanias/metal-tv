package io.github.famanias.metaltv

/**
 * What's being built. A release or trial build only has the ones that are [ready], so that nothing
 * leads to a screen that does nothing yet. A debug build has them all.
 */
enum class Feature(private val ready: Boolean) {
    /** Details, albums, favorites, deleting and bookmarks. */
    Manage(false),
    Import(false),
    /** Making a new video of a clip and sending it anywhere. Without it, Share sends the file as it is. */
    Export(false),
    Record(false),
    Edit(false),
    Join(false),
    Montage(false),
    Stats(false);

    companion object {
        val here: Set<Feature> = entries.filterTo(mutableSetOf()) { it.ready || BuildConfig.DEBUG }
    }
}
