package io.github.famanias.metaltv

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.time.Instant

/** A video picked from the gallery, before it's uploaded. */
data class ImportItem(
    val id: String,
    val picture: Bitmap?,
    val durationSecs: Double,
    val sizeBytes: Long,
    val title: String,
    val game: String = "",
    val tags: List<String> = emptyList(),
)

/** A video on its way to Drive, as the library shows it. */
data class Upload(val id: String, val title: String, val game: String, val state: UploadState)

sealed interface UploadState {
    /** [why] is what it waits for, such as "Waiting for Wi-Fi". */
    data class Waiting(val why: String) : UploadState

    /** [fraction] is from 0 to 1. */
    data class Running(val fraction: Float) : UploadState

    /** [why] is a whole sentence for the user. */
    data class Failed(val why: String) : UploadState
}

/** A video that can be imported: what the user can change, and what only the file knows. */
private class Picked(val item: ImportItem, val video: NewVideo)

/** Opens Android's own picker, which only shows this app what's picked. The videos are URIs. */
@Composable
fun rememberVideoPicker(onPicked: (List<String>) -> Unit): () -> Unit {
    val context = LocalContext.current
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(MOST)) { videos ->
        for (video in videos) try {
            // The upload can go on after a restart, when the permission from the picker would be gone.
            context.contentResolver.takePersistableUriPermission(video, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: SecurityException) {
            // Some phones' own pickers don't give it. It works until the app is closed then.
        }
        if (videos.isNotEmpty()) onPicked(videos.map { "$it" })
    }
    return { picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.VideoOnly)) }
}

private const val MOST = 20

/** Null if Android can't read it. */
private fun read(context: Context, uri: Uri): Picked? {
    val facts = videoFacts(context, uri) ?: return null
    var name = "Video"
    var size = 0L
    try {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use {
            if (it.moveToFirst()) {
                it.getString(0)?.let { file -> name = file.substringBeforeLast('.') }
                size = it.getLong(1)
            }
        }
    } catch (_: RuntimeException) {
        // The gallery that has it decides what this throws. The name isn't worth failing for.
    }
    val seconds = facts.durationMs / 1000.0
    val video = NewVideo(
        "$uri", name, createdAt = "${facts.madeAt ?: Instant.now()}", durationSecs = seconds, width = facts.width, height = facts.height, fps = facts.fps ?: 30,
        // With more, the PC looks at their names.
        tracks = if (facts.sounds == 1) listOf(Track("game", 0)) else emptyList(),
    )
    return Picked(ImportItem(video.id, frameOf(context, uri, seconds), seconds, size, name), video)
}

@Composable
fun ImportRoute(store: ClipStore, state: StoreState, videos: List<String>, onBack: () -> Unit) {
    val context = LocalContext.current
    var picked by remember { mutableStateOf<List<Picked>?>(null) }
    var unreadable by remember { mutableIntStateOf(0) }
    LaunchedEffect(videos) {
        val all = withContext(Dispatchers.IO) { videos.map { read(context, Uri.parse(it)) } }
        unreadable = all.count { it == null }
        picked = all.filterNotNull()
    }
    val shown = picked ?: return Page("Import videos", onBack) { Text("Reading the videos…", style = Metal.Body) }
    ImportScreen(
        shown.map { it.item }, gamesOf(state.clips), albumsOf(state.clips),
        { new -> picked = shown.map { if (it.item.id == new.id) Picked(new, it.video) else it } },
        { id -> picked = shown.filterNot { it.item.id == id } },
        {
            for (one in shown) store.upload(one.video.copy(title = one.item.title.trim(), game = one.item.game.trim(), tags = one.item.tags))
            onBack()
        },
        onBack,
        when {
            unreadable == 1 -> "One of the videos can't be read on this phone, so it isn't here."
            unreadable > 1 -> "$unreadable of the videos can't be read on this phone, so they aren't here."
            state.wifiOnly -> "They upload to Google Drive over Wi-Fi, then download to your PC."
            else -> null
        },
    )
}
