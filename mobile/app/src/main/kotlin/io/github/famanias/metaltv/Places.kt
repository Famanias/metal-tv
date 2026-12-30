package io.github.famanias.metaltv

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** Every screen but the library, which is under all of them. Clips are [Clip.id]s. */
@Serializable
sealed interface Place {
    @Serializable data object Settings : Place
    @Serializable data class Watch(val clip: String) : Place
    @Serializable data class Details(val clip: String) : Place

    /** A new album with these clips in it, or with a [name] the one to change. */
    @Serializable data class Album(val name: String? = null, val clips: List<String> = emptyList()) : Place
    @Serializable data class Import(val videos: List<String>) : Place
    @Serializable data object Record : Place
    @Serializable data class Edit(val clip: String) : Place

    /** The editor with a new video of these cuts, in this order. They can be of one clip or of many. */
    @Serializable data class NewVideo(val cuts: List<Cut>) : Place
    @Serializable data class Join(val clips: List<String>) : Place
    @Serializable data object Montage : Place
    @Serializable data object Stats : Place
}

/** Which screens are open, the last one on top. */
class Places(first: List<Place> = emptyList()) {
    var open by mutableStateOf(first); private set
    val top: Place? get() = open.lastOrNull()

    fun go(to: Place) { if (to != top) open = open + to }
    fun back() { open = open.dropLast(1) }

    /** Goes on to a screen that Back doesn't come back from to this one. */
    fun swap(to: Place) { open = open.dropLast(1) + to }

    /** Closes the screens of clips that aren't there anymore. */
    fun close(clip: String) {
        open = open.filterNot { it == Place.Watch(clip) || it == Place.Details(clip) || it == Place.Edit(clip) }
    }

    companion object {
        val Saver = Saver<Places, String>({ Json.encodeToString(it.open) }, { Places(Json.decodeFromString(it)) })
    }
}

@Composable
fun rememberPlaces() = rememberSaveable(saver = Places.Saver) { Places() }
