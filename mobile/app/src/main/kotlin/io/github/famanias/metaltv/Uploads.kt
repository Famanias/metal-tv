package io.github.famanias.metaltv

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.media.MediaMetadataRetriever
import android.net.Uri
import androidx.core.net.toUri
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.add
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.security.MessageDigest
import java.time.Instant
import java.util.UUID
import kotlin.coroutines.coroutineContext

/**
 * A video on this phone that goes to Drive, and from there into the PC's library. The file is read
 * where it is and never changed, so it has to stay until the upload is over.
 */
@Serializable
data class NewVideo(
    /** `file:` or `content:`. For the latter, permission to read it has to last, also after a restart. */
    val uri: String,
    val title: String,
    val game: String = "",
    val tags: List<String> = emptyList(),
    /** As [Instant] writes it. */
    val createdAt: String,
    val durationSecs: Double,
    val width: Int,
    val height: Int,
    val fps: Int = 30,
    /** Which sound is in which of the file's sound tracks. */
    val tracks: List<Track> = emptyList(),
    /** A small JPEG file, or null to take one from the video. */
    val picture: String? = null,
    /** An [Kind.Export] is a finished video made of other clips. */
    val kind: Kind = Kind.Clip,
    /** What the clip will be called on Drive and on the PC. */
    val id: String = UUID.randomUUID().toString(),
)

/** The details file, with all that the PC's own has (`ClipDetails` in `metal-cloud/src/details.rs`). */
internal fun detailsJson(video: NewVideo, sizeBytes: Long, videoId: String, pictureId: String?): String = buildJsonObject {
    put("version", DETAILS_VERSION)
    put("id", video.id)
    put("kind", if (video.kind == Kind.Export) "export" else "clip")
    put("title", video.title)
    put("game", video.game)
    put("created_at", video.createdAt)
    put("duration_secs", video.durationSecs)
    put("size_bytes", sizeBytes)
    put("width", video.width)
    put("height", video.height)
    put("fps", video.fps)
    putJsonArray("tracks") {
        for (track in video.tracks) addJsonObject {
            put("kind", track.kind)
            put("stream", track.stream)
            put("gain", 1f)
            put("muted", false)
        }
    }
    putJsonArray("tags") { video.tags.forEach { add(it) } }
    put("note", "")
    put("favorite", false)
    putJsonArray("bookmarks") {}
    putJsonObject("edit") {
        putJsonArray("parts") {}
        putJsonArray("blur") {}
        putJsonArray("volumes") {}
        put("trim", JsonNull)
        put("thumbnail_at", JsonNull)
    }
    put("edit_unreadable", false)
    put("outdated_export", false)
    put("video", videoId)
    put("picture", pictureId)
}.toString()

/** A video in the queue, with how far it got. */
@Serializable
internal data class Queued(
    val video: NewVideo,
    /** IDs on Drive for the video, the details and the picture. Saved before they're used, so nothing is made twice. */
    val ids: List<String> = emptyList(),
    /** The details and the picture are there. */
    val described: Boolean = false,
    /** Of the unfinished upload. As secret as a password. */
    val address: String? = null,
    /** Size of the file that [address] is for. */
    val size: Long = 0,
    /** Why it needs the user: a whole sentence. */
    val failed: String? = null,
)

/** Something that waiting doesn't fix. [message] is a whole sentence for the user. */
private class Hopeless(override val message: String) : IOException(message)
private class Canceled : IOException()

/** One account's videos on their way to Drive, one after the other. */
internal class Uploads(
    private val context: Context,
    private val file: File,
    private val api: DriveApi,
    /** What an upload has to wait for now, such as "Waiting for Wi-Fi", or null. */
    private val waitFor: () -> String?,
    private val write: (File, ByteArray) -> Unit,
    private val onChange: () -> Unit,
    /** It's on Drive: puts the clip in the library, and calls the function to take it off the list in the same step. */
    private val onDone: (id: String, ids: List<String>, remove: () -> Unit) -> Unit,
) {
    @Volatile private var queue: List<Queued> = try {
        metalJson.decodeFromString(file.readText())
    } catch (_: IOException) {
        emptyList()
    } catch (_: IllegalArgumentException) {
        emptyList()
    }
    @Volatile private var now: Pair<String, Float>? = null
    @Volatile private var waiting: String? = null
    private val turn = Mutex()

    val shown: List<Upload>
        get() = queue.map {
            val running = now?.takeIf { (id, _) -> id == it.video.id }
            Upload(
                it.video.id, it.video.title, it.video.game,
                when {
                    it.failed != null -> UploadState.Failed(it.failed)
                    running != null -> UploadState.Running(running.second)
                    else -> UploadState.Waiting(waiting ?: "Waiting for its turn")
                },
            )
        }

    /** Whether there's something that can go on without the user. */
    val left: Boolean get() = queue.any { it.failed == null }

    private fun change(what: (List<Queued>) -> List<Queued>) {
        synchronized(this) {
            val new = what(queue)
            if (new == queue) return
            queue = new
            try {
                if (new.isEmpty()) file.delete() else write(file, metalJson.encodeToString(new).encodeToByteArray())
            } catch (_: IOException) {
                // The phone is full. It's only needed after a restart.
            }
        }
        onChange()
    }

    private fun change(id: String, what: (Queued) -> Queued) = change { all -> all.map { if (it.video.id == id) what(it) else it } }

    fun add(video: NewVideo) = change { all -> if (all.any { it.video.id == video.id }) all else all + Queued(video) }

    fun retry(id: String) = change(id) { it.copy(failed = null) }

    /** Also removes what's on Drive already. */
    fun cancel(id: String): List<String> {
        val entry = queue.find { it.video.id == id } ?: return emptyList()
        change { all -> all.filterNot { it.video.id == id } }
        release(entry.video)
        return entry.ids
    }

    /** Uploads all there is. True if something is left that has to wait. */
    suspend fun run(): Boolean = turn.withLock {
        val tried = mutableSetOf<String>()
        while (true) {
            coroutineContext.ensureActive()
            val next = queue.find { it.failed == null && tried.add(it.video.id) } ?: break
            waiting = waitFor()
            if (waiting != null) break
            val id = next.video.id
            val job = coroutineContext.job
            try {
                show(id, 0f)
                send(next) { job.ensureActive() }
            } catch (_: Canceled) {
            } catch (e: Hopeless) {
                change(id) { it.copy(failed = e.message) }
            } catch (e: DriveError) {
                if (e.status == FULL) change(id) { it.copy(failed = "Google Drive is full. Make room there, then try again.") }
                else { waiting = waitFor() ?: "Waiting for Google Drive"; break }
            } catch (_: SignedOut) {
                waiting = "Waiting for you to connect Google Drive again"
                break
            } catch (_: IOException) {
                waiting = waitFor() ?: "Waiting for a better connection"
                break
            } finally {
                now = null
            }
        }
        onChange()
        left
    }

    private fun show(id: String, fraction: Float) {
        // Often enough for a bar that moves.
        val old = now
        if (old != null && old.first == id && fraction - old.second < 0.005f && fraction < 1) return
        now = id to fraction
        waiting = null
        onChange()
    }

    private fun send(first: Queued, stillWanted: () -> Unit) {
        val video = first.video
        val id = video.id
        fun check() {
            stillWanted()
            if (queue.none { it.video.id == id }) throw Canceled()
        }
        fun entry() = queue.find { it.video.id == id } ?: throw Canceled()
        val size = sizeOf(video)
        if (size == 0L) throw Hopeless("This video is empty.")

        if (first.address == null) {
            // Finished earlier, when the answer or the list was lost.
            val there = api.list(id).find { it.appProperties["metal"] == "clip" && it.size == "$size" }
            if (there != null) return done(video, listOf(there.id) + first.ids.drop(1))
        }
        if (first.ids.size != 3) {
            val ids = api.newIds(3)
            change(id) { it.copy(ids = ids, described = false, address = null) }
        }
        val (videoId, detailsId, pictureId) = entry().ids
        val name = video.title.replace(Regex("""[<>:"/\\|?*\p{Cntrl}]"""), "_").trim().take(100).ifEmpty { "Clip" }
        fun about(kind: String) = mapOf("metal" to kind, "by" to "phone", "clip" to id)

        if (!entry().described || entry().address == null) {
            val folder = api.folder()
            check()
            if (!entry().described) {
                val picture = pictureOf(video)
                if (picture != null) api.putSmall(NewFile(pictureId, "$name.jpg", "image/jpeg", about("picture"), folder), picture)
                val details = detailsJson(video, size, videoId, pictureId.takeIf { picture != null })
                // Before the video: the PC takes it as soon as it's there.
                api.putSmall(NewFile(detailsId, "$name.json", "application/json", about("details"), folder), details.encodeToByteArray())
                change(id) { it.copy(described = true) }
            }
            check()
            if (entry().address == null || entry().size != size) {
                val type = context.contentResolver.getType(video.uri.toUri())?.takeIf { it.startsWith("video/") } ?: "video/mp4"
                val address = try {
                    api.startUpload(NewFile(videoId, "$name.mp4", type, about("clip"), folder), size)
                } catch (e: DriveError) {
                    if (e.status == 409) return verify(entry(), size) else throw e
                }
                change(id) { it.copy(address = address, size = size) }
            }
        }
        try {
            api.upload(entry().address!!, size, { open(video, it) }) { sent ->
                check()
                waitFor()?.let { throw DriveError(it) }
                show(id, sent.toFloat() / size)
            }
        } catch (e: DriveError) {
            // Drive keeps an unfinished upload for a week. Starting again tells if it was finished after all.
            if (e.status != 404) throw e
            change(id) { it.copy(address = null) }
            return send(entry(), stillWanted)
        }
        check()
        verify(entry(), size)
    }

    /** Looks at what arrived. A copy that's different is worth nothing. */
    private fun verify(entry: Queued, size: Long) {
        val there = api.file(entry.ids[0])
        if (there != null && there.size == "$size" && there.md5Checksum == md5Of(entry.video)) return done(entry.video, entry.ids)
        if (there != null) api.delete(there.id)
        change(entry.video.id) { it.copy(ids = emptyList(), described = false, address = null) }
        for (id in entry.ids.drop(1)) api.delete(id)
        throw DriveError("The upload came out damaged.")
    }

    private fun done(video: NewVideo, ids: List<String>) {
        onDone(video.id, ids) {
            now = null
            change { all -> all.filterNot { it.video.id == video.id } }
        }
        release(video)
    }

    private fun <T> read(what: () -> T): T = try {
        what()
    } catch (_: FileNotFoundException) {
        throw Hopeless(GONE)
    } catch (_: SecurityException) {
        throw Hopeless(GONE)
    }

    private fun sizeOf(video: NewVideo): Long = read {
        val uri = video.uri.toUri()
        if (uri.scheme == "file") File(uri.path!!).also { if (!it.exists()) throw FileNotFoundException() }.length()
        else context.contentResolver.openFileDescriptor(uri, "r")?.use { it.statSize }?.takeIf { it >= 0 } ?: throw FileNotFoundException()
    }

    private fun open(video: NewVideo, at: Long): InputStream = read {
        val stream = context.contentResolver.openInputStream(video.uri.toUri()) ?: throw FileNotFoundException()
        var left = at
        while (left > 0) {
            val skipped = stream.skip(left)
            if (skipped <= 0) { stream.close(); throw FileNotFoundException() }
            left -= skipped
        }
        stream
    }

    private fun md5Of(video: NewVideo): String {
        val md5 = MessageDigest.getInstance("MD5")
        val buffer = ByteArray(128 * 1024)
        open(video, 0).use {
            while (true) {
                val got = it.read(buffer)
                if (got == -1) break
                md5.update(buffer, 0, got)
            }
        }
        return md5.hex()
    }

    /** Null if there's none, which is no reason not to upload the video. */
    private fun pictureOf(video: NewVideo): ByteArray? = try {
        val given = video.picture?.let { context.contentResolver.openInputStream(it.toUri())?.use(InputStream::readBytes) }
        given ?: frameOf(context, video.uri.toUri(), video.durationSecs)?.let { picture ->
            ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.JPEG, 85, it) }.toByteArray().also { picture.recycle() }
        }
    } catch (_: IOException) {
        null
    } catch (_: SecurityException) {
        null
    }

    /** Android only keeps so many of these permissions. */
    private fun release(video: NewVideo) {
        val uri = video.uri.toUri()
        if (uri.scheme != "content" || queue.any { it.video.uri == video.uri }) return
        try {
            context.contentResolver.releasePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: SecurityException) {
        }
    }

    private companion object {
        const val GONE = "This video isn't on this phone anymore, or Metal TV can't open it."
    }
}

/** A picture from early in the video, at most 640 by 360. Null if Android can't read it. */
fun frameOf(context: Context, uri: Uri, durationSecs: Double): Bitmap? {
    val reader = MediaMetadataRetriever()
    return try {
        reader.setDataSource(context, uri)
        val at = (minOf(durationSecs * 0.1, 2.0) * 1_000_000).toLong()
        if (android.os.Build.VERSION.SDK_INT >= 27) reader.getScaledFrameAtTime(at, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, 640, 360)
        else reader.getFrameAtTime(at, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)
    } catch (_: RuntimeException) {
        null // Android's own way to say that it can't.
    } finally {
        reader.release()
    }
}

/** Lets uploads go on after the app is closed, once there's the right connection. */
class UploadJob : JobService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var running: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        running = scope.launch {
            val left = (application as App).drive.finishUploads()
            jobFinished(params, left)
        }
        return true
    }

    /** Android wants it to stop, such as when Wi-Fi is gone. What was sent is kept. */
    override fun onStopJob(params: JobParameters): Boolean {
        running?.cancel()
        return true
    }

    override fun onDestroy() = scope.cancel()

    companion object {
        private const val ID = 1

        /** Doesn't touch one that's there already: that would stop it halfway. */
        fun plan(context: Context, needed: Boolean, wifiOnly: Boolean) {
            val jobs = context.getSystemService(JobScheduler::class.java)
            val network = if (wifiOnly) JobInfo.NETWORK_TYPE_UNMETERED else JobInfo.NETWORK_TYPE_ANY
            val old = jobs.getPendingJob(ID)
            @Suppress("DEPRECATION") // What replaces it says less about metered networks.
            if (needed && old?.networkType != network) jobs.schedule(
                JobInfo.Builder(ID, ComponentName(context, UploadJob::class.java))
                    .setRequiredNetworkType(network).setPersisted(true).build(),
            )
            if (!needed && old != null) jobs.cancel(ID)
        }
    }
}
