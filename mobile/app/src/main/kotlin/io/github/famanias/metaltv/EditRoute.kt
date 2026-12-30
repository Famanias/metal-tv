package io.github.famanias.metaltv

import android.content.Context
import android.net.Uri
import android.view.TextureView
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json

/** All that the editor needs, on this phone. */
class Gathered(val project: Project, val clips: List<Clip>, val sources: Map<String, EditSource>)

/**
 * Downloads what's missing of the clips that [make] uses. Without internet it goes by what the phone
 * knows: nothing leaves it before Drive was asked again.
 * @throws CannotMake with a sentence for the user.
 */
suspend fun gather(
    store: ClipStore, ids: List<String>, factsOf: (File) -> VideoFacts?, freeBytes: () -> Long, onProgress: (Work) -> Unit, make: (List<Clip>) -> Project,
): Gathered {
    onProgress(Work("Getting ready"))
    val asked = mutableMapOf<String, Clip>()
    suspend fun ask(id: String) {
        val known = store.state.value.clips.find { it.id == id } ?: throw CannotMake("This clip isn't on Google Drive anymore.")
        asked[id] = try { store.latest(known) } catch (_: IOException) { known }
    }
    ids.distinct().forEach { ask(it) }
    fun all() = store.state.value.clips.map { asked[it.id] ?: it }
    // A clip can have parts of others in it.
    make(all()).parts.map { it.clip }.distinct().filter { it !in asked }.forEach { ask(it) }
    val clips = all()
    val project = make(clips)
    val needed = (project.parts.map { it.clip } + listOfNotNull(project.clip)).distinct().map { id -> clips.first { it.id == id } }

    val missing = needed.filter { store.video(it) == null }
    val bytes = missing.sumOf { it.sizeBytes }
    if (missing.isNotEmpty() && freeBytes() < bytes + ROOM) throw CannotMake("There isn't enough room on this phone. These clips need ${formatBytes(bytes + ROOM)}.")
    for ((i, clip) in missing.withIndex()) {
        val what = if (missing.size == 1) "Downloading" else "Downloading ${i + 1} of ${missing.size}"
        store.fetch(clip) { onProgress(Work(what, it)) }
    }
    onProgress(Work("Getting ready"))
    val sources = needed.associate { clip ->
        val file = store.video(clip) ?: throw CannotMake("The video isn't on this phone. Try again.")
        val facts = withContext(Dispatchers.IO) { factsOf(file) } ?: throw CannotMake("This phone can't read the video.")
        clip.id to EditSource(file, facts, project.lockedBoxes(clip))
    }
    return Gathered(project, needed, sources)
}

/** For the finished video too. */
private const val ROOM = 300L * 1024 * 1024

/** Waits until [clip] is on this phone. Stopping this also stops the download, unless it was running before. */
suspend fun ClipStore.fetch(clip: Clip, onProgress: (Float) -> Unit) = coroutineScope {
    val mine = state.value.downloads[clip.id] !is Download.Running
    onProgress(0f)
    val watching = launch { state.collect { (it.downloads[clip.id] as? Download.Running)?.let { now -> onProgress(now.fraction) } } }
    try {
        when (val end = downloadNow(clip)) {
            is Download.Failed -> throw CannotMake(end.why)
            is Download.Done -> if (video(clip) == null) throw CannotMake("The video isn't on this phone. Try again.")
            else -> throw CannotMake("The download was stopped.")
        }
    } catch (e: kotlinx.coroutines.CancellationException) {
        if (mine) cancelDownload(clip)
        throw e
    } finally {
        watching.cancel()
    }
}

/** What's edited, for when Android closes the app behind another one. [name] is for the video made of it. */
private class Session(val restored: Project?, val name: String) {
    var editor: Editor? = null

    companion object {
        val Saver = Saver<Session, String>(
            { Json.encodeToString(it.name to (it.editor?.project ?: it.restored)) },
            { Json.decodeFromString<Pair<String, Project?>>(it).let { (name, project) -> Session(project, name) } },
        )
    }
}

/** What a test puts in place of the phone's video parts. */
class EditTools(
    val factsOf: (Context, File) -> VideoFacts? = { context, file -> videoFacts(context, Uri.fromFile(file)) },
    val preview: ((Map<String, EditSource>) -> EditPreview)? = null,
)

/** Changes the edit saved with [clip]. [onSaved] is once the clip has it, or its player would start with the old one. */
@Composable
fun EditRoute(store: ClipStore, clip: Clip, onBack: () -> Unit, tools: EditTools = EditTools(), onSaved: () -> Unit = onBack) =
    Editing(store, listOf(clip.id), { all -> projectOf(all.first { it.id == clip.id }, all) }, tools, onBack, onSaved = onSaved) { project, clips, _ ->
        val now = clips.first { it.id == clip.id }
        val edit = project.toEdit(now)
        fun here() = store.state.value.clips.find { it.id == clip.id }?.details?.edit
        val old = here()
        store.saveEdit(now, edit)
        val there = old == null || edit.keeping(old) == old ||
            withTimeoutOrNull(5_000) { store.state.first { here() != old } } != null
        if (there) null else "The edit couldn't be saved. Check that there's enough room on this phone."
    }

/** Makes a new video of [cuts]. Nothing is saved with the clips they're from. */
@Composable
fun NewVideoRoute(store: ClipStore, cuts: List<Cut>, onBack: () -> Unit, tools: EditTools = EditTools()) {
    var sharing by remember { mutableStateOf<ShareWhat.NewVideo?>(null) }
    Editing(store, cuts.map { it.clip }, { all -> newVideo(cuts, all) }, tools, onBack, paused = sharing != null) { project, clips, name -> sharing = ShareWhat.NewVideo(name, project, titleOf(project, clips)); null }
    sharing?.let { ShareRoute(store, it) { sharing = null } }
}

/** "Ascent 1v4 Clutch and 3 more" */
fun titleOf(project: Project, clips: List<Clip>): String {
    val used = project.parts.map { it.clip }.distinct()
    val first = clips.first { it.id == used[0] }.heading
    return if (used.size == 1) "$first (new cut)" else "$first and ${used.size - 1} more"
}

@Composable
private fun Editing(
    store: ClipStore, clips: List<String>, make: (List<Clip>) -> Project, tools: EditTools, onBack: () -> Unit,
    paused: Boolean = false, onSaved: () -> Unit = {},
    /** Says why it didn't work, or null. */
    onSave: suspend (Project, List<Clip>, name: String) -> String?,
) {
    val context = LocalContext.current
    val session = rememberSaveable(saver = Session.Saver) { Session(null, UUID.randomUUID().toString()) }
    var work by remember { mutableStateOf(Work("Getting ready")) }
    var problem by remember { mutableStateOf<String?>(null) }
    var ready by remember { mutableStateOf<Gathered?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(attempt) {
        problem = null
        try {
            ready = gather(store, clips, { tools.factsOf(context, it) }, { context.noBackupFilesDir.usableSpace }, { work = it }) { all -> session.restored ?: make(all) }
        } catch (e: CannotMake) {
            problem = e.message
        }
    }
    when (val here = ready) {
        null -> Page("Edit clip", onBack) { WorkLines(work, problem) { attempt++ } }
        else -> Ready(
            here, store, tools, session, onBack, paused, onSaved,
            { ids, make, onProgress -> gather(store, ids, { tools.factsOf(context, it) }, { context.noBackupFilesDir.usableSpace }, onProgress, make) },
        ) { project, clips -> onSave(project, clips, session.name) }
    }
}

@Composable
private fun Ready(
    here: Gathered, store: ClipStore, tools: EditTools, session: Session, onBack: () -> Unit, paused: Boolean, onSaved: () -> Unit,
    fetch: suspend (ids: List<String>, make: (List<Clip>) -> Project, onProgress: (Work) -> Unit) -> Gathered,
    onSave: suspend (Project, List<Clip>) -> String?,
) = key(here) {
    val context = LocalContext.current
    val scope: CoroutineScope = rememberCoroutineScope()
    val preview = remember { tools.preview?.invoke(here.sources) ?: EditPlayer(context.applicationContext, here.sources, scope) }
    val player = preview as? EditPlayer
    // The next screen may start a player at once, and this one's decoders have to be free by then.
    fun leave(to: () -> Unit) { player?.stop(); to() }
    val save by rememberUpdatedState(onSave)
    var picking by remember { mutableStateOf(false) }
    var adding by remember { mutableStateOf<List<String>?>(null) }
    val editor = remember {
        lateinit var made: Editor
        made = Editor(here.project, here.clips, preview, { project ->
            made.saving()
            scope.launch {
                val problem = save(project, made.all)
                made.saved(problem)
                if (problem == null) leave(onSaved)
            }
        }, onAdd = { picking = true }) { leave(onBack) }
        made.also { session.editor = it }
    }
    BackHandler(onBack = editor::close)
    if (player != null) {
        DisposableEffect(player) {
            player.onChange = editor::follow
            player.onProblem = editor::cannotShow
            onDispose { }
        }
        if (!paused) LifecycleStartEffect(Unit) {
            player.start()
            onStopOrDispose { player.stop() }
        }
        DisposableEffect(Unit) { onDispose { player.stop() } }
        LaunchedEffect(editor.state.playing) {
            while (editor.state.playing) {
                player.tick()
                delay(50)
            }
        }
    }
    val view = LocalView.current
    DisposableEffect(editor.state.playing) {
        view.keepScreenOn = editor.state.playing
        onDispose { view.keepScreenOn = false }
    }
    EditorScreen(editor.state, editor) {
        if (player != null) AndroidView({ TextureView(it).also(player::show) }, Modifier.fillMaxSize())
    }
    if (picking) {
        val state by store.state.collectAsStateWithLifecycle()
        val clips = remember(state.clips) { state.clips.filter { it.id != here.project.clip && canBeAdded(it) } }
        PickSheet(clips, store::picture, { adding = it.map(Clip::id) }) { picking = false }
    }
    adding?.let { ids ->
        AddingSheet(
            { onProgress ->
                val more = fetch(ids, { editor.with(ids, it) }, onProgress)
                preview.add(more.sources)
                editor.add(more.project, more.clips)
            },
        ) { adding = null }
    }
}

private fun canBeAdded(clip: Clip) = try {
    knownEdit(clip)
    true
} catch (_: CannotMake) {
    false
}

/** Gets the videos of clips to add. Closing it stops that. */
@Composable
private fun AddingSheet(add: suspend ((Work) -> Unit) -> Unit, onClose: () -> Unit) {
    var work by remember { mutableStateOf(Work("Getting ready")) }
    var problem by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(attempt) {
        problem = null
        try {
            add { work = it }
            onClose()
        } catch (e: CannotMake) {
            problem = e.message
        }
    }
    Sheet("Add clips", onClose) {
        WorkLines(work, problem) { attempt++ }
    }
}

/** How far it is, or what went wrong with a button to try again. */
@Composable
private fun WorkLines(work: Work, problem: String?, onAgain: () -> Unit) {
    if (problem != null) {
        Text(problem, style = Metal.Body)
        MetalButton("Try Again", onTap = onAgain)
    } else {
        Text(work.what + work.fraction?.let { " • ${(it * 100).toInt()}%" }.orEmpty(), style = Metal.Body)
        ProgressLine(work.fraction)
    }
}
