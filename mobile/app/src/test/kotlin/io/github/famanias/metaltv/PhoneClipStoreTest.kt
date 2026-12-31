package io.github.famanias.metaltv

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class PhoneClipStoreTest {
    private val context: Context = ApplicationProvider.getApplicationContext()
    private val folder = PhoneFolder(context)
    private val drive = SampleStore()

    private fun record(id: String, ago: Long = 1) {
        folder.folder.mkdirs()
        folder.video(id).writeBytes(ByteArray(1000))
        folder.write(PhoneClip(sampleDetails(id, "Phone Clip", "Mobile Legends", ago).copy(picture = null), 30))
    }

    private fun PhoneClipStore.wait(what: (StoreState) -> Boolean) = runBlocking { withTimeout(5_000) { state.first(what) } }
    private fun PhoneClipStore.with(id: String) = wait { state -> state.clips.any { it.id == id } }.clips.first { it.id == id }

    @Test fun `phone clips are between the others, without an account too`() {
        record("mine")
        val store = PhoneClipStore(context, drive)
        val clip = store.with("mine")
        assertTrue(clip.onlyHere)
        assertEquals(listOf("ascent", "mine", "ring"), store.state.value.clips.take(3).map { it.id })
        assertEquals(folder.video("mine"), store.video(clip))

        drive.state.value = StoreState(Account.None())
        assertEquals(listOf("mine"), store.wait { it.account is Account.None }.clips.map { it.id })
    }

    @Test fun `it can be shared without internet`() = runBlocking {
        record("mine")
        drive.now = null
        val store = PhoneClipStore(context, drive)
        val end = prepareShare(store, store.with("mine")) { true } as ShareEnd.Ready
        assertEquals(folder.video("mine"), end.file)
    }

    @Test fun `once it's on Drive it's there once, as a download`() {
        record("mine")
        val store = PhoneClipStore(context, drive)
        store.with("mine")
        val onDrive = sampleClip(sampleDetails("mine", "Renamed on the PC", "Mobile Legends", 1))
        drive.state.update { it.copy(clips = it.clips + onDrive) }
        val state = store.wait { state -> state.clips.any { it.id == "mine" && !it.onlyHere } }
        assertEquals(1, state.clips.count { it.id == "mine" })
        assertEquals(Download.Done(1000), state.downloads["mine"])
        assertEquals("Renamed on the PC", state.clips.first { it.id == "mine" }.heading)

        store.removeDownload(onDrive)
        store.wait { "mine" !in it.downloads }
        assertFalse(folder.video("mine").exists())
    }

    @Test fun `it goes to Drive once there's an account, and only once`() {
        drive.state.value = StoreState(Account.None())
        record("mine")
        val store = PhoneClipStore(context, drive)
        store.with("mine")
        Thread.sleep(200)
        assertEquals(0, drive.calls.count { it.startsWith("upload") })

        drive.state.value = StoreState(Account.Connected("player@example.com"))
        waitFor { drive.calls.any { it.startsWith("upload") } }
        // It arrives, and is deleted on the PC later.
        drive.state.update { it.copy(clips = listOf(sampleClip(sampleDetails("mine", "Phone Clip", "Mobile Legends")))) }
        waitFor { folder.list().single().sent }
        val before = drive.calls.count { it.startsWith("upload") }
        drive.state.update { it.copy(clips = emptyList()) }
        store.wait { state -> state.clips.any { it.onlyHere } }
        store.reload()
        Thread.sleep(300)
        assertEquals(before, drive.calls.count { it.startsWith("upload") })
    }

    private fun waitFor(what: () -> Boolean) {
        val end = System.nanoTime() + 5_000_000_000
        while (!what()) { assertTrue("Waited too long", System.nanoTime() < end); Thread.sleep(20) }
    }

    @Test fun `removing downloads never takes the only copy`() {
        record("mine")
        val store = PhoneClipStore(context, drive)
        val clip = store.with("mine")
        store.removeDownload(clip)
        store.removeAllDownloads()
        store.reload()
        Thread.sleep(300)
        assertTrue(folder.video("mine").exists())
        assertEquals("mine", store.with("mine").id)
        assertEquals(listOf("remove all"), drive.calls.filterNot { it.startsWith("upload") })
    }

    @Test fun `only what changed here on its way goes to Drive after it`() {
        record("mine")
        val store = PhoneClipStore(context, drive)
        val clip = store.with("mine")
        waitFor { "upload Phone Clip" in drive.calls }
        val edit = sampleEdit(trim = listOf(1.0, 5.0))
        store.saveEdit(clip, edit)
        store.setFavorite(listOf(clip), true)
        store.wait { state -> state.clips.any { it.id == "mine" && it.details?.edit == edit && it.favorite } }
        // The PC was quicker than this phone, and renamed it.
        drive.state.update { it.copy(clips = it.clips + sampleClip(sampleDetails("mine", "Renamed on the PC", "Mobile Legends", 1))) }
        waitFor { "cut mine" in drive.calls }
        assertTrue("${drive.calls}", "edit mine: Renamed on the PC, [], , true" in drive.calls)
    }

    @Test fun `a clip joined with another one that is only here keeps it, also on Drive`() {
        drive.state.value = StoreState(Account.None())
        record("mine")
        record("other", 2)
        val store = PhoneClipStore(context, drive)
        val (mine, other) = store.with("mine") to store.with("other")
        val edit = sampleEdit(parts = listOf(Part("other", 1.0, 3.0), Part("mine", 0.0, 5.0)))
        store.saveEdit(mine, edit)
        store.wait { state -> state.clips.any { it.id == "mine" && it.details?.edit == edit } }
        assertEquals(edit, folder.list().single { it.details.id == "mine" }.details.edit)
        assertEquals(listOf(Cut("other", 1000, 3000), Cut("mine", 0, 5000)), joinedOf(store.with("mine"), store.state.value.clips)!!.cuts)

        // The joined clip gets to Drive first. The PC waits for the other one.
        drive.state.value = StoreState(Account.Connected("player@example.com"))
        waitFor { drive.calls.count { it.startsWith("upload") } >= 2 }
        drive.state.update { it.copy(clips = listOf(sampleClip(sampleDetails("mine", "Phone Clip", "Mobile Legends", 1)))) }
        waitFor { "cut mine" in drive.calls }
        val there = store.wait { state -> state.clips.any { it.id == "mine" && !it.onlyHere && it.details?.edit == edit } }
        assertTrue(there.clips.single { it.id == other.id }.onlyHere)
        assertEquals(2, joinedOf(there.clips.single { it.id == "mine" }, there.clips)!!.cuts.size)
    }

    @Test fun `details change here, and deleting deletes`() {
        record("mine")
        val store = PhoneClipStore(context, drive)
        val clip = store.with("mine")
        store.edit(clip, "Savage", listOf("ranked"), "note", true)
        store.wait { state -> state.clips.any { it.heading == "Savage" && it.favorite } }
        store.addToAlbum(listOf(clip), "Best")
        store.addToAlbum(listOf(clip), "best")
        store.renameAlbum("BEST", "Top")
        store.wait { state -> state.clips.any { it.tags == listOf("ranked", "Top") } }
        store.addBookmark(clip, 900, "b")
        store.addBookmark(clip, 500)
        store.wait { state -> state.clips.any { it.details?.bookmarks == listOf(Bookmark(500), Bookmark(900, "b")) } }
        // Also after a restart.
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        assertEquals("Savage", PhoneClipStore(context, drive, scope).with("mine").heading)
        // Two at once never happens in the app, and this one could still write what's deleted below.
        runBlocking { scope.coroutineContext.job.cancelAndJoin() }

        store.delete(listOf(store.with("mine")), alsoFromPc = false)
        store.wait { state -> state.clips.none { it.id == "mine" } }
        assertEquals(emptyList<String>(), folder.folder.list()!!.toList())
        assertEquals(drive.calls.toString(), 0, drive.calls.count { it.startsWith("delete") })
    }

    @Test fun `what isn't finished isn't a clip, and goes`() {
        record("mine")
        folder.video("half").writeBytes(ByteArray(10))
        java.io.File(folder.folder, "other.part").writeBytes(ByteArray(10))
        java.io.File(folder.folder, "broken.json").writeText("{")
        assertEquals(listOf("mine"), folder.list().map { it.details.id })
        folder.tidy()
        assertEquals(setOf("mine.mp4", "mine.json", "broken.json"), folder.folder.list()!!.toSet())
        assertNull(PhoneClipStore(context, drive).with("mine").details!!.picture)
    }
}
