package io.github.famanias.metaltv

import android.content.Context
import android.net.Uri
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File
import java.io.IOException

/**
 * The clips on [drive] together with those recorded on this phone. One that is on Drive too is
 * shown once, with what Drive says about it, and counts as downloaded. While there's an account,
 * clips from here go to Drive by themselves, once each.
 */
class PhoneClipStore(
    context: Context,
    private val drive: ClipStore,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.IO),
) : ClipStore by drive {
    private val folder = PhoneFolder(context)
    private val turn = Mutex()

    private data class Here(val clips: Map<String, PhoneClip> = emptyMap(), val pictures: Set<String> = emptySet(), val changes: Int = 0)
    private val here = MutableStateFlow(Here())

    override val state: StateFlow<StoreState> =
        combine(drive.state, here, ::together).stateIn(scope, SharingStarted.Eagerly, drive.state.value)

    init {
        reload()
        scope.launch { drive.state.collect { turn.withLock { send() } } }
    }

    /** Hands clips to Drive that were never there, and remembers which ones arrived. */
    private fun send() {
        val there = drive.state.value
        val arrived = there.clips.associateBy { it.id }
        val going = there.uploads.map { it.id }.toSet()
        for (clip in here.value.clips.values) {
            val id = clip.details.id
            val now = arrived[id]
            if (clip.sent) continue
            if (now != null) {
                if (!keep(clip.copy(sent = true))) continue
                // Only what was changed here on its way. The PC may have changed the rest by now.
                val old = clip.uploaded ?: continue
                val mine = clip.details
                val theirs = now.details ?: continue
                fun <T> newest(of: (ClipDetails) -> T) = if (of(mine) != of(old)) of(mine) else of(theirs)
                val (title, tags, note) = Triple(newest { it.title }, newest { it.tags }, newest { it.note })
                val favorite = newest { it.favorite }
                if (title != theirs.title || tags != theirs.tags || note != theirs.note || favorite != theirs.favorite) drive.edit(now, title, tags, note, favorite)
                mine.bookmarks.filter { it !in old.bookmarks && it !in theirs.bookmarks }.forEach { drive.addBookmark(now, it.atMs, it.label) }
                mine.edit?.takeIf { it != old.edit && it != theirs.edit }?.let { drive.saveEdit(now, it) }
            } else if (there.account is Account.Connected && id !in going) {
                // An upload has none of these.
                val uploaded = clip.details.copy(note = "", favorite = false, bookmarks = emptyList(), edit = Edit(emptyList(), emptyList(), emptyList(), null))
                if (clip.uploaded != uploaded && !keep(clip.copy(uploaded = uploaded))) continue
                drive.upload(NewVideo(
                    uri = Uri.fromFile(folder.video(id)).toString(), title = clip.details.title, game = clip.details.game, tags = clip.details.tags,
                    createdAt = clip.details.createdAt, durationSecs = clip.details.durationSecs, width = clip.details.width,
                    height = clip.details.height, fps = clip.fps, tracks = clip.details.tracks,
                    picture = folder.picture(id).takeIf { it.exists() }?.let { Uri.fromFile(it).toString() }, id = id,
                ))
            }
        }
    }

    /** False if the phone is too full to remember it. Then it's tried again. */
    private fun keep(clip: PhoneClip): Boolean = try {
        folder.write(clip)
        here.value = here.value.let { it.copy(clips = it.clips + (clip.details.id to clip)) }
        true
    } catch (_: IOException) {
        false
    }

    /** The clip stays on this phone, and isn't sent by itself anymore. */
    override fun cancelUpload(id: String) {
        scope.launch {
            turn.withLock {
                here.value.clips[id]?.let { keep(it.copy(sent = true)) }
                drive.cancelUpload(id)
            }
        }
    }

    private fun together(there: StoreState, here: Here): StoreState {
        if (here.clips.isEmpty()) return there.copy(pictures = there.pictures + here.changes)
        val onDrive = there.clips.map { it.id }.toSet()
        val only = here.clips.values.filter { it.details.id !in onDrive }.map(::clipOf)
        val both = here.clips.keys.filter { it in onDrive }
        return there.copy(
            clips = (there.clips + only).sortedByDescending { it.createdAt },
            downloads = there.downloads + both.associateWith { Download.Done(folder.video(it).length()) },
            pictures = there.pictures + here.changes,
        )
    }

    private fun clipOf(clip: PhoneClip) = Clip(
        clip.details.id, "phone-${clip.details.id}", "${clip.details.title}.mp4", folder.video(clip.details.id).length(),
        clip.details.createdAt, clip.details, onlyHere = true,
    )

    /** Looks for new clips from the recorder, and makes their pictures. */
    fun reload() {
        scope.launch {
            turn.withLock {
                look()
                for (clip in here.value.clips.values) if (folder.makePicture(clip)) look()
                send()
            }
        }
    }

    private fun look() {
        val clips = folder.list().associateBy { it.details.id }
        val pictures = clips.keys.filter { folder.picture(it).exists() }.toSet()
        val before = here.value
        here.value = Here(clips, pictures, before.changes + if (pictures == before.pictures) 0 else 1)
    }

    private fun mine(clip: Clip) = clip.id in here.value.clips

    override fun refresh(byHand: Boolean) {
        reload()
        drive.refresh(byHand)
    }

    override fun picture(clip: Clip): File? =
        if (clip.onlyHere) folder.picture(clip.id).takeIf { clip.id in here.value.pictures } else drive.picture(clip)

    override fun video(clip: Clip): File? = if (mine(clip)) folder.video(clip.id) else drive.video(clip)
    override fun videoUri(clip: Clip): Uri = if (mine(clip)) Uri.fromFile(folder.video(clip.id)) else drive.videoUri(clip)

    override suspend fun latest(clip: Clip): Clip =
        if (clip.onlyHere) here.value.clips[clip.id]?.let(::clipOf) ?: throw DriveError("This clip isn't on this phone anymore.")
        else drive.latest(clip)

    override fun download(clip: Clip) { if (!mine(clip)) drive.download(clip) }

    /** Never the only copy: that takes [delete]. */
    override fun removeDownload(clip: Clip) {
        if (clip.onlyHere) return
        if (mine(clip)) forget(listOf(clip)) else drive.removeDownload(clip)
    }

    override fun removeAllDownloads() {
        val state = drive.state.value
        forget(state.clips.filter(::mine))
        drive.removeAllDownloads()
    }

    private fun forget(clips: List<Clip>) {
        if (clips.isEmpty()) return
        scope.launch {
            turn.withLock {
                for (clip in clips) {
                    if (clip.onlyHere) drive.cancelUpload(clip.id)
                    folder.delete(clip.id)
                }
                look()
            }
        }
    }

    // Clips that are only here are changed here. The others are up to Drive and the PC.

    private fun change(clips: List<Clip>, how: (ClipDetails) -> ClipDetails) {
        val ids = clips.filter { it.onlyHere }.map { it.id }.toSet().ifEmpty { return }
        changeWhere({ it.id in ids }, how)
    }

    /** [which] is asked after the changes before this one are done. */
    private fun changeWhere(which: (ClipDetails) -> Boolean, how: (ClipDetails) -> ClipDetails) {
        scope.launch {
            turn.withLock {
                for (old in here.value.clips.values.filter { which(it.details) }) {
                    try {
                        folder.write(old.copy(details = how(old.details)))
                    } catch (_: IOException) {
                        // The phone is full, so the clip stays as it was, and that's what the screens show.
                    }
                }
                look()
            }
        }
    }

    /** Leaves out Drive if there's nothing for it. */
    private fun List<Clip>.forDrive(use: (List<Clip>) -> Unit) = filterNot { it.onlyHere }.let { if (it.isNotEmpty()) use(it) }

    private fun ClipDetails.with(album: String) = if (tags.any { it.equals(album, true) }) this else copy(tags = tags + album)
    private fun ClipDetails.without(album: String) = copy(tags = tags.filterNot { it.equals(album, true) })

    override fun edit(clip: Clip, title: String, tags: List<String>, note: String, favorite: Boolean) {
        if (clip.onlyHere) change(listOf(clip)) { it.copy(title = title, tags = tags, note = note, favorite = favorite) }
        else drive.edit(clip, title, tags, note, favorite)
    }

    override fun saveEdit(clip: Clip, edit: Edit) {
        if (clip.onlyHere) change(listOf(clip)) { it.copy(edit = it.edit?.let(edit::keeping)) } else drive.saveEdit(clip, edit)
    }

    override fun setFavorite(clips: List<Clip>, on: Boolean) {
        change(clips) { it.copy(favorite = on) }
        clips.forDrive { drive.setFavorite(it, on) }
    }

    override fun addToAlbum(clips: List<Clip>, album: String) {
        change(clips) { it.with(album) }
        clips.forDrive { drive.addToAlbum(it, album) }
    }

    override fun removeFromAlbum(clips: List<Clip>, album: String) {
        change(clips) { it.without(album) }
        clips.forDrive { drive.removeFromAlbum(it, album) }
    }

    override fun renameAlbum(from: String, to: String) {
        changeWhere({ clip -> clip.tags.any { it.equals(from, true) } }) { it.without(from).with(to) }
        drive.renameAlbum(from, to)
    }

    override fun delete(clips: List<Clip>, alsoFromPc: Boolean) {
        // The phone's copy goes too, or the clip would come back as one that is only here.
        forget(clips.filter(::mine))
        clips.forDrive { drive.delete(it, alsoFromPc) }
    }

    private fun mark(clip: Clip, how: (List<Bookmark>) -> List<Bookmark>) =
        change(listOf(clip)) { it.copy(bookmarks = how(it.bookmarks).sortedBy(Bookmark::atMs)) }

    override fun addBookmark(clip: Clip, atMs: Long, label: String) {
        if (clip.onlyHere) mark(clip) { it + Bookmark(atMs, label) } else drive.addBookmark(clip, atMs, label)
    }

    override fun renameBookmark(clip: Clip, atMs: Long, label: String) {
        if (clip.onlyHere) mark(clip) { all -> all.map { if (it.atMs == atMs) it.copy(label = label) else it } }
        else drive.renameBookmark(clip, atMs, label)
    }

    override fun removeBookmark(clip: Clip, atMs: Long) {
        if (clip.onlyHere) mark(clip) { all -> all.filterNot { it.atMs == atMs } } else drive.removeBookmark(clip, atMs)
    }
}
