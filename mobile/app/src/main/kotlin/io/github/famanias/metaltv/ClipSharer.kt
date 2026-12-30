package io.github.famanias.metaltv

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.net.URL
import java.time.Instant
import java.util.concurrent.ConcurrentHashMap

/** Under `no_backup/drive`, for videos made to be shared. */
const val SHARED = "shared"

/** By [ShareTo], in the order to try them: TikTok has another app in some countries. */
private val APPS = mapOf(
    ShareTo.TikTok to listOf("com.zhiliaoapp.musically", "com.ss.android.ugc.trill"),
    ShareTo.YouTube to listOf("com.google.android.youtube"),
)

/** What a finished video is made of. */
sealed interface ShareWhat {
    val title: String

    /** The same for the same thing to share. */
    val key: String

    /** A clip as it's saved, with its edit. */
    data class Saved(val clip: Clip) : ShareWhat {
        override val title get() = clip.heading
        override val key get() = clip.id
    }

    /** What the editor made of one or more clips. */
    data class NewVideo(val name: String, val project: Project, override val title: String) : ShareWhat {
        override val key get() = "$name ${project.hashCode()}"
    }
}

/** Makes the video and sends it on. [context] is the application's. */
class ClipSharer(
    private val context: Context,
    private val store: ClipStore,
    private val what: ShareWhat,
    private val scope: CoroutineScope,
    /** Opens another app, or gives false if the user isn't here to see it. */
    var open: (Intent) -> Boolean,
    private val make: suspend (Movie, Quality, File, Long?, (Float) -> Unit) -> Unit =
        { movie, quality, to, most, onProgress -> makeVideo(context, movie, quality, to, most, onProgress) },
    private val post: (URL, File, String, (Float) -> Unit) -> Unit = { to, video, title, onProgress -> postToDiscord(to, video, title, onProgress = onProgress) },
) {
    private val clip = (what as? ShareWhat.Saved)?.clip
    private var shown by mutableStateOf(ShareState(qualities = listOf(Quality(), Quality(1080, 60), Quality(720)), available = ShareTo.entries.filterTo(mutableSetOf(), ::can)))
    var state: ShareState
        get() = shown
        private set(new) {
            shown = new
            onState(new)
        }

    /** Hears of every change. */
    var onState: (ShareState) -> Unit = {}
    private var job: Job? = null
    private val folder = File(context.noBackupFilesDir, "drive")
    private val webhook = File(folder, "webhook")

    private fun can(to: ShareTo) = when (to) {
        ShareTo.Link -> clip != null
        ShareTo.Library -> clip == null
        else -> to !in APPS || appFor(to) != null
    }

    init {
        if (clip != null) scope.launch {
            try {
                if (store.shareLink(clip) != null) state = state.copy(linkOn = true)
            } catch (_: IOException) {
                // Asked again when it's needed.
            }
        }
    }

    fun choose(quality: Quality) { state = state.copy(quality = quality, message = null, problem = null) }

    /** Also closes the question for the webhook's address. */
    fun cancel() {
        job?.cancel()
        state = state.copy(work = null, asksWebhook = false, problem = null)
    }

    fun share(to: ShareTo) {
        if (to == ShareTo.Discord && !webhook.exists()) {
            state = state.copy(asksWebhook = true, message = null, problem = null)
            return
        }
        work {
            when (to) {
                ShareTo.Phone -> {
                    val video = finished()
                    state = state.copy(work = Work("Saving"))
                    withContext(Dispatchers.IO) { saveToGallery(context, video, fileName(what.title)) }
                    "Saved to your gallery."
                }
                ShareTo.Library -> {
                    val video = finished()
                    val facts = withContext(Dispatchers.IO) { videoFacts(context, Uri.fromFile(video)) } ?: throw CannotMake("The video couldn't be made. Try again.")
                    // Its name goes along as the ID, so that adding the same one again does nothing.
                    store.upload(newVideo(video, facts))
                    if (store.state.value.wifiOnly) "It uploads over Wi-Fi, then downloads to your PC." else "It uploads now, then downloads to your PC."
                }
                ShareTo.TikTok, ShareTo.YouTube, ShareTo.MoreApps -> {
                    val video = finished()
                    val send = sendIntent(context, video, fileName(what.title))
                    try {
                        val opened = open(if (to in APPS) send.setPackage(appFor(to)) else Intent.createChooser(send, null))
                        if (opened) null else "Your video is ready. Choose where it goes again."
                    } catch (_: ActivityNotFoundException) {
                        throw CannotMake("That app can't take videos from Metal TV.")
                    }
                }
                ShareTo.Discord -> {
                    val address = withContext(Dispatchers.IO) { webhookOf(webhook.readText()) } ?: throw DiscordError(NOT_A_WEBHOOK, badAddress = true)
                    val video = finished(DISCORD_MAX_BYTES)
                    state = state.copy(work = Work("Uploading", 0f))
                    val job = currentCoroutineContext()
                    withContext(Dispatchers.IO) {
                        post(address, video, what.title) {
                            job.ensureActive()
                            progress("Uploading", it)
                        }
                    }
                    "Posted to Discord."
                }
                ShareTo.Link -> {
                    val clip = clip!!
                    val movie = plan()
                    val about = about(movie)
                    val link = store.shareLink(clip)?.takeIf { it.about == about } ?: run {
                        val video = finished()
                        state = state.copy(work = Work("Uploading", 0f))
                        store.makeShareLink(clip, video, video.name.removeSuffix(".mp4")) { progress("Uploading", it) }
                    }
                    state = state.copy(linkOn = true)
                    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Link", link.address))
                    "Link copied. Google may need a few minutes before it plays, and can show your name with it."
                }
            }
        }
    }

    fun setWebhook(address: String) {
        if (webhookOf(address) == null) {
            state = state.copy(problem = NOT_A_WEBHOOK)
            return
        }
        try {
            folder.mkdirs()
            webhook.writeText(address.trim())
        } catch (_: IOException) {
            state = state.copy(problem = "The address couldn't be saved. This phone may be full.")
            return
        }
        state = state.copy(asksWebhook = false, problem = null)
        share(ShareTo.Discord)
    }

    fun turnOffLink() = work {
        state = state.copy(work = Work("Turning off the link"))
        store.removeShareLink(clip!!)
        state = state.copy(linkOn = false)
        "The link is off."
    }

    /** One thing at a time. [what] gives what to say in the end. */
    private fun work(what: suspend () -> String?) {
        if (job?.isActive == true) return
        state = state.copy(work = Work("Getting ready"), message = null, problem = null)
        job = scope.launch {
            try {
                val said = what()
                state = state.copy(work = null, message = said)
            } catch (e: CancellationException) {
                throw e
            } catch (e: DiscordError) {
                if (e.badAddress) webhook.delete()
                state = state.copy(work = null, problem = e.message, asksWebhook = e.badAddress)
            } catch (e: CannotMake) {
                state = state.copy(work = null, problem = e.message)
            } catch (e: IOException) {
                // Drive's own errors are sentences already.
                state = state.copy(work = null, problem = if (e is DriveError || e is SignedOut) e.message else "It didn't work. Check your connection and this phone's free space, then try again.")
            }
        }
    }

    private fun progress(what: String, fraction: Float) {
        // It can come from another thread, a moment after it was canceled.
        scope.launch(Dispatchers.Main) { if (job?.isActive == true && state.work?.what == what) state = state.copy(work = Work(what, fraction)) }
    }

    /**
     * The clip as Drive has it right now, with every video it needs on this phone. The last thing
     * before it returns is always a fresh answer, as in [prepareShare]. Its videos are [Clip.videoId]s.
     */
    private suspend fun plan(): Movie {
        while (true) {
            val (sources, movie) = when (what) {
                is ShareWhat.Saved -> {
                    val now = store.latest(what.clip)
                    val all = store.state.value.clips
                    val sources = clipsIn(now, all).map { if (it.id == now.id) now else store.latest(it) }
                    sources to movieOf(now, all.map { old -> sources.find { it.id == old.id } ?: old }) { it.videoId }
                }
                is ShareWhat.NewVideo -> {
                    val sources = what.project.parts.map { it.clip }.distinct().map { id ->
                        store.latest(store.state.value.clips.find { it.id == id } ?: throw CannotMake("One of these clips isn't on Google Drive anymore."))
                    }
                    sources to what.project.movie(sources) { it.videoId }
                }
            }
            val missing = sources.find { store.video(it) == null } ?: return movie
            download(missing)
        }
    }

    /** With the files instead of the IDs. */
    private fun onPhone(movie: Movie) = movie.copy(
        pieces = movie.pieces.map { piece ->
            val video = store.state.value.clips.find { it.videoId == piece.video }?.let(store::video) ?: throw CannotMake("The video isn't on this phone. Try again.")
            piece.copy(video = Uri.fromFile(video).toString())
        },
    )

    private suspend fun download(from: Clip) = store.fetch(from) { state = state.copy(work = Work("Downloading", it)) }

    private fun newVideo(video: File, facts: VideoFacts): NewVideo {
        val clips = (what as ShareWhat.NewVideo).project.parts.mapNotNull { part -> store.state.value.clips.find { it.id == part.clip } }
        return NewVideo(
            "${Uri.fromFile(video)}", what.title, clips.map { it.game }.distinct().singleOrNull().orEmpty(),
            createdAt = "${Instant.now()}", durationSecs = facts.durationMs / 1000.0, width = facts.width, height = facts.height, fps = facts.fps ?: state.quality.fps,
            tracks = if (facts.sounds > 0) listOf(Track("mix", 0)) else emptyList(), kind = Kind.Export, id = video.nameWithoutExtension,
        )
    }

    /** The finished video, made now or a moment ago for another app. */
    private suspend fun finished(maxBytes: Long? = null): File {
        while (true) {
            val movie = plan()
            val made = File(File(folder, SHARED), about(movie) + (maxBytes?.let { "-small" } ?: "") + ".mp4")
            if (!made.exists()) {
                withContext(Dispatchers.IO) {
                    // One that's still uploading is needed until that's over. Others may be making one too.
                    val needed = store.state.value.uploads.map { it.id }.toSet()
                    made.parentFile!!.run {
                        mkdirs()
                        listFiles().orEmpty().filter { it.name.substringBefore('.') !in needed && it.path !in making }.forEach { it.delete() }
                    }
                }
                state = state.copy(work = Work("Making the video", 0f))
                val unfinished = File(made.path + ".part")
                making += unfinished.path
                try {
                    make(onPhone(movie), state.quality, unfinished, maxBytes) { progress("Making the video", it) }
                } finally {
                    making -= unfinished.path
                }
                if (!unfinished.renameTo(made)) throw CannotMake("The video couldn't be saved. This phone may be full.")
                // Something may have been hidden on the PC while it was made.
                if (plan() != movie) continue
            }
            return made
        }
    }

    /** The same for the same pieces of the same clip with the same things left out. */
    private fun about(movie: Movie) = md5("$movie ${state.quality}".encodeToByteArray())

    private fun appFor(to: ShareTo): String? = APPS.getValue(to).find {
        val send = Intent(Intent.ACTION_SEND).setType("video/mp4").setPackage(it)
        context.packageManager.resolveActivity(send, 0) != null
    }
}

/** Unfinished videos. */
private val making = ConcurrentHashMap.newKeySet<String>()

private fun fileName(title: String) = title.replace(Regex("""[<>:"/\\|?*\p{Cntrl}]"""), "_").trim().take(100).ifEmpty { "Clip" } + ".mp4"

/** The app that gets it can read this one video, and nothing else. */
private fun sendIntent(context: Context, video: File, name: String): Intent {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.share", video, name)
    return Intent(Intent.ACTION_SEND).setType("video/mp4").putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
}

/** Into Movies/Metal TV. Before Android 10, only with the permission to write there. */
private fun saveToGallery(context: Context, video: File, name: String) {
    if (Build.VERSION.SDK_INT < 29) {
        @Suppress("DEPRECATION") val folder = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MOVIES), "Metal TV")
        folder.mkdirs()
        val to = generateSequence(0) { it + 1 }.map { File(folder, if (it == 0) name else "${name.removeSuffix(".mp4")} ($it).mp4") }.first { !it.exists() }
        video.copyTo(to)
        MediaScannerConnection.scanFile(context, arrayOf(to.path), arrayOf("video/mp4"), null)
        return
    }
    val about = ContentValues().apply {
        put(MediaStore.Video.Media.DISPLAY_NAME, name)
        put(MediaStore.Video.Media.MIME_TYPE, "video/mp4")
        put(MediaStore.Video.Media.RELATIVE_PATH, "${Environment.DIRECTORY_MOVIES}/Metal TV")
        put(MediaStore.Video.Media.IS_PENDING, 1)
    }
    val gallery = context.contentResolver
    val entry = gallery.insert(MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), about) ?: throw IOException("No gallery")
    try {
        (gallery.openOutputStream(entry) ?: throw IOException("No gallery")).use { to -> video.inputStream().use { it.copyTo(to) } }
        gallery.update(entry, ContentValues().apply { put(MediaStore.Video.Media.IS_PENDING, 0) }, null, null)
    } catch (e: IOException) {
        gallery.delete(entry, null, null)
        throw e
    }
}

/**
 * The ones that are open, or still at work after the user left them. They belong to the app and not
 * to a screen, and [ExportService] keeps the app running.
 */
private object Sharers {
    private val scope = MainScope()
    private val all = HashMap<String, ClipSharer>()

    fun of(context: Context, store: ClipStore, what: ShareWhat): ClipSharer = all.getOrPut(what.key) {
        ClipSharer(context, store, what, scope, { false }).also { sharer ->
            sharer.onState = { ExportService.show(context, what.key, what.title, it, sharer::cancel) }
        }
    }

    fun left(key: String) { if (all[key]?.state?.work == null) all -= key }
}

@Composable
fun ShareRoute(store: ClipStore, what: ShareWhat, onClose: () -> Unit) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val sharer = remember(what.key) { Sharers.of(context.applicationContext, store, what) }
    DisposableEffect(sharer) {
        // Nothing pops up once the user is in another app: the video is made, so tapping again is quick.
        sharer.open = { intent -> lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED).also { if (it) context.startActivity(intent) } }
        onDispose {
            sharer.open = { false }
            Sharers.left(what.key)
        }
    }
    LifecycleStartEffect(sharer) {
        ExportService.watch(context, what.key, true)
        onStopOrDispose { ExportService.watch(context, what.key, false) }
    }
    // The video is made either way. Without permission there's only nothing to see of it outside the app.
    val askToNotify = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    val askToWrite = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { if (it) sharer.share(ShareTo.Phone) }
    ShareSheet(
        sharer.state, sharer::choose,
        { to ->
            fun has(permission: String) = context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
            if (to == ShareTo.Phone && Build.VERSION.SDK_INT < 29 && !has(Manifest.permission.WRITE_EXTERNAL_STORAGE)) askToWrite.launch(Manifest.permission.WRITE_EXTERNAL_STORAGE)
            else {
                sharer.share(to)
                if (Build.VERSION.SDK_INT >= 33 && !has(Manifest.permission.POST_NOTIFICATIONS)) askToNotify.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        },
        sharer::cancel, sharer::setWebhook, sharer::turnOffLink, onClose,
        if (what is ShareWhat.NewVideo) "Save video" else "Share clip",
    )
}
