package io.github.famanias.metaltv

import android.content.Context
import android.content.Intent
import androidx.core.content.FileProvider
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import java.io.IOException

/** Why a clip can't be shared from the phone. [why] is for the user. */
enum class NotShareable(val why: String) {
    NoDetails("Google Drive has no details for this clip, so something in it may have to stay hidden. Share it from Metal TV on your PC."),
    Unreadable("The details of this clip can't be read, so something in it may have to stay hidden. Share it from Metal TV on your PC."),
    NeedsUpdate("This clip comes from a newer Metal TV. Update Metal TV on this phone to share it."),
    Outdated("You hid or muted something after this export was made. Export it again with Metal TV on your PC."),
    Hidden("Parts of this clip are hidden, and the file on Google Drive is the original. Share it from Metal TV on your PC, so what you hid stays hidden."),
    Sound("You muted or changed some of the sound, and the file on Google Drive is the original. Share it from Metal TV on your PC."),
    Cut("You cut this clip into parts, and the file on Google Drive is the original. Share it from Metal TV on your PC."),
}

/**
 * Null if the clip's own file may leave the phone. Anything unknown means it may not. Stricter than
 * the PC's `original_is_shareable`, which can offer an export instead.
 */
fun notShareable(clip: Clip): NotShareable? {
    val details = clip.details ?: return when (clip.noDetails) {
        NoDetails.NeedsUpdate -> NotShareable.NeedsUpdate
        NoDetails.Missing -> NotShareable.NoDetails
        NoDetails.Unreadable, null -> NotShareable.Unreadable
    }
    val edit = details.edit
    return when {
        edit == null || details.editUnreadable -> NotShareable.Unreadable
        details.outdatedExport -> NotShareable.Outdated
        edit.blur.isNotEmpty() -> NotShareable.Hidden
        edit.volumes.any { it.muted || it.gain != 1f } -> NotShareable.Sound
        edit.parts.isNotEmpty() -> NotShareable.Cut
        else -> null
    }
}

val Clip.trimmed: Boolean get() = details?.edit?.trim != null

sealed interface ShareEnd {
    data class Ready(val clip: Clip, val file: File) : ShareEnd
    data class Refused(val clip: Clip, val reason: NotShareable) : ShareEnd

    /** [why] is a whole sentence for the user. */
    data class Problem(val why: String) : ShareEnd
}

/**
 * Asks Drive, downloads, and asks Drive again: the last thing before [ShareEnd.Ready] is always a
 * fresh answer that allows it. [agreeToWhole] asks the user about a trimmed clip. Null if the user
 * stopped it.
 */
suspend fun prepareShare(store: ClipStore, clip: Clip, agreeToWhole: suspend () -> Boolean): ShareEnd? {
    var agreed = false
    while (true) {
        val now = try {
            store.latest(clip)
        } catch (_: IOException) {
            return ShareEnd.Problem("Connect to the internet to share this clip.")
        }
        notShareable(now)?.let { return ShareEnd.Refused(now, it) }
        if (now.trimmed && !agreed) {
            if (!agreeToWhole()) return null
            agreed = true
            continue
        }
        store.video(now)?.let { return ShareEnd.Ready(now, it) }
        when (val end = store.downloadNow(now)) {
            is Download.Done -> if (store.video(now) == null) return ShareEnd.Problem("The video isn't on this phone. Try again.")
            is Download.Failed -> return ShareEnd.Problem(end.why)
            else -> return null
        }
    }
}

/** Waits until the download is over. Null if the user stopped it. */
private suspend fun ClipStore.downloadNow(clip: Clip): Download? {
    val before = state.value.downloads[clip.id]
    if (before !is Download.Running) {
        download(clip)
        // An earlier failure may still be there for a moment.
        withTimeoutOrNull(5_000) { state.first { it.downloads[clip.id] !== before } }
    }
    return state.map { it.downloads[clip.id] }.first { it !is Download.Running }
}

/** Android's own share sheet. The app chosen there can read this one video, and nothing else. */
fun shareIntent(context: Context, ready: ShareEnd.Ready): Intent {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.share", ready.file, ready.clip.fileName)
    val send = Intent(Intent.ACTION_SEND).setType("video/mp4").putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    return Intent.createChooser(send, null)
}
