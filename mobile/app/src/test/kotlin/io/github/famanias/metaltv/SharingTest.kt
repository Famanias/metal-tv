package io.github.famanias.metaltv

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

fun sampleEdit(
    parts: List<Part> = emptyList(),
    blur: List<HiddenBox> = emptyList(),
    volumes: List<Volume> = emptyList(),
    trim: List<Double>? = null,
) = Edit(parts, blur, volumes, trim)

fun ClipStore.set(clip: Clip, download: Download?) = (this as SampleStore).state.update {
    it.copy(downloads = if (download == null) it.downloads - clip.id else it.downloads + (clip.id to download))
}

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
class SharingTest {
    private val clip = sampleClips[0]
    private val hidden = edited(sampleEdit(blur = listOf(HiddenBox(0.1f, 0.1f, 0.1f, 0.1f))))
    private val trimmed = edited(sampleEdit(trim = listOf(1.0, 9.0)))

    private fun edited(edit: Edit?) = clip.copy(details = clip.details!!.copy(edit = edit))

    @Test fun only_a_clip_with_nothing_to_hide_can_be_shared() {
        fun volume(gain: Float, muted: Boolean) = notShareable(edited(sampleEdit(volumes = listOf(Volume("mic", gain, muted)))))
        assertNull(notShareable(clip))
        assertNull(notShareable(trimmed))
        assertNull(volume(1f, false))
        assertEquals(NotShareable.Sound, volume(1f, true))
        assertEquals(NotShareable.Sound, volume(0f, false))
        assertEquals(NotShareable.Sound, volume(1.5f, false))
        assertEquals(NotShareable.Sound, volume(Float.NaN, false))
        assertEquals(NotShareable.Hidden, notShareable(hidden))
        assertEquals(NotShareable.Cut, notShareable(edited(sampleEdit(parts = listOf(Part(null, 0.0, 2.0))))))
        assertEquals(NotShareable.Unreadable, notShareable(edited(null)))
        assertEquals(NotShareable.Unreadable, notShareable(clip.copy(details = clip.details!!.copy(editUnreadable = true))))
        assertEquals(NotShareable.Outdated, notShareable(clip.copy(details = clip.details.copy(outdatedExport = true))))
        val bare = clip.copy(details = null)
        assertEquals(NotShareable.Unreadable, notShareable(bare))
        assertEquals(NotShareable.NoDetails, notShareable(bare.copy(noDetails = NoDetails.Missing)))
        assertEquals(NotShareable.Unreadable, notShareable(bare.copy(noDetails = NoDetails.Unreadable)))
        assertEquals(NotShareable.NeedsUpdate, notShareable(bare.copy(noDetails = NoDetails.NeedsUpdate)))
    }

    /** Answers one after the other, and writes down every step. */
    private fun store(vararg answers: Clip?) = SampleStore().apply {
        val left = answers.toMutableList()
        now = { calls += "ask"; left.removeAt(0) ?: throw DriveError("There's no internet connection.") }
    }

    private val never: suspend () -> Boolean = { throw AssertionError("asked about the trim") }

    @Test fun asks_again_after_the_download() = runTest {
        val store = store(clip, clip)
        val end = async { prepareShare(store, clip, never) }
        runCurrent()
        store.set(clip, Download.Running(0.4f))
        runCurrent()
        assertEquals(listOf("ask", "download ascent"), store.calls)
        assertFalse(end.isCompleted)
        store.set(clip, Download.Done(1))
        assertEquals(ShareEnd.Ready(clip, store.video(clip)!!), end.await())
        assertEquals(listOf("ask", "download ascent", "ask"), store.calls)
    }

    @Test fun does_not_share_what_was_hidden_during_the_download() = runTest {
        val store = store(clip, hidden)
        val end = async { prepareShare(store, clip, never) }
        runCurrent()
        store.set(clip, Download.Running(0.4f))
        runCurrent()
        store.set(clip, Download.Done(1))
        assertEquals(ShareEnd.Refused(hidden, NotShareable.Hidden), end.await())
    }

    @Test fun goes_by_drives_answer_and_not_by_what_the_phone_kept() = runTest {
        val refusing = store(hidden).also { it.set(clip, Download.Done(1)) }
        assertEquals(ShareEnd.Refused(hidden, NotShareable.Hidden), prepareShare(refusing, clip, never))
        val allowing = store(clip).also { it.set(clip, Download.Done(1)) }
        assertTrue(prepareShare(allowing, hidden, never) is ShareEnd.Ready)
        assertEquals(listOf("ask"), allowing.calls)
    }

    @Test fun shares_nothing_without_internet() = runTest {
        val offline = ShareEnd.Problem("There's no internet connection.")
        assertEquals(offline, prepareShare(store(null).also { it.set(clip, Download.Done(1)) }, clip, never))
        val lost = store(clip, null)
        val end = async { prepareShare(lost, clip, never) }
        runCurrent()
        lost.set(clip, Download.Done(1))
        assertEquals(offline, end.await())
    }

    @Test fun a_trimmed_clip_is_shared_whole_only_if_the_user_agrees() = runTest {
        assertNull(prepareShare(store(trimmed), clip) { false })
        var asked = 0
        val store = store(trimmed, trimmed).also { it.set(clip, Download.Done(1)) }
        assertTrue(prepareShare(store, clip) { asked++; true } is ShareEnd.Ready)
        assertEquals(1, asked)
        // The question can be open for long.
        assertEquals(
            ShareEnd.Refused(hidden, NotShareable.Hidden),
            prepareShare(store(trimmed, hidden).also { it.set(clip, Download.Done(1)) }, clip) { true },
        )
        // Trimmed on the PC during the download.
        val late = store(clip, trimmed)
        val end = async { prepareShare(late, clip) { false } }
        runCurrent()
        late.set(clip, Download.Done(1))
        assertNull(end.await())
    }

    @Test fun a_download_that_fails_or_is_stopped_ends_it() = runTest {
        val old = Download.Failed("Old.")
        val failing = store(clip).also { it.set(clip, old) }
        val end = async { prepareShare(failing, clip, never) }
        runCurrent()
        assertFalse(end.isCompleted)
        failing.set(clip, Download.Running(0f))
        runCurrent()
        failing.set(clip, Download.Failed("This phone is full."))
        assertEquals(ShareEnd.Problem("This phone is full."), end.await())

        // Already running: it's not started twice.
        val stopped = store(clip).also { it.set(clip, Download.Running(0.5f)) }
        val none = async { prepareShare(stopped, clip, never) }
        runCurrent()
        stopped.set(clip, null)
        assertNull(none.await())
        assertEquals(listOf("ask"), stopped.calls)
    }

    private val context: Context = ApplicationProvider.getApplicationContext()

    /** FileProvider compares paths with "/" in them, so Windows' own would never fit. */
    private class Slashed(path: String) : File(path) {
        override fun getPath() = super.getPath().replace('\\', '/')
        override fun getCanonicalPath() = super.getCanonicalPath().replace('\\', '/')
    }

    @Suppress("DEPRECATION", "UNCHECKED_CAST")
    @Test fun only_downloaded_videos_can_be_handed_out() {
        val authority = "${context.packageName}.share"
        val paths = FileProvider::class.java.getDeclaredMethod("getPathStrategy", Context::class.java, String::class.java, Int::class.java)
            .apply { isAccessible = true }.invoke(null, context, authority, 0)!!
        val roots = paths.javaClass.getDeclaredField("mRoots").apply { isAccessible = true }.get(paths) as MutableMap<String, File>
        val folders = mapOf("videos" to "drive/videos", "shared" to "drive/shared", "clips" to "phone")
        assertEquals(folders.mapValues { File(context.noBackupFilesDir, it.value).canonicalFile }, roots.toMap())
        roots.replaceAll { _, root -> Slashed(root.path) }

        // Where DriveStore puts it.
        val video = Slashed("${context.noBackupFilesDir}/drive/videos/v1.mp4").apply { parentFile!!.mkdirs(); writeText("video") }
        val chooser = shareIntent(context, ShareEnd.Ready(clip, video))
        assertEquals(Intent.ACTION_CHOOSER, chooser.action)
        val send = chooser.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
        assertEquals("video/mp4", send.type)
        val both = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        assertEquals(Intent.FLAG_GRANT_READ_URI_PERMISSION, send.flags and both)
        val uri = send.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)!!
        assertEquals("content://$authority/videos/v1.mp4?displayName=ascent.mp4", uri.toString())

        for (other in listOf(
            "drive/library.json", "drive/pictures/p.jpg", "drive/videos/../library.json", "drive/videos.txt", "account",
            "../files/a", "../shared_prefs/settings.xml",
        )) assertThrows(other, IllegalArgumentException::class.java) {
            FileProvider.getUriForFile(context, authority, Slashed("${context.noBackupFilesDir}/$other"))
        }

        assumeTrue("Reading makes its own paths", File.separatorChar == '/')
        assertEquals("video", context.contentResolver.openInputStream(uri)!!.reader().readText())
    }
}
