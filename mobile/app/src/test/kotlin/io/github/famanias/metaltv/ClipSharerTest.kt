package io.github.famanias.metaltv

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.Job
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import android.os.Looper
import java.io.File
import java.net.URL

private const val HOOK = "https://discord.com/api/webhooks/123/abc-DEF_9"

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
class ClipSharerTest {
    private val context: Context = ApplicationProvider.getApplicationContext()
    private val clip = sampleClips[0]
    private val muted = edited(sampleEdit(blur = listOf(HiddenBox(0.1f, 0.1f, 0.1f, 0.1f)), volumes = listOf(Volume("mic", 1f, true))))
    private val store = SampleStore().also { it.set(clip, Download.Done(1)) }
    private val scope = CoroutineScope(Dispatchers.Main + Job())
    private val opened = mutableListOf<Intent>()
    private val made = mutableListOf<Movie>()
    private val posted = mutableListOf<String>()
    private var whileMaking: suspend () -> Unit = {}
    private var discordSays: Exception? = null
    private var what: ShareWhat = ShareWhat.Saved(clip)
    private val sharer by lazy {
        ClipSharer(context, store, what, scope, { opened += it; true }, { movie, _, to, _, _ ->
            made += movie
            to.writeText("video ${made.size}")
            whileMaking()
        }, { to, video, title, _ ->
            discordSays?.let { throw it }
            posted += "$to ${video.readText()} $title"
        })
    }

    private fun edited(edit: Edit?) = clip.copy(details = clip.details!!.copy(edit = edit))

    private fun share(to: ShareTo) {
        sharer.share(to)
        settle()
    }

    private fun settle() {
        val end = System.nanoTime() + 5_000_000_000
        do { shadowOf(Looper.getMainLooper()).idle(); Thread.sleep(5) } while (sharer.state.work != null && System.nanoTime() < end)
    }

    @After fun stop() {
        scope.coroutineContext[Job]!!.cancel()
        // It keeps the folders of the first test it sees, and every test has its own.
        val kept = FileProvider::class.java.getDeclaredField("sCache").apply { isAccessible = true }.get(null) as MutableMap<*, *>
        kept.clear()
    }

    @Test fun another_app_gets_the_made_video_and_not_the_original() {
        store.now = { muted }
        share(ShareTo.MoreApps)
        val send = opened.single().getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
        val uri = send.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)!!
        assertTrue("$uri", uri.path!!.startsWith("/shared/"))
        assertEquals("video 1", context.contentResolver.openInputStream(uri)!!.reader().readText())
        val piece = made.single().pieces.single()
        assertEquals(listOf(Sound(1)), piece.sounds)
        assertEquals(1, piece.hidden.size)
        assertEquals(Uri.fromFile(store.video(clip)).toString(), piece.video)
        // Another app gets the same one, without making it again.
        share(ShareTo.MoreApps)
        assertEquals(2, opened.size)
        assertEquals(1, made.size)
        sharer.choose(Quality(720))
        share(ShareTo.MoreApps)
        assertEquals(2, made.size)
    }

    @Test fun what_is_hidden_while_it_is_made_is_hidden_in_what_is_shared() {
        whileMaking = { store.now = { muted } }
        share(ShareTo.MoreApps)
        assertEquals(listOf(0, 1), made.map { it.pieces.single().hidden.size })
        assertEquals(1, opened.size)
    }

    @Test fun unknown_edits_and_no_internet_share_nothing() {
        store.now = { edited(null) }
        share(ShareTo.MoreApps)
        assertEquals(NotShareable.Unreadable.why, sharer.state.problem)
        store.now = null
        share(ShareTo.Link)
        assertNotNull(sharer.state.problem)
        assertTrue(made.isEmpty() && opened.isEmpty())
    }

    @Test fun cancel_stops_it() {
        whileMaking = { awaitCancellation() }
        sharer.share(ShareTo.MoreApps)
        val end = System.nanoTime() + 5_000_000_000
        while (made.isEmpty() && System.nanoTime() < end) { shadowOf(Looper.getMainLooper()).idle(); Thread.sleep(5) }
        sharer.cancel()
        settle()
        assertNull(sharer.state.work)
        assertNull(sharer.state.problem)
        whileMaking = {}
        share(ShareTo.MoreApps)
        assertEquals(1, opened.size)
        assertEquals(2, made.size)
    }

    @Test fun discord_asks_for_its_address_once() {
        share(ShareTo.Discord)
        assertTrue(sharer.state.asksWebhook)
        sharer.setWebhook("https://example.com/api/webhooks/123/abc")
        assertEquals(NOT_A_WEBHOOK, sharer.state.problem)
        sharer.setWebhook(" $HOOK ")
        settle()
        assertEquals("Posted to Discord.", sharer.state.message)
        share(ShareTo.Discord)
        assertEquals(List(2) { "$HOOK video 1 Ascent 1v4 Clutch" }, posted)

        discordSays = DiscordError("Gone.", badAddress = true)
        share(ShareTo.Discord)
        assertTrue(sharer.state.asksWebhook)
        assertEquals("Gone.", sharer.state.problem)
        assertFalse(File(context.noBackupFilesDir, "drive/webhook").exists())
    }

    @Test fun a_link_is_made_once_and_again_after_a_change() {
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        share(ShareTo.Link)
        assertTrue(sharer.state.linkOn)
        assertEquals("https://drive.google.com/file/d/new/view", clipboard.primaryClip!!.getItemAt(0).text)
        share(ShareTo.Link)
        assertEquals(listOf("link video 1"), store.calls.filter { "link" in it })
        store.now = { muted }
        share(ShareTo.Link)
        assertEquals(listOf("link video 1", "link video 2"), store.calls.filter { "link" in it })
        sharer.turnOffLink()
        settle()
        assertFalse(sharer.state.linkOn)
        assertNull(store.link)
    }

    @Test fun a_new_video_can_be_added_to_the_library() {
        store.now = { if (it.id == clip.id) muted else it }
        val other = sampleClips[1]
        store.set(other, Download.Done(1))
        what = ShareWhat.NewVideo("n", newVideo(listOf(Cut(clip.id, 0, 5000), Cut(other.id, 1000, 3000)), store.state.value.clips), "Both")
        assertTrue(ShareTo.Library in sharer.state.available && ShareTo.Link !in sharer.state.available)
        share(ShareTo.MoreApps)
        // The clip was changed on the PC after the editor had opened.
        assertEquals(listOf(1, 0), made.single().pieces.map { it.hidden.size })
        assertEquals(listOf(listOf(Sound(1)), listOf(Sound(0))), made.single().pieces.map { it.sounds })
        val file = File(context.noBackupFilesDir, "drive/shared").listFiles()!!.single()
        org.robolectric.shadows.ShadowMediaMetadataRetriever.addException(org.robolectric.shadows.util.DataSource.toDataSource(context, Uri.fromFile(file)), IllegalArgumentException())
        share(ShareTo.Library)
        assertNotNull("not a video", sharer.state.problem)
        assertTrue(store.calls.none { "upload" in it })
        // While it's uploading, making another one leaves it alone.
        store.state.value = store.state.value.copy(uploads = listOf(Upload(file.nameWithoutExtension, "Both", "", UploadState.Running(0f))))
        sharer.choose(Quality(720))
        share(ShareTo.MoreApps)
        assertTrue(file.exists())
        assertEquals(2, file.parentFile!!.list()!!.size)
    }

    @Test fun a_finished_video_waits_for_a_user_who_left() {
        val states = mutableListOf<ShareState>()
        sharer.onState = { states += it }
        sharer.open = { false }
        share(ShareTo.MoreApps)
        assertEquals("Your video is ready. Choose where it goes again.", sharer.state.message)
        assertTrue(states.any { it.work?.what == "Making the video" })
        assertNull(states.last().work)
    }

    @Test fun only_discords_own_addresses_are_taken() {
        assertEquals(URL(HOOK), webhookOf("$HOOK/"))
        assertEquals(URL("https://ptb.discord.com/api/v10/webhooks/1/a"), webhookOf("https://ptb.discord.com/api/v10/webhooks/1/a?wait=true"))
        for (other in listOf(
            "", "abc", HOOK.replace("https", "http"), HOOK.replace("discord.com", "discord.com.evil.org"), HOOK.replace("discord.com", "evildiscord.com"),
            HOOK.replace("discord.com", "discord.com@evil.org"), "https://discord.com/api/webhooks/123", "https://discord.com/api/webhooks/abc/def", HOOK.replace(".com", ".com:8443"),
        )) assertNull(other, webhookOf(other))
    }
}
