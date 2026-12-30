package io.github.famanias.metaltv

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.core.content.edit
import androidx.core.net.toUri
import androidx.lifecycle.lifecycleScope
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DefaultDataSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.security.MessageDigest
import java.time.Instant
import java.util.concurrent.atomic.AtomicReference
import kotlin.coroutines.coroutineContext

/** What's on the phone when there's no internet: one account and its clips, newest first. */
@Serializable
private data class Kept(val account: String, val email: String, val used: Long, val limit: Long?, val clips: List<KeptClip> = emptyList()) {
    val space get() = DriveSpace(used, limit)
}

/** A clip, and which files on Drive it was read from. */
@Serializable
private data class KeptClip(
    val clip: Clip,
    val videoMd5: String,
    val detailsId: String? = null,
    /** Null if the details have to be fetched again. */
    val detailsMd5: String? = null,
    /** Of the preview that the details name, once it's here. The PC replaces its contents, so the ID isn't enough. */
    val pictureMd5: String? = null,
    /** Not on Drive anymore, but still downloaded. */
    val gone: Boolean = false,
) {
    val picture: String? get() = clip.details?.picture?.takeIf { pictureMd5 != null }?.let { "$it-$pictureMd5.jpg" }
    val needsPicture get() = clip.details?.picture != null && pictureMd5 == null
}

/** The files on Drive that belong to one clip. */
private class Found(val id: String, val video: RemoteFile, val details: RemoteFile?, val pictures: Map<String, String?>) {
    val clip = Clip(id, video.id, video.name, video.size!!.toLong(), video.createdTime)

    /** What needs no asking, because the details are the same as in [old]. Otherwise null. */
    fun known(old: KeptClip?): KeptClip? {
        val md5 = video.md5Checksum!!
        if (details == null) return KeptClip(clip.copy(noDetails = NoDetails.Missing), md5)
        val same = old?.clip?.details?.takeIf { old.detailsMd5 != null && old.detailsMd5 == details.md5Checksum } ?: return null
        return KeptClip(
            clip.copy(details = same), md5, details.id, old.detailsMd5,
            old.pictureMd5?.takeIf { it == pictures[same.picture] },
        )
    }

    companion object {
        /** IDs also name files on the phone. */
        val SAFE = Regex("[A-Za-z0-9_-]{1,100}")

        /** Newest first. A video without a size and an MD5 isn't complete. */
        fun join(files: List<RemoteFile>): List<Found> = files
            .filter { it.appProperties["by"] in setOf("pc", "phone") && !it.trashed && SAFE.matches(it.id) && SAFE.matches(it.appProperties["clip"].orEmpty()) }
            .groupBy { it.appProperties["clip"]!! }
            .mapNotNull { (id, all) ->
                val kinds = all.groupBy { it.appProperties["metal"] }
                val video = kinds["clip"].orEmpty()
                    .filter { (it.size?.toLongOrNull() ?: 0) > 0 && it.md5Checksum != null && runCatching { Instant.parse(it.createdTime) }.isSuccess }
                    .maxByOrNull { it.createdTime } ?: return@mapNotNull null
                Found(id, video, kinds["details"]?.maxByOrNull { it.modifiedTime }, kinds["picture"].orEmpty().associate { it.id to it.md5Checksum })
            }
            .sortedByDescending { it.video.createdTime }
    }
}

/** For when Drive has newer details that couldn't be fetched: they may hide something. */
private fun KeptClip.unsure() = copy(
    clip = clip.copy(
        details = clip.details?.copy(editUnreadable = true, picture = null),
        noDetails = clip.noDetails?.let { if (it == NoDetails.Missing) NoDetails.Unreadable else it },
    ),
    detailsMd5 = null, pictureMd5 = null, gone = false,
)

/** A refresh that isn't asked for by hand comes at least this long after the last one, in ms. */
private const val PAUSE = 30_000L

/** Stays free on the phone after a download. */
private const val SPARE = 100L * 1024 * 1024

/** The user's own Google Drive, and what's kept of it on this phone. [tokens] gives an access token for an address, other than the refused one. */
class DriveStore(
    private val context: Context,
    private val base: String = GOOGLE,
    private val tokens: (email: String, refused: String?) -> String = GoogleTokens(context),
) : ClipStore {
    override val state = MutableStateFlow(StoreState())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val folder = File(context.noBackupFilesDir, "drive")
    private val list = File(folder, "library.json")
    private val pictures = File(folder, "pictures")
    private val videos = File(folder, "videos")
    private val settings by lazy { context.getSharedPreferences("settings", Context.MODE_PRIVATE) }

    /** Null while signed out. Nothing that an earlier one still does can be seen. */
    @Volatile private var session: Session? = null
    private var signingIn: Job? = null
    @Volatile private var cleaning: Job? = null

    private val loading = scope.launch {
        // What was made to share is only needed until the other app has read it.
        File(folder, SHARED).listFiles().orEmpty().filter { System.currentTimeMillis() - it.lastModified() > 24 * 3600_000L }.forEach { it.delete() }
        val wifiOnly = settings.getBoolean("wifiOnly", true)
        val kept = try {
            metalJson.decodeFromString<Kept>(list.readText()).let { all -> all.copy(clips = all.clips.sortedByDescending { it.clip.createdAt }) }
        } catch (_: IOException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        } catch (_: java.time.DateTimeException) {
            null
        }
        if (kept == null) {
            // Also after a crash while disconnecting.
            folder.deleteRecursively()
            state.value = StoreState(Account.None(), wifiOnly = wifiOnly)
        } else {
            begin(kept, refreshing = false, wifiOnly)
            session?.tidy()
            session?.uploadNow()
        }
    }

    private fun begin(kept: Kept, refreshing: Boolean, wifiOnly: Boolean) {
        val there = pictures.list().orEmpty().toSet()
        val new = Session(kept.copy(clips = kept.clips.map { if (it.picture in there) it else it.copy(pictureMd5 = null) }))
        val downloads = kept.clips.filter { videoFile(it.clip.videoId).length() == it.clip.sizeBytes }
            .associate { it.clip.id to Download.Done(it.clip.sizeBytes) }
        session = new
        state.update {
            if (session !== new) it // disconnected meanwhile
            else StoreState(Account.Connected(kept.email), kept.clips.map { it.clip }, refreshing, null, kept.space, downloads, wifiOnly, it.pictures + 1, uploads = new.uploads.shown)
        }
    }

    private fun videoFile(id: String) = File(videos, "$id.mp4")
    private fun partFile(id: String) = File(videos, "$id.part")

    override fun connect(activity: ComponentActivity) {
        if (signingIn?.isActive == true) return
        if (session == null) state.update { it.copy(account = Account.Connecting) }
        // If the screen is closed meanwhile, that's the same as going back.
        signingIn = activity.lifecycleScope.launch {
            var why: String? = null
            try {
                askGoogle(activity)?.let { signIn(it) }
            } catch (e: IOException) {
                why = sentence(e)
            } finally {
                state.update {
                    if (it.account is Account.Connecting) it.copy(account = Account.None(why))
                    else if (it.account is Account.Expired && why != null) it.copy(problem = why)
                    else it
                }
            }
        }
    }

    /** With a token of the account that the user chose. */
    internal suspend fun signIn(token: String) = withContext(Dispatchers.IO) {
        loading.join()
        val about = DriveApi(base) { refused -> if (refused == null) token else throw SignedOut() }.about()
        withContext(NonCancellable) {
            cleaning?.join()
            val old = session
            old?.scope?.coroutineContext?.job?.cancelAndJoin()
            synchronized(this@DriveStore) {
                if (session !== old) return@withContext // disconnected meanwhile
                val clips = old?.kept?.takeIf { it.account == about.id }?.clips
                if (clips == null) {
                    session = null
                    forget()
                }
                val kept = Kept(about.id, about.email, about.space.used, about.space.limit, clips.orEmpty())
                save(kept)
                begin(kept, refreshing = true, state.value.wifiOnly)
            }
            session?.run { scope.launch { refresh(byHand = true) } }
        }
    }

    override fun disconnect() {
        val old = session
        session = null
        state.update { StoreState(Account.None(), wifiOnly = it.wifiOnly, pictures = it.pictures + 1) }
        cleaning = scope.launch {
            // First what brings the account back after a restart, then what may take a moment.
            synchronized(this@DriveStore) { list.delete() }
            old?.scope?.coroutineContext?.job?.cancelAndJoin()
            synchronized(this@DriveStore) { forget() }
        }
    }

    private fun forget() {
        list.delete()
        folder.deleteRecursively()
    }

    /** A full phone must not stop the app: the list is on Drive too. */
    private fun save(kept: Kept) = try {
        list.writeWhole(metalJson.encodeToString(kept).encodeToByteArray())
    } catch (_: IOException) {
    }

    /** All or nothing, also if the app is stopped halfway. */
    private fun File.writeWhole(bytes: ByteArray) {
        parentFile!!.mkdirs()
        val new = File(path + ".new")
        FileOutputStream(new).use { it.write(bytes); it.fd.sync() }
        Files.move(new.toPath(), toPath(), ATOMIC_MOVE, REPLACE_EXISTING)
    }

    override fun refresh(byHand: Boolean) {
        scope.launch {
            loading.join()
            session?.uploadNow()
            session?.refresh(byHand)
        }
    }

    override fun setWifiOnly(on: Boolean) {
        state.update { it.copy(wifiOnly = on) }
        settings.edit { putBoolean("wifiOnly", on) }
        session?.uploadNow()
    }

    override fun download(clip: Clip) { session?.download(clip) }
    override fun cancelDownload(clip: Clip) = removeDownload(clip)
    override fun removeDownload(clip: Clip) { session?.remove(clip) }
    override fun removeAllDownloads() { session?.run { kept.clips.forEach { remove(it.clip) } } }

    override fun picture(clip: Clip): File? = session?.shown?.get(clip.details?.picture)

    override fun video(clip: Clip): File? =
        if (state.value.downloads[clip.id] is Download.Done) videoFile(clip.videoId) else null

    override fun videoUri(clip: Clip): Uri =
        video(clip)?.let(Uri::fromFile) ?: mediaAddress(base, clip.videoId).toUri()

    @get:UnstableApi
    override val playerSource: DataSource.Factory
        get() = DefaultDataSource.Factory(context, DataSource.Factory { DriveSource { session?.api ?: throw SignedOut() } })

    override suspend fun latest(clip: Clip): Clip = withContext(Dispatchers.IO) {
        try {
            (session ?: throw SignedOut()).latest(clip)
        } catch (e: IOException) {
            throw DriveError(sentence(e))
        }
    }

    // Not built yet, so Feature.Manage isn't ready.
    override fun edit(clip: Clip, title: String, tags: List<String>, note: String, favorite: Boolean) {}
    override fun setFavorite(clips: List<Clip>, on: Boolean) {}
    override fun addToAlbum(clips: List<Clip>, album: String) {}
    override fun removeFromAlbum(clips: List<Clip>, album: String) {}
    override fun renameAlbum(from: String, to: String) {}
    override fun delete(clips: List<Clip>, alsoFromPc: Boolean) {}
    override fun addBookmark(clip: Clip, atMs: Long, label: String) {}
    override fun renameBookmark(clip: Clip, atMs: Long, label: String) {}
    override fun removeBookmark(clip: Clip, atMs: Long) {}

    private enum class Net { None, OnlyMetered, Good }

    private fun net(): Net {
        val network = context.getSystemService(ConnectivityManager::class.java)
        val can = network.getNetworkCapabilities(network.activeNetwork) ?: return Net.None
        return if (state.value.wifiOnly && !can.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)) Net.OnlyMetered else Net.Good
    }

    /** @throws DriveError if a download has to wait for a better connection. */
    private fun checkNetwork() = when (net()) {
        Net.None -> throw DriveError("There's no internet connection.")
        Net.OnlyMetered -> throw DriveError("Downloads wait for Wi-Fi. Connect to it, or turn off \"Download only on Wi-Fi\" in Settings.")
        Net.Good -> {}
    }

    override fun upload(video: NewVideo) { session?.upload(video) }
    override fun cancelUpload(id: String) { session?.cancelUpload(id) }
    override fun retryUpload(id: String) { session?.run { scope.launch { uploads.retry(id); uploadNow() } } }

    private suspend fun <T> links(what: (DriveApi) -> T): T = withContext(Dispatchers.IO) {
        try {
            what((session ?: throw SignedOut()).api)
        } catch (e: IOException) {
            throw DriveError(sentence(e))
        }
    }

    private fun RemoteFile.link() = ShareLink("https://drive.google.com/file/d/$id/view", appProperties["about"].orEmpty())

    /** Without `open`, the upload or the permission for it was cut off. */
    override suspend fun shareLink(clip: Clip): ShareLink? =
        links { api -> api.links(clip.id).firstOrNull { it.appProperties["open"] == "yes" }?.link() }

    override suspend fun makeShareLink(clip: Clip, video: File, about: String, onProgress: (Float) -> Unit): ShareLink {
        val job = currentCoroutineContext()
        return links { api ->
            if (net() == Net.OnlyMetered) throw DriveError("Uploads wait for Wi-Fi. Connect to it, or turn off \"Download only on Wi-Fi\" in Settings.")
            val old = api.links(clip.id)
            val size = video.length()
            val id = api.newIds(1)[0]
            val name = clip.heading.replace(Regex("""[<>:"/\\|?*\p{Cntrl}]"""), "_").take(100) + ".mp4"
            val marks = mapOf("metal" to "link", "by" to "link", "link" to clip.id, "about" to about)
            try {
                val address = api.startUpload(NewFile(id, name, "video/mp4", marks, api.folder()), size)
                api.upload(address, size, { at -> FileInputStream(video).also { it.channel.position(at) } }) {
                    job.ensureActive()
                    onProgress(it.toFloat() / size)
                }
                try {
                    api.openToAll(id)
                } catch (e: DriveError) {
                    // Some schools and companies turn it off.
                    throw if (e.status == 403) DriveError("This Google account isn't allowed to share a link with everyone.") else e
                }
                api.setProperties(id, mapOf("open" to "yes"))
            } catch (e: Throwable) {
                try { api.delete(id) } catch (_: IOException) {} // The next link of this clip deletes it.
                throw e
            }
            old.forEach { api.delete(it.id) }
            ShareLink("https://drive.google.com/file/d/$id/view", about)
        }
    }

    override suspend fun removeShareLink(clip: Clip) = links { api -> api.links(clip.id).forEach { api.delete(it.id) } }

    /** For the time that the app is closed. True if something is left that has to wait. */
    suspend fun finishUploads(): Boolean {
        loading.join()
        return session?.uploads?.run() ?: false
    }

    /** One account, from signing in to signing out. */
    private inner class Session(@Volatile var kept: Kept) {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        val api = DriveApi(base, onSignedOut = { show { it.copy(account = Account.Expired(kept.email), problem = null) } }) { refused ->
            tokens(kept.email, refused)
        }

        /** The previews that may be shown, by their ID. */
        @Volatile var shown = previews()
        private fun previews() = kept.clips.mapNotNull { k -> k.picture?.let { k.clip.details!!.picture!! to File(pictures, it) } }.toMap()

        private val refreshing = Mutex()
        private var asked: Long? = null
        private val few = Dispatchers.IO.limitedParallelism(4)
        private val jobs = HashMap<String, Job>()
        private val turn = Mutex()

        val uploads: Uploads = Uploads(
            context, File(folder, "uploads.json"), api,
            waitFor = {
                when (net()) {
                    Net.None -> "Waiting for internet"
                    Net.OnlyMetered -> "Waiting for Wi-Fi"
                    Net.Good -> null
                }
            },
            write = { file, bytes -> synchronized(this@DriveStore) { if (session === this) file.writeWhole(bytes) } },
            onChange = ::showUploads,
            onDone = ::uploaded,
        )

        private fun showUploads() = show { it.copy(uploads = uploads.shown) }

        fun upload(video: NewVideo) {
            scope.launch {
                if (kept.clips.any { it.clip.id == video.id }) return@launch
                uploads.add(video)
                uploadNow()
            }
        }

        fun cancelUpload(id: String) {
            scope.launch {
                // Without a video, the PC takes no notice of any that stay.
                for (file in uploads.cancel(id)) try { api.delete(file) } catch (_: IOException) { }
            }
        }

        /** Also leaves it to Android to go on when the app is closed. */
        fun uploadNow() {
            UploadJob.plan(context, uploads.left, state.value.wifiOnly)
            if (uploads.left) scope.launch { uploads.run() }
        }

        private fun uploaded(id: String, ids: List<String>, remove: () -> Unit) {
            // A search can miss a file for a moment.
            val files = api.list(id).toMutableList()
            for (file in ids) if (files.none { it.id == file }) api.file(file)?.let(files::add)
            val found = Found.join(files).find { it.id == id } ?: throw DriveError("The upload can't be found on Google Drive yet.")
            val new = withPicture(if (found.details == null) found.known(null)!! else read(found))
            commit { now -> now.copy(clips = now.clips.filter { it.clip.id != id } + new) }
            remove()
        }

        private fun show(change: (StoreState) -> StoreState) = state.update { if (session === this) change(it) else it }

        /** The only place that changes what's kept. What may not be shown anymore goes first. */
        private fun commit(change: (Kept) -> Kept): Unit = synchronized(this@DriveStore) {
            if (session !== this) return
            val old = kept
            kept = change(old).let { new -> new.copy(clips = new.clips.sortedByDescending { it.clip.createdAt }) }
            if (kept == old) return
            val before = shown
            shown = previews()
            (before.values - shown.values.toSet()).forEach { it.delete() }
            val videos = kept.clips.associate { it.clip.id to it.clip.videoId }
            val changed = old.clips.map { it.clip }.filter { videos[it.id] != it.videoId }.map { it.id }.toSet()
            synchronized(jobs) { changed.forEach { jobs[it]?.cancel() } }
            show {
                it.copy(
                    clips = kept.clips.map { k -> k.clip }, space = kept.space, downloads = it.downloads - changed,
                    pictures = it.pictures + if (shown == before) 0 else 1,
                )
            }
            save(kept)
        }

        /** Deletes files that no clip needs. */
        fun tidy(): Unit = synchronized(this@DriveStore) {
            if (session !== this) return
            val needed = kept.clips.flatMap { listOf(videoFile(it.clip.videoId), partFile(it.clip.videoId)) } + shown.values
            val there = listOf(videos, pictures).flatMap { it.listFiles().orEmpty().toList() }
            (there.toSet() - needed.toSet()).forEach { it.delete() }
        }

        suspend fun refresh(byHand: Boolean) {
            if (!refreshing.tryLock()) return
            try {
                if (!byHand && asked?.let { SystemClock.elapsedRealtime() - it < PAUSE } == true) return
                show { it.copy(refreshing = true) }
                val problem = try {
                    load()
                    asked = SystemClock.elapsedRealtime()
                    null
                } catch (e: IOException) {
                    asked = null
                    // The account says it already.
                    if (e is SignedOut) null else sentence(e)
                }
                show { it.copy(refreshing = false, problem = problem) }
            } finally {
                refreshing.unlock()
            }
        }

        private suspend fun load() = coroutineScope {
            val before = kept.clips.associateBy { it.clip.id }
            val asking = async(few) { api.about() }
            val found = Found.join(api.list())
            val about = asking.await()
            if (about.id != kept.account) throw DriveError("Google answered for another account. Disconnect in Settings, then connect again.")

            val ready = found.associate { it.id to it.known(before[it.id]) }
            // New details are fetched below. Until then the old ones stay.
            fun placed(id: String) = ready[id] ?: before[id]
            commit { now ->
                // `latest` can be quicker, and it asked later.
                val quicker = now.clips.filter { it != before[it.clip.id] }.associateBy { it.clip.id }
                val downloads = state.value.downloads
                // The download may be the only copy left, so it stays until the user removes it.
                val gone = now.clips.filter { it.clip.id !in ready && (downloads[it.clip.id] ?: Download.Failed("")) !is Download.Failed }
                now.copy(
                    email = about.email, used = about.space.used, limit = about.space.limit,
                    clips = found.mapNotNull { quicker[it.id] ?: placed(it.id) } + gone.map { it.copy(gone = true) } +
                        // Uploaded from here since the list was asked for.
                        quicker.values.filter { it.clip.id !in ready && it.clip.id !in before },
                )
            }
            show { it.copy(account = Account.Connected(about.email)) }
            tidy()

            val trouble = AtomicReference<IOException>()
            for (some in found.filter { ready[it.id]?.needsPicture ?: true }.chunked(12)) {
                val done = some.map { async(few) { fetch(it, ready[it.id], before[it.id], trouble) } }.awaitAll().filterNotNull()
                commit { now ->
                    val current = now.clips.associateBy { it.clip.id }
                    val new = done.filter { current[it.clip.id] == placed(it.clip.id) }
                    val ids = new.map { it.clip.id }.toSet()
                    now.copy(clips = now.clips.filter { it.clip.id !in ids } + new)
                }
            }
            trouble.get()?.let { throw it }
        }

        /** Null if there's nothing safe to say about the clip yet. */
        private fun fetch(found: Found, known: KeptClip?, old: KeptClip?, trouble: AtomicReference<IOException>): KeptClip? {
            var entry = known
            return try {
                // Without internet, the other few hundred needn't be tried.
                trouble.get()?.let { if (it !is DriveError) throw it }
                entry = entry ?: read(found)
                withPicture(entry)
            } catch (e: IOException) {
                if (e is DriveError) trouble.compareAndSet(null, e) else trouble.set(e)
                entry ?: old?.unsure()
            }
        }

        private fun read(found: Found): KeptClip {
            val json = api.read(found.details!!.id)
            val (details, problem) = readDetails(json.decodeToString())
            val safe = details?.copy(picture = details.picture?.takeIf(Found.SAFE::matches))
            return KeptClip(found.clip.copy(details = safe, noDetails = problem), found.video.md5Checksum!!, found.details.id, md5(json))
        }

        private fun withPicture(entry: KeptClip): KeptClip {
            if (!entry.needsPicture) return entry
            val bytes = try {
                api.read(entry.clip.details!!.picture!!)
            } catch (e: DriveError) {
                if (e.status == 404) return entry else throw e
            }
            val new = entry.copy(pictureMd5 = md5(bytes))
            try {
                File(pictures, new.picture!!).writeWhole(bytes)
            } catch (_: IOException) {
                return entry
            }
            return new
        }

        fun latest(clip: Clip): Clip {
            val old = kept.clips.find { it.clip.id == clip.id }
            // A search can miss a file for a moment.
            val files = api.list(clip.id).toMutableList()
            for (id in setOfNotNull(clip.videoId, old?.detailsId)) if (files.none { it.id == id }) api.file(id)?.let(files::add)
            val found = Found.join(files).find { it.id == clip.id } ?: throw DriveError("This clip isn't on Google Drive anymore.")
            var new = if (found.details == null) found.known(null)!! else read(found)
            if (new.detailsMd5 != null && new.detailsMd5 == old?.detailsMd5) new = new.copy(pictureMd5 = old.pictureMd5)
            fun replace(new: KeptClip, only: KeptClip? = null) = commit { now ->
                now.copy(clips = now.clips.map { if (it.clip.id == clip.id && (only == null || it == only)) new else it })
            }
            replace(new)
            if (new.needsPicture) scope.launch {
                refreshing.withLock { try { replace(withPicture(new), only = new) } catch (_: IOException) { } }
            }
            return new.clip
        }

        fun download(clip: Clip): Unit = synchronized(jobs) {
            val entry = kept.clips.find { it.clip.id == clip.id } ?: return
            val now = state.value.downloads[clip.id]
            if (now is Download.Running || now is Download.Done) return
            show { it.copy(downloads = it.downloads + (clip.id to Download.Running(0f))) }
            val last = jobs[clip.id]
            jobs[clip.id] = scope.launch {
                last?.join()
                val end = try {
                    turn.withLock { fetchVideo(entry) }
                    Download.Done(entry.clip.sizeBytes)
                } catch (e: IOException) {
                    // Losing Wi-Fi breaks the connection too, and then that's the thing to say.
                    Download.Failed(sentence(try { checkNetwork(); e } catch (network: DriveError) { network }))
                }
                report(clip.id, end)
            }
        }

        /** Says nothing anymore once it's canceled. */
        private suspend fun report(id: String, how: Download) {
            val job = coroutineContext.job
            show { if (job.isActive) it.copy(downloads = it.downloads + (id to how)) else it }
        }

        /** Also stops it, if it's still on its way. */
        fun remove(clip: Clip): Unit = synchronized(jobs) {
            val last = jobs[clip.id]
            last?.cancel()
            show { it.copy(downloads = it.downloads - clip.id) }
            jobs[clip.id] = scope.launch {
                last?.join()
                videoFile(clip.videoId).delete()
                partFile(clip.videoId).delete()
                commit { now -> now.copy(clips = now.clips.filter { !(it.gone && it.clip.id == clip.id) }) }
            }
        }

        private suspend fun fetchVideo(entry: KeptClip) {
            val (id, size) = entry.clip.videoId to entry.clip.sizeBytes
            val part = partFile(id)
            videos.mkdirs()
            checkNetwork()
            val md5 = MessageDigest.getInstance("MD5")
            val buffer = ByteArray(128 * 1024)
            if (part.length() > size) part.delete()
            var at = part.length()
            if (at > 0) part.inputStream().use {
                while (true) {
                    val got = it.read(buffer)
                    if (got == -1) break
                    md5.update(buffer, 0, got)
                    coroutineContext.ensureActive()
                }
            }
            if (videos.usableSpace < size - at + SPARE) {
                throw DriveError("There isn't enough room on this phone. This clip needs ${formatBytes(size - at + SPARE)}.")
            }
            if (at < size) {
                val reply = api.open(api.media(id), at)
                try {
                    checkNetwork()
                    if (at > 0 && reply.responseCode != 206) {
                        at = 0
                        md5.reset()
                    }
                    report(entry.clip.id, Download.Running(at.toFloat() / size))
                    var said = SystemClock.elapsedRealtime()
                    val from = reply.inputStream
                    FileOutputStream(part, at > 0).use { to ->
                        while (at <= size) {
                            val got = from.read(buffer)
                            if (got == -1) break
                            coroutineContext.ensureActive()
                            try {
                                to.write(buffer, 0, got)
                            } catch (_: IOException) {
                                throw DriveError("This phone couldn't save the clip. Check that there's enough room.")
                            }
                            md5.update(buffer, 0, got)
                            at += got
                            if (SystemClock.elapsedRealtime() - said >= 500) {
                                checkNetwork()
                                report(entry.clip.id, Download.Running((at.toFloat() / size).coerceAtMost(1f)))
                                said = SystemClock.elapsedRealtime()
                            }
                        }
                        to.fd.sync()
                    }
                } finally {
                    reply.disconnect()
                }
            }
            if (at < size) throw IOException()
            if (at > size || md5.hex() != entry.videoMd5.lowercase()) {
                part.delete()
                throw DriveError("The download came out damaged. Try again.")
            }
            Files.move(part.toPath(), videoFile(id).toPath(), ATOMIC_MOVE, REPLACE_EXISTING)
        }
    }
}
