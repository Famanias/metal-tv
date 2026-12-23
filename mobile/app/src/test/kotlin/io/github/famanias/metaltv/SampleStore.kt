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
    override fun removeAllDownloads() { calls += "remove all" }
    override fun video(clip: Clip): File? =
        if (state.value.downloads[clip.id] is Download.Done) File(context.filesDir, "${clip.id}.mp4") else null
    override fun videoUri(clip: Clip): Uri = Uri.fromFile(File(context.filesDir, "${clip.id}.mp4"))
    @get:UnstableApi
    override val playerSource get() = DefaultDataSource.Factory(context)
    override suspend fun latest(clip: Clip): Clip = (now ?: throw java.io.IOException("offline"))(clip)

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
