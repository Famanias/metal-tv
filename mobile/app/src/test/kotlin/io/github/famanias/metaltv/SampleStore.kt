package io.github.famanias.metaltv

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import java.io.File
import java.time.Instant
import java.time.temporal.ChronoUnit

/** Made-up clips, for tests and pictures of the screens. [calls] has what the screens asked for. */
class SampleStore(first: StoreState = StoreState(Account.Connected("player@example.com"), sampleClips)) : ClipStore {
    private val context: Context = ApplicationProvider.getApplicationContext()
    override val state = MutableStateFlow(first)
    val calls = mutableListOf<String>()

    /** What [latest] answers with. Null means there's no internet. */
    var now: ((Clip) -> Clip)? = { it }

    override fun connect(activity: ComponentActivity) { calls += "connect" }
    override fun disconnect() { calls += "disconnect" }
    override fun refresh(byHand: Boolean) { calls += if (byHand) "refresh by hand" else "refresh" }
    override fun setWifiOnly(on: Boolean) { calls += "wifiOnly $on"; state.update { it.copy(wifiOnly = on) } }
    override fun download(clip: Clip) { calls += "download ${clip.id}" }
    override fun cancelDownload(clip: Clip) { calls += "cancel ${clip.id}" }
    override fun removeDownload(clip: Clip) { calls += "remove ${clip.id}" }
    override fun upload(video: NewVideo) { calls += "upload ${video.title}" }
    override fun cancelUpload(id: String) { calls += "cancel upload $id" }
    override fun retryUpload(id: String) { calls += "retry upload $id" }
    var link: ShareLink? = null
    override suspend fun shareLink(clip: Clip) = link
    override suspend fun makeShareLink(clip: Clip, video: File, about: String, onProgress: (Float) -> Unit): ShareLink {
        calls += "link ${video.readText()}"
        return ShareLink("https://drive.google.com/file/d/new/view", about).also { link = it }
    }
    override suspend fun removeShareLink(clip: Clip) { calls += "no link"; link = null }
    override fun removeAllDownloads() { calls += "remove all" }
    override fun video(clip: Clip): File? =
        if (state.value.downloads[clip.id] is Download.Done) File(context.filesDir, "${clip.id}.mp4") else null
    override fun videoUri(clip: Clip): Uri = Uri.fromFile(File(context.filesDir, "${clip.id}.mp4"))
    @get:UnstableApi
    override val playerSource get() = DefaultDataSource.Factory(context)
    override suspend fun latest(clip: Clip): Clip = (now ?: throw java.io.IOException("offline"))(clip)

    /** Changes these clips at once, as the real one does. */
    private fun change(clips: List<Clip>, to: (ClipDetails) -> ClipDetails) = state.update { now ->
        val ids = clips.map { it.id }.toSet()
        now.copy(clips = now.clips.map { if (it.id in ids && it.details != null) it.copy(details = to(it.details)) else it })
    }
    private fun ids(clips: List<Clip>) = clips.joinToString(",") { it.id }

    override fun edit(clip: Clip, title: String, tags: List<String>, note: String, favorite: Boolean) {
        calls += "edit ${clip.id}: $title, $tags, $note, $favorite"
        change(listOf(clip)) { it.copy(title = title, tags = tags, note = note, favorite = favorite) }
    }
    override fun saveEdit(clip: Clip, edit: Edit) {
        calls += "cut ${clip.id}"
        change(listOf(clip)) { it.copy(edit = edit.keeping(it.edit!!)) }
    }
    override fun setFavorite(clips: List<Clip>, on: Boolean) { calls += "favorite ${ids(clips)} $on"; change(clips) { it.copy(favorite = on) } }
    override fun addToAlbum(clips: List<Clip>, album: String) { calls += "add ${ids(clips)} to $album"; change(clips) { it.copy(tags = it.tags.withTag(album)) } }
    override fun removeFromAlbum(clips: List<Clip>, album: String) { calls += "take ${ids(clips)} from $album"; change(clips) { it.copy(tags = it.tags - album) } }
    override fun renameAlbum(from: String, to: String) {
        calls += "rename $from to $to"
        change(state.value.clips) { details -> details.copy(tags = details.tags.map { if (it == from) to else it }) }
    }
    override fun delete(clips: List<Clip>, alsoFromPc: Boolean) {
        calls += "delete ${ids(clips)}" + if (alsoFromPc) " and from the PC" else ""
        state.update { it.copy(clips = it.clips - clips.toSet()) }
    }
    private fun moments(clip: Clip, to: (List<Moment>) -> List<Moment>) = change(listOf(clip)) { it.copy(moments = to(clip.moments).sortedBy(Moment::atMs)) }
    override fun addBookmark(clip: Clip, atMs: Long, label: String) { calls += "bookmark ${clip.id} $atMs"; moments(clip) { it + Moment(atMs, "bookmark", "phone", label) } }
    override fun renameBookmark(clip: Clip, atMs: Long, label: String) {
        calls += "name ${clip.id} $atMs $label"
        moments(clip) { all -> all.map { if (it.isBookmark && it.atMs == atMs) it.copy(label = label) else it } }
    }
    override fun removeBookmark(clip: Clip, atMs: Long) { calls += "unmark ${clip.id} $atMs"; moments(clip) { all -> all.filterNot { it.isBookmark && it.atMs == atMs } } }

    /** A coloured picture instead of a game. */
    override fun picture(clip: Clip): File? {
        if (clip.details?.picture == null) return null
        val file = File(context.cacheDir, "${clip.id}.jpg")
        if (!file.exists()) {
            val picture = Bitmap.createBitmap(640, 360, Bitmap.Config.ARGB_8888)
            val hue = (clip.id.hashCode() and 0xFFFF) % 360f
            val from = Color.HSVToColor(floatArrayOf(hue, 0.5f, 0.6f))
            val to = Color.HSVToColor(floatArrayOf((hue + 60) % 360, 0.6f, 0.25f))
            val paint = Paint().apply { shader = LinearGradient(0f, 0f, 640f, 360f, from, to, Shader.TileMode.CLAMP) }
            Canvas(picture).drawRect(0f, 0f, 640f, 360f, paint)
            file.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 90, it) }
        }
        return file
    }
}

fun sampleDetails(
    id: String,
    title: String,
    game: String,
    ago: Long = 0,
    seconds: Double = 30.0,
    tags: List<String> = emptyList(),
    note: String = "",
    favorite: Boolean = false,
    bookmarks: List<Bookmark> = emptyList(),
    edit: Edit? = Edit(emptyList(), emptyList(), emptyList(), null),
    kind: Kind = Kind.Clip,
) = ClipDetails(
    version = DETAILS_VERSION, id = id, title = title, game = game,
    createdAt = Instant.now().minus(ago, ChronoUnit.HOURS).toString(),
    durationSecs = seconds, width = 1920, height = 1080,
    tracks = listOf(Track("mix", 0), Track("game", 1), Track("mic", 2)),
    tags = tags, note = note, favorite = favorite, bookmarks = bookmarks, edit = edit,
    editUnreadable = edit == null, outdatedExport = false, picture = "picture-$id", kind = kind,
)

fun sampleClip(details: ClipDetails, megabytes: Long = 60) = Clip(
    details.id, "video-${details.id}", "${details.id}.mp4", megabytes * 1024 * 1024, details.createdAt, details,
)

val sampleClips = listOf(
    sampleClip(
        sampleDetails(
            "ascent", "Ascent 1v4 Clutch", "VALORANT", 0, 120.0, listOf("clutch", "ranked"),
            "Last round, everyone was quiet on the call.", true, listOf(Bookmark(75_000), Bookmark(97_000)),
        ), 210,
    ),
    sampleClip(sampleDetails("ring", "Final Ring Wipe", "Apex Legends", 3, 78.0, listOf("Ranked"))),
    // Has something hidden.
    sampleClip(
        sampleDetails(
            "baron", "Baron Steal", "League of Legends", 20, 45.0, kind = Kind.Export,
            edit = Edit(emptyList(), listOf(HiddenBox(0.42f, 0.35f, 0.16f, 0.07f)), emptyList(), null),
        ),
    ),
    sampleClip(sampleDetails("auto", "VALORANT_2026-12-20_18-30-00", "VALORANT", 60)),
    sampleClip(sampleDetails("session", "Sunday Session", "VALORANT", 80, 5400.0, kind = Kind.Session), 4300),
    // Uploaded with "Upload Only the Videos" on.
    Clip("bare", "video-bare", "Rocket League_2026-12-18_21-00-00.mp4", 50 shl 20, "2026-12-18T21:05:00Z", null, NoDetails.Missing),
)
