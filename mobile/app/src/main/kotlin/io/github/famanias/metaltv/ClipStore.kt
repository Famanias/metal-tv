package io.github.famanias.metaltv

import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSource
import kotlinx.coroutines.flow.StateFlow
import java.io.File

/** Everything the screens know and can do. [DriveStore] is the real one, tests have a made-up one. */
interface ClipStore {
    val state: StateFlow<StoreState>

    /** Opens Google's own sign-in page if it's needed. How it went is in [StoreState.account]. */
    fun connect(activity: ComponentActivity)

    /** Forgets the account and deletes everything kept on this phone. Drive stays as it is. */
    fun disconnect()

    /** Asks Drive again, unless it just did. [byHand] is when the user asks for it, which always does. */
    fun refresh(byHand: Boolean = false)

    fun setWifiOnly(on: Boolean)

    fun download(clip: Clip)
    fun cancelDownload(clip: Clip)
    fun removeDownload(clip: Clip)
    fun removeAllDownloads()

    /** The preview, or null if there's none that is safe to show, or not yet. */
    fun picture(clip: Clip): File?

    /** The whole video, once downloaded. In `noBackupFilesDir/drive/videos`, the only folder that can be shared. */
    fun video(clip: Clip): File?

    /** The downloaded video, or the one on Drive. Play it with [playerSource]. */
    fun videoUri(clip: Clip): Uri

    /** Signs its requests to Drive, and reads downloaded files too. */
    @get:UnstableApi
    val playerSource: DataSource.Factory

    /**
     * The clip as the PC describes it right now, for just before sharing.
     * @throws java.io.IOException if Drive can't be asked.
     */
    suspend fun latest(clip: Clip): Clip

    /**
     * Uploads a video from this phone, now or once there's a connection, also after a restart. The PC
     * then downloads it into its library. Does nothing for an [NewVideo.id] that's on its way or on
     * Drive already. Needs a connected account. [StoreState.uploads] says how it goes, until the clip
     * is in [StoreState.clips] instead.
     */
    fun upload(video: NewVideo)
    fun cancelUpload(id: String)
    fun retryUpload(id: String)

    /**
     * The clip's link that anyone can watch at, or null if it's off.
     * @throws java.io.IOException with a sentence for the user, as the two below.
     */
    suspend fun shareLink(clip: Clip): ShareLink?

    /** Uploads [video] beside the clip and gives its link. An earlier link of the clip stops working. */
    suspend fun makeShareLink(clip: Clip, video: File, about: String, onProgress: (Float) -> Unit): ShareLink
    suspend fun removeShareLink(clip: Clip)

    // These work without internet too: [StoreState.clips] has the change at once, and the PC gets it later.

    fun edit(clip: Clip, title: String, tags: List<String>, note: String, favorite: Boolean)

    /** Keeps [edit] with the clip. What the PC hid or muted stays that way. */
    fun saveEdit(clip: Clip, edit: Edit)
    fun setFavorite(clips: List<Clip>, on: Boolean)

    /** An album is a tag, so it's there as soon as a clip is in it. */
    fun addToAlbum(clips: List<Clip>, album: String)
    fun removeFromAlbum(clips: List<Clip>, album: String)
    fun renameAlbum(from: String, to: String)

    /** Moves them to Drive's trash. With [alsoFromPc] the PC's file goes to its Recycle Bin. */
    fun delete(clips: List<Clip>, alsoFromPc: Boolean)

    /** If there's one at that time already, it goes just behind it. */
    fun addBookmark(clip: Clip, atMs: Long, label: String = "")
    fun renameBookmark(clip: Clip, atMs: Long, label: String)
    fun removeBookmark(clip: Clip, atMs: Long)
}

data class StoreState(
    val account: Account = Account.Loading,
    /** Newest first. Kept on the phone, so it's there without internet too. */
    val clips: List<Clip> = emptyList(),
    val refreshing: Boolean = false,
    /** Why the last refresh didn't work: a whole sentence for the user. */
    val problem: String? = null,
    val space: DriveSpace? = null,
    /** By [Clip.id]. */
    val downloads: Map<String, Download> = emptyMap(),
    val wifiOnly: Boolean = true,
    /** Goes up whenever a preview came or went. */
    val pictures: Int = 0,
    /** The [Clip.id]s with changes that the PC hasn't taken over yet. */
    val waiting: Set<String> = emptySet(),
    /** Videos from this phone on their way to Drive. */
    val uploads: List<Upload> = emptyList(),
)

/** [about] says which edits are in the video, so a link to an older one isn't taken for the current one. */
data class ShareLink(val address: String, val about: String)

sealed interface Account {
    /** Only for a moment after the start. */
    data object Loading : Account

    /** [problem] is why signing in didn't work: a whole sentence for the user. */
    data class None(val problem: String? = null) : Account
    data object Connecting : Account
    data class Connected(val email: String) : Account

    /** Google wants the user to sign in again. The clips stay. */
    data class Expired(val email: String) : Account
}

/** In bytes, for all of the user's Google account. [limit] is null if there's none. */
data class DriveSpace(val used: Long, val limit: Long?)

sealed interface Download {
    /** [fraction] is from 0 to 1. */
    data class Running(val fraction: Float) : Download
    data class Done(val bytes: Long) : Download

    /** [why] is a whole sentence for the user. */
    data class Failed(val why: String) : Download
}
