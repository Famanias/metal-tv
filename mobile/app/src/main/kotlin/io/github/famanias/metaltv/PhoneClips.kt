package io.github.famanias.metaltv

import android.content.Context
import android.graphics.Bitmap
import android.media.MediaCodec
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.media.MediaMuxer
import android.os.Build
import android.util.Log
import kotlinx.serialization.Serializable
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.UUID

/** A clip that was recorded on this phone. */
@Serializable
data class PhoneClip(
    val details: ClipDetails,
    val fps: Int,
    /** It was on Drive once, so it isn't sent again if it's deleted there. */
    val sent: Boolean = false,
    /** What went to Drive with the video. What's different in [details] was changed here since then. */
    val uploaded: ClipDetails? = null,
)

/** Stays free on the phone after saving a clip. */
private const val ROOM = 200L * 1024 * 1024

/**
 * The folder with this phone's own clips: `<id>.mp4`, `<id>.json` and `<id>.jpg`. The `.json` is
 * written last, so there's no clip without it. The recorder's process adds clips and the app's
 * process does everything else.
 */
class PhoneFolder(context: Context) {
    val folder = File(context.noBackupFilesDir, "phone")

    fun video(id: String) = File(folder, "$id.mp4")
    fun picture(id: String) = File(folder, "$id.jpg")
    private fun details(id: String) = File(folder, "$id.json")

    /** Newest first. */
    fun list(): List<PhoneClip> = folder.listFiles { file -> file.name.endsWith(".json") }.orEmpty().mapNotNull { file ->
        try {
            metalJson.decodeFromString<PhoneClip>(file.readText()).takeIf { file == details(it.details.id) && video(it.details.id).length() > 0 }
        } catch (_: IOException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        } catch (_: java.time.DateTimeException) {
            null
        }
    }.sortedByDescending { Instant.parse(it.details.createdAt) }

    fun write(clip: PhoneClip) {
        folder.mkdirs()
        val new = File(folder, "${clip.details.id}.json.new")
        FileOutputStream(new).use { it.write(metalJson.encodeToString(clip).encodeToByteArray()); it.fd.sync() }
        Files.move(new.toPath(), details(clip.details.id).toPath(), ATOMIC_MOVE, REPLACE_EXISTING)
    }

    fun delete(id: String) {
        // First what makes it a clip.
        details(id).delete()
        video(id).delete()
        picture(id).delete()
    }

    /** What's left of clips that weren't finished. Only while nothing is being saved. */
    fun tidy() {
        folder.listFiles { file -> file.name.endsWith(".part") || file.name.endsWith(".new") }?.forEach { it.delete() }
        folder.listFiles { file -> file.name.endsWith(".mp4") && !details(file.name.removeSuffix(".mp4")).exists() }?.forEach { it.delete() }
    }

    /** Takes a picture out of the middle of the video. That needs memory, so the recorder doesn't do it. */
    fun makePicture(clip: PhoneClip): Boolean {
        val to = picture(clip.details.id)
        if (to.exists()) return false
        val source = MediaMetadataRetriever()
        try {
            source.setDataSource(video(clip.details.id).path)
            val at = (clip.details.durationSecs * 500_000).toLong()
            val high = 640 * clip.details.height / clip.details.width.coerceAtLeast(1)
            val picture = (
                if (Build.VERSION.SDK_INT >= 27) source.getScaledFrameAtTime(at, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, 640, high)
                else source.getFrameAtTime(at)
                ) ?: return false
            val new = File(to.path + ".new")
            new.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 85, it) }
            picture.recycle()
            return new.renameTo(to)
        } catch (e: Exception) {
            Log.w(TAG, "No picture", e)
            return false
        } finally {
            source.release()
        }
    }

    /** Writes a part of the replay into a video, as it is. [sound] are the formats of the tracks from 1 on. */
    fun save(replay: ReplayBuffer, part: ReplayBuffer.Clip, picture: MediaFormat, sound: List<MediaFormat>, kinds: List<String>, game: Game?, fps: Int): PhoneClip {
        folder.mkdirs()
        if (folder.usableSpace < part.bytes + ROOM) throw NoRoom()
        val id = UUID.randomUUID().toString()
        val unfinished = File(folder, "$id.part")
        try {
            val muxer = MediaMuxer(unfinished.path, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            try {
                val tracks = (listOf(picture) + sound).map(muxer::addTrack)
                muxer.start()
                val info = MediaCodec.BufferInfo()
                var last = 0L
                replay.read(part) { track, timeUs, key, bytes ->
                    if (track >= tracks.size) return@read
                    info.set(0, bytes.remaining(), timeUs - part.startUs, if (key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
                    muxer.writeSampleData(tracks[track], bytes, info)
                    if (track == 0) last = timeUs
                }
                // Nothing moved at the end, so the last picture stays until then.
                if (last < part.endUs) {
                    info.set(0, 0, part.endUs - part.startUs, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                    muxer.writeSampleData(tracks[0], ByteBuffer.allocateDirect(1), info)
                }
                muxer.stop()
            } finally {
                muxer.release()
            }
            RandomAccessFile(unfinished, "rw").use { it.fd.sync() }
            val seconds = (part.endUs - part.startUs) / 1e6 + 1.0 / fps
            val at = Instant.ofEpochMilli(System.currentTimeMillis())
            val clip = PhoneClip(
                ClipDetails(
                    version = DETAILS_VERSION, id = id, title = titleOf(game, at), game = game?.name.orEmpty(), createdAt = at.toString(),
                    durationSecs = seconds, width = picture.getInteger(MediaFormat.KEY_WIDTH), height = picture.getInteger(MediaFormat.KEY_HEIGHT),
                    tracks = kinds.take(sound.size).mapIndexed { i, kind -> Track(kind, i) }, tags = emptyList(), note = "", favorite = false,
                    bookmarks = emptyList(), edit = Edit(emptyList(), emptyList(), emptyList(), null), editUnreadable = false,
                    outdatedExport = false, picture = null,
                ),
                fps,
            )
            if (!unfinished.renameTo(video(id))) throw IOException("Renaming")
            write(clip)
            return clip
        } catch (e: Exception) {
            unfinished.delete()
            delete(id)
            throw e
        }
    }

    class NoRoom : IOException()
}

/** The name the PC would give it, so that both show it the same way: see [Clip.heading]. */
fun titleOf(game: Game?, at: Instant, zone: ZoneId = ZoneId.systemDefault()): String {
    val name = game?.name?.replace(Regex("""[<>:"/\\|?*]"""), "_") ?: return "Phone Clip"
    return "${name}_" + DateTimeFormatter.ofPattern("yyyy-MM-dd_HH-mm-ss").format(at.atZone(zone))
}
