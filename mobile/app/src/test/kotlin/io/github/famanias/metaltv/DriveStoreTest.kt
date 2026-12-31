package io.github.famanias.metaltv

import android.app.job.JobScheduler
import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import androidx.media3.datasource.DataSpec
import androidx.test.core.app.ApplicationProvider
import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowNetworkCapabilities
import org.robolectric.shadows.ShadowSystemClock
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InterruptedIOException
import java.net.InetSocketAddress
import java.net.URLDecoder
import java.time.Duration
import java.time.Instant
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors

/** A Drive on this computer, with two files on a page. */
internal class PretendDrive {
    class Item(val kind: String, val clip: String, val bytes: ByteArray, val at: Instant, val by: String = "pc", val name: String = "x", val more: Map<String, String> = emptyMap())
    /** Files that anyone with the address can see. */
    val public = CopyOnWriteArrayList<String>()
    class Asked(val what: String, val token: String?, val range: String?)

    val files = ConcurrentHashMap<String, Item>()
    val asked = CopyOnWriteArrayList<Asked>()
    @Volatile var token = "token-1"
    @Volatile var account = "account-1"
    /** Answers in its own way, if it returns true. */
    @Volatile var instead: (HttpExchange) -> Boolean = { false }
    val trash = ConcurrentHashMap<String, Item>()
    /** An upload that isn't finished: its description, the size it will have, and what's there. */
    @Volatile var unfinished: Triple<JsonObject, Int, ByteArray>? = null
    /** Hang up after this many bytes of a piece, once. Google keeps whole blocks of 256 KB. */
    @Volatile var cutAt: Int? = null
    private var clock = Instant.parse("2026-12-23T07:00:00Z")

    private val server = HttpServer.create(InetSocketAddress("localhost", 0), 0).apply {
        executor = Executors.newCachedThreadPool()
        createContext("/") { x -> try { answer(x) } finally { x.close() } }
        start()
    }
    val base = "http://localhost:${server.address.port}"
    fun stop() = server.stop(0)
    fun count(part: String) = asked.count { part in it.what }

    fun put(id: String, kind: String, clip: String, bytes: ByteArray, by: String = "pc") {
        clock = clock.plusSeconds(60)
        files[id] = Item(kind, clip, bytes, clock, by)
    }

    private fun make(about: JsonObject, bytes: ByteArray, id: String = about["id"]!!.jsonPrimitive.content) {
        clock = clock.plusSeconds(60)
        val properties = about["appProperties"]!!.jsonObject.mapValues { it.value.jsonPrimitive.content }
        files[id] = Item(properties["metal"]!!, properties["clip"].orEmpty(), bytes, clock, properties["by"]!!, about["name"]!!.jsonPrimitive.content, properties - setOf("metal", "clip", "by"))
    }

    /** A whole clip, as the PC uploads it. */
    fun clip(id: String, title: String = "Title $id", picture: String? = "picture-$id", video: ByteArray = "video $id".toByteArray()) {
        put("video-$id", "clip", id, video)
        if (picture != null) put(picture, "picture", id, "picture $id".toByteArray())
        details(id, title, picture)
    }

    fun details(id: String, title: String, picture: String?, hidden: String = "", file: String = "details-$id") {
        val at = files["video-$id"]!!.at
        put(file, "details", id, """{"version":1,"id":"$id","title":"$title","game":"VALORANT","created_at":"$at",
            "duration_secs":30.0,"width":1920,"height":1080,"tracks":[],"tags":[],"note":"","favorite":false,"bookmarks":[],
            "edit":{"parts":[],"blur":[$hidden],"volumes":[],"trim":null},"edit_unreadable":false,"outdated_export":false,
            "picture":${picture?.let { "\"$it\"" }}}""".toByteArray())
    }

    fun handle(x: HttpExchange) = answer(x)

    private fun answer(x: HttpExchange) {
        val query = URLDecoder.decode(x.requestURI.rawQuery.orEmpty(), "UTF-8")
        asked += Asked("${x.requestURI.path}?$query", x.requestHeaders.getFirst("Authorization"), x.requestHeaders.getFirst("Range"))
        if (instead(x)) return
        if (x.requestURI.path == "/session") return session(x)
        if (x.requestHeaders.getFirst("Authorization") != "Bearer $token") return x.send(401, "{}")
        val id = x.requestURI.path.substringAfter("/files/", "")
        val file = files[id]
        if (id.endsWith("/permissions")) {
            val body = Json.parseToJsonElement(x.requestBody.readBytes().decodeToString()).jsonObject
            assertEquals("reader anyone false", listOf("role", "type", "allowFileDiscovery").joinToString(" ") { body[it]!!.jsonPrimitive.content })
            public += id.removeSuffix("/permissions")
            return x.send(200, """{"id":"anyoneWithLink"}""")
        }
        val method = x.requestHeaders.getFirst("X-HTTP-Method-Override") ?: x.requestMethod
        if (id == "generateIds") {
            val count = Regex("count=(\\d+)").find(query)!!.groupValues[1].toInt()
            return x.send(200, """{"ids":[${(1..count).joinToString { "\"new-${made++}\"" }}]}""")
        }
        if (method != "GET") return change(x, method, query, id, file)
        when {
            x.requestURI.path.endsWith("/about") -> x.send(200, """{"user":{"permissionId":"$account","emailAddress":"player@example.com"},
                "storageQuota":{"limit":"15000","usage":"900"}}""")
            id.isEmpty() -> {
                val clip = Regex("key='clip' and value='([^']+)'").find(query)?.groupValues?.get(1)
                val folder = "value='folder'" in query
                val link = Regex("key='link' and value='([^']+)'").find(query)?.groupValues?.get(1)
                val all = if (link != null) files.keys.filter { files[it]!!.more["link"] == link }.sortedByDescending { files[it]!!.at }
                else files.keys.filter { files[it]!!.kind != "link" }.filter { (files[it]!!.kind == "folder") == folder && (clip == null || files[it]!!.clip == clip) }.sorted()
                val from = Regex("pageToken=(\\d+)").find(query)?.groupValues?.get(1)?.toInt() ?: 0
                val next = if (from + 2 < all.size) "\"nextPageToken\":\"${from + 2}\"," else ""
                x.send(200, "{$next\"files\":[${all.drop(from).take(2).joinToString { describe(it) }}]}")
            }
            file == null -> x.send(404, "{}")
            "alt=media" in query -> {
                val from = x.requestHeaders.getFirst("Range")?.removePrefix("bytes=")?.substringBefore("-")?.toInt() ?: 0
                x.sendResponseHeaders(if (from > 0) 206 else 200, file.bytes.size - from.toLong())
                x.responseBody.write(file.bytes, from, file.bytes.size - from)
            }
            else -> x.send(200, describe(id))
        }
    }

    private var made = 1

    private fun change(x: HttpExchange, method: String, query: String, id: String, file: Item?) {
        val body = x.requestBody.readBytes()
        fun json(bytes: ByteArray) = Json.parseToJsonElement(bytes.decodeToString()).jsonObject
        when {
            "uploadType=resumable" in query -> {
                val about = json(body)
                if (about["id"]!!.jsonPrimitive.content in files.keys) return x.send(409, "{}")
                unfinished = Triple(about, x.requestHeaders.getFirst("X-Upload-Content-Length").toInt(), ByteArray(0))
                x.responseHeaders.add("Location", "$base/session?upload_id=secret")
                x.send(200, "")
            }
            "uploadType=multipart" in query -> {
                val edge = x.requestHeaders.getFirst("Content-Type").substringAfter("boundary=")
                val parts = body.toString(Charsets.ISO_8859_1).split("--$edge").map { it.substringAfter("\r\n\r\n").removeSuffix("\r\n").toByteArray(Charsets.ISO_8859_1) }
                val about = json(parts[1])
                if (method == "POST" && about["id"]!!.jsonPrimitive.content in files.keys) return x.send(409, "{}")
                if (method == "POST") make(about, parts[2]) else make(about, parts[2], id)
                x.send(200, "{}")
            }
            method == "POST" -> {
                make(json(body), ByteArray(0), "the-folder")
                x.send(200, """{"id":"the-folder"}""")
            }
            file == null -> x.send(404, "{}")
            method == "DELETE" -> { files.remove(id); x.sendResponseHeaders(204, -1) }
            else -> {
                val change = json(body)
                if (change["trashed"] != null) trash[id] = files.remove(id)!!
                change["appProperties"]?.jsonObject?.get("by")?.let { files[id] = Item(file.kind, file.clip, file.bytes, file.at, it.jsonPrimitive.content, file.name) }
                change["appProperties"]?.jsonObject?.minus("by")?.takeIf { it.isNotEmpty() }
                    ?.let { new -> files[id] = Item(file.kind, file.clip, file.bytes, file.at, file.by, file.name, file.more + new.mapValues { it.value.jsonPrimitive.content }) }
                x.send(200, "{}")
            }
        }
    }

    /** A piece of an upload, which needs no token. */
    private fun session(x: HttpExchange) {
        val (about, size, there) = unfinished ?: return x.send(404, "{}")
        val range = x.requestHeaders.getFirst("Content-Range").removePrefix("bytes ").substringBefore("/")
        if (range != "*") assertEquals("goes on where it stopped", there.size, range.substringBefore("-").toInt())
        val cut = cutAt.takeIf { range != "*" }
        var now = there + if (cut == null) x.requestBody.readBytes() else x.requestBody.readNBytes(cut)
        if (now.size < size) now = now.copyOf(now.size / 262_144 * 262_144)
        unfinished = Triple(about, size, now)
        if (cut != null) { cutAt = null; return }
        if (now.size == size) {
            unfinished = null
            make(about, now)
            return x.send(200, "{}")
        }
        if (now.isNotEmpty()) x.responseHeaders.add("Range", "bytes=0-${now.size - 1}")
        x.sendResponseHeaders(308, -1)
    }

    private fun describe(id: String) = files[id]!!.let {
        """{"id":"$id","name":"${it.name}","size":"${it.bytes.size}","md5Checksum":"${md5(it.bytes)}","createdTime":"${it.at}",
            "modifiedTime":"${it.at}","trashed":false,"appProperties":{"metal":"${it.kind}","by":"${it.by}","clip":"${it.clip}"${it.more.entries.joinToString("") { (k, v) -> ",\"$k\":\"$v\"" }}}}"""
    }
}

private fun HttpExchange.send(status: Int, text: String) {
    sendResponseHeaders(status, text.length.toLong())
    responseBody.write(text.toByteArray())
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
class DriveStoreTest {
    private val context: Context = ApplicationProvider.getApplicationContext()
    private val drive = PretendDrive()
    private val folder = File(context.noBackupFilesDir, "drive")

    /** What Google's part does: the same token until it's told that it was refused. */
    @Volatile private var given = "token-1"
    @Volatile private var signedOut = false
    private val refusals = CopyOnWriteArrayList<String>()
    private fun open() = DriveStore(context, drive.base) { email, refused ->
        assertEquals("player@example.com", email)
        if (signedOut) throw SignedOut()
        if (refused != null) {
            refusals += refused
            given = drive.token
        }
        given
    }

    private fun wifi(unmetered: Boolean?) {
        val manager = context.getSystemService(ConnectivityManager::class.java)
        if (unmetered == null) return shadowOf(manager).setDefaultNetworkActive(false).also {
            shadowOf(manager).setNetworkCapabilities(manager.activeNetwork, null)
        }
        val can = ShadowNetworkCapabilities.newInstance()
        if (unmetered) shadowOf(can).addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        shadowOf(manager).setNetworkCapabilities(manager.activeNetwork, can)
    }

    @Before fun start() = wifi(true)
    @After fun stop() = drive.stop()

    private fun wait(what: String, until: () -> Boolean) {
        val end = System.nanoTime() + 10_000_000_000
        while (!until()) {
            if (System.nanoTime() > end) throw AssertionError("Waited too long: $what")
            Thread.sleep(5)
        }
    }

    private fun DriveStore.settled() = apply { wait("refresh ${state.value}") { !state.value.refreshing } }
    private fun signedIn() = open().apply { runBlocking { signIn(drive.token) } }.settled()
    private fun DriveStore.clip(id: String) = state.value.clips.single { it.id == id }
    private fun DriveStore.again() {
        val before = drive.count("/about")
        refresh(byHand = true)
        wait("a new refresh") { drive.count("/about") > before }
        settled()
    }
    private fun DriveStore.end(id: String): Download {
        wait("download of $id") { state.value.downloads[id].let { it != null && it !is Download.Running } }
        return state.value.downloads[id]!!
    }
    private fun why(download: Download) = (download as Download.Failed).why

    @Test fun lists_joins_and_keeps() {
        drive.clip("a", "First")
        drive.clip("b", "Second")
        drive.put("video-c", "clip", "c", ByteArray(5))
        drive.put("lonely", "details", "d", ByteArray(5))
        drive.put("note", "change", "e", ByteArray(5), by = "phone")
        drive.put("older", "picture", "a", ByteArray(5))
        val store = signedIn()

        val now = store.state.value
        assertEquals(Account.Connected("player@example.com"), now.account)
        assertEquals(DriveSpace(900, 15000), now.space)
        assertNull(now.problem)
        assertEquals(listOf("c", "b", "a"), now.clips.map { it.id })
        assertEquals("First", store.clip("a").details!!.title)
        assertEquals(NoDetails.Missing, store.clip("c").noDetails)
        assertEquals("picture a", store.picture(store.clip("a"))!!.readText())
        assertNull(store.picture(store.clip("c")))
        assertTrue(drive.count("/files?") > 3) // pages
        assertEquals(0, drive.count("/older"))

        // Nothing has changed, so nothing small is fetched again.
        val small = drive.count("alt=media")
        store.again()
        assertEquals(small, drive.count("alt=media"))

        // The next start, in flight mode.
        drive.stop()
        val later = open()
        wait("the kept list") { later.state.value.account is Account.Connected }
        assertEquals(now.clips, later.state.value.clips)
        assertEquals("picture b", later.picture(later.clip("b"))!!.readText())
        later.refresh()
        wait("a problem") { later.state.value.problem != null }
        assertEquals("There's no internet connection.", later.state.value.problem)
        assertEquals(3, later.state.value.clips.size)
    }

    @Test fun makes_changes_and_deletes_files() {
        val api = DriveApi(drive.base) { "token-1" }
        assertEquals("the-folder", api.folder())
        assertEquals("the-folder", api.folder())
        assertEquals(1, drive.files.size)
        val (id) = api.newIds(2)
        val about = NewFile(id, "Ace é.json", "application/json", mapOf("metal" to "change", "by" to "phone"), "the-folder")
        api.putSmall(about, "first é".toByteArray())
        api.putSmall(about.copy(name = "New"), "second\r\n".toByteArray())
        assertEquals("second\r\n", api.read(id).decodeToString())
        val there = api.list().single()
        assertEquals("New", there.name)
        // One that isn't about a clip is in the list too.
        assertEquals(mapOf("metal" to "change", "by" to "phone", "clip" to ""), there.appProperties)
        api.setProperties(id, mapOf("by" to "pc"))
        assertEquals("pc", api.list().single().appProperties["by"])

        api.trash(id)
        api.trash(id)
        assertTrue(id in drive.trash.keys && id !in drive.files.keys)
        api.putSmall(about, ByteArray(1))
        api.delete(id)
        api.delete(id)
        assertEquals(setOf("the-folder"), drive.files.keys.toSet())
    }

    @Test fun a_broken_upload_goes_on_and_is_identical() {
        val api = DriveApi(drive.base) { "token-1" }
        val video = ByteArray(5_000_000) { (it * 7 + it / 256).toByte() }
        val about = NewFile("v", "a.mp4", "video/mp4", mapOf("metal" to "clip", "by" to "phone", "clip" to "a"), "f")
        fun from(at: Long) = ByteArrayInputStream(video, at.toInt(), video.size - at.toInt())
        val address = api.startUpload(about, video.size.toLong())
        // The user stops it in the second piece.
        assertThrows(InterruptedIOException::class.java) {
            api.upload(address, 5_000_000, ::from) { if (it > 2_200_000) throw InterruptedIOException() }
        }
        wait("the first piece") { drive.unfinished!!.third.size == 2_097_152 }
        // Then the line breaks.
        drive.cutAt = 600_000
        assertThrows(IOException::class.java) { api.upload(address, 5_000_000, ::from) {} }
        assertEquals(2_097_152 + 524_288, drive.unfinished!!.third.size)
        val progress = mutableListOf<Long>()
        api.upload(address, 5_000_000, ::from) { progress += it }
        assertEquals(2_621_440L, progress.first())
        assertEquals(5_000_000L, progress.last())
        assertArrayEquals(video, drive.files["v"]!!.bytes)

        assertEquals(409, assertThrows(DriveError::class.java) { api.startUpload(about, 5) }.status)
        assertEquals(404, assertThrows(DriveError::class.java) { api.upload(address, 5_000_000, ::from) {} }.status)
        drive.instead = { x -> x.send(403, """{"error":{"errors":[{"reason":"storageQuotaExceeded"}]}}"""); true }
        val full = assertThrows(DriveError::class.java) { api.startUpload(about, 5) }
        assertEquals(FULL to "Google Drive is full.", full.status to full.message)
    }

    @Test fun clips_that_a_phone_made_are_in_the_list() {
        drive.clip("a")
        drive.put("video-b", "clip", "b", ByteArray(5), by = "phone")
        drive.details("b", "From the phone", null)
        assertEquals("From the phone", signedIn().clip("b").details!!.title)
    }

    private fun changes() = drive.files.filterValues { it.kind == "change" }.map { metalJson.decodeFromString<Change>(it.value.bytes.decodeToString()) }.sortedBy { it.at }

    @Test fun a_change_shows_at_once_and_stays_until_the_pc_has_made_it() {
        drive.clip("a", "Old")
        val store = signedIn()
        store.edit(store.clip("a"), "New", listOf("best"), "Note", true)
        store.addBookmark(store.clip("a"), 1500, "Here")
        assertEquals(listOf("New", "Note", true), store.clip("a").details!!.run { listOf(title, note, favorite) })
        assertEquals(setOf("a"), store.state.value.waiting)
        wait("both changes on Drive") { changes().size == 2 }
        val (first, second) = changes()
        assertEquals(listOf("a") to "New", first.clips to first.title)
        assertEquals(listOf(Bookmark(1500, "Here")), second.bookmarks)
        assertTrue("the newest wins on the PC", first.at < second.at)
        val sent = drive.files.filterValues { it.kind == "change" }
        assertEquals(listOf("phone", "phone"), sent.values.map { it.by })
        assertEquals(listOf("a", "a"), sent.values.map { it.clip })

        // The PC is still off.
        store.again()
        assertEquals("New", store.clip("a").details!!.title)
        assertEquals("sent once", 2, changes().size)

        // Now it isn't. It writes the title in its own way, to tell the two apart.
        drive.details("a", "New from the PC", "picture-a")
        sent.keys.forEach(drive.files::remove)
        store.again()
        assertEquals("New from the PC", store.clip("a").details!!.title)
        assertEquals(emptySet<String>(), store.state.value.waiting)
    }

    @Test fun without_internet_a_change_waits_on_the_phone() {
        drive.clip("a")
        val store = signedIn()
        var online = false
        val refused = java.util.concurrent.atomic.AtomicInteger()
        drive.instead = { x -> if (!online) { x.send(503, "{}"); refused.incrementAndGet() }; !online }
        store.setFavorite(store.state.value.clips, true)
        store.setFavorite(store.state.value.clips, true)
        assertTrue(store.clip("a").favorite)
        // Or this one would still be trying beside the next one.
        wait("the first try") { refused.get() > 0 }

        // The app is closed and opened again.
        val later = open()
        wait("the kept list") { later.state.value.account is Account.Connected }
        assertTrue(later.clip("a").favorite)
        assertEquals(setOf("a"), later.state.value.waiting)
        online = true
        later.again()
        assertEquals(listOf(true), changes().map { it.favorite })
        assertTrue(later.clip("a").favorite)
    }

    @Test fun a_lost_answer_never_makes_a_second_change() {
        drive.clip("a")
        val store = signedIn()
        var lost = false
        drive.instead = { x ->
            // It arrives, but the phone never hears of it.
            if (!lost && "uploadType=multipart" in x.requestURI.query.orEmpty()) {
                lost = true
                drive.instead = { false }
                val quiet = object : HttpExchange() {
                    override fun getRequestHeaders() = x.requestHeaders
                    override fun getResponseHeaders() = x.responseHeaders
                    override fun getRequestURI() = x.requestURI
                    override fun getRequestMethod() = x.requestMethod
                    override fun getHttpContext() = x.httpContext
                    override fun close() {}
                    override fun getRequestBody() = x.requestBody
                    override fun getResponseBody() = java.io.ByteArrayOutputStream()
                    override fun sendResponseHeaders(status: Int, size: Long) {}
                    override fun getRemoteAddress() = x.remoteAddress
                    override fun getResponseCode() = 0
                    override fun getLocalAddress() = x.localAddress
                    override fun getProtocol() = x.protocol
                    override fun getAttribute(name: String) = x.getAttribute(name)
                    override fun setAttribute(name: String, value: Any?) = x.setAttribute(name, value)
                    override fun setStreams(i: java.io.InputStream?, o: java.io.OutputStream?) {}
                    override fun getPrincipal() = x.principal
                }
                drive.handle(quiet)
                x.send(503, "{}")
                true
            } else false
        }
        store.setFavorite(listOf(store.clip("a")), true)
        wait("the change") { changes().isNotEmpty() }
        store.again()
        assertEquals(1, changes().size)
    }

    @Test fun a_deleted_clip_goes_to_the_trash_and_the_pc_is_told_first() {
        drive.clip("a")
        drive.clip("b")
        val store = signedIn()
        store.download(store.clip("a"))
        store.end("a")
        val file = store.video(store.clip("a"))!!
        for (id in listOf("a", "b")) drive.files["link-$id"] = PretendDrive.Item("link", "", ByteArray(3), Instant.now(), "link", more = mapOf("link" to id))
        store.delete(listOf(store.clip("a")), alsoFromPc = true)
        assertEquals(listOf("b"), store.state.value.clips.map { it.id })
        wait("the trash") { drive.trash.keys == setOf("video-a", "details-a", "picture-a") }
        assertEquals("its public link doesn't work anymore", setOf("link-b"), drive.files.keys.filter { it.startsWith("link") }.toSet())
        assertEquals(DeleteFrom.DriveAndPc, changes().single().delete)
        val order = drive.asked.map { it.what }
        assertTrue(order.indexOfFirst { "multipart" in it } < order.indexOfFirst { it.startsWith("/drive/v3/files/video-a?fields") })
        wait("the download to go") { !file.exists() }
        store.again()
        assertEquals(listOf("b"), store.state.value.clips.map { it.id })
        assertNull(store.state.value.downloads["a"])
    }

    @Test fun an_album_can_be_filled_and_renamed_in_one_go() {
        drive.clip("a")
        drive.clip("b")
        val store = signedIn()
        store.addToAlbum(store.state.value.clips, "#Best  of")
        assertEquals(listOf("Best of"), albumsOf(store.state.value.clips))
        store.removeFromAlbum(listOf(store.clip("b")), "best OF")
        store.renameAlbum("Best of", "Clutches")
        assertEquals(listOf(emptyList(), listOf("Clutches")), store.state.value.clips.map { it.tags })
        wait("three changes") { changes().size == 3 }
        val renamed = changes().last()
        assertEquals("Best of", renamed.renamedAlbum)
        assertEquals(listOf("a") to listOf("Clutches"), renamed.clips to renamed.addTags)
        // More than one clip, so none is named on the file.
        assertTrue(drive.files.values.any { it.kind == "change" && it.clip == "" })
    }

    @Test fun a_change_from_before_the_app_was_installed_again_shows_too() {
        drive.clip("a", "Old")
        drive.put("c", "change", "a", """{"version":1,"at":"2026-12-30T09:00:00Z","clips":["a"],"title":"New"}""".toByteArray(), by = "phone")
        drive.put("d", "change", "a", """{"version":9,"at":"2026-12-30T09:00:01Z","clips":["a"],"title":"Newer"}""".toByteArray(), by = "phone")
        val store = signedIn()
        assertEquals("New", store.clip("a").details!!.title)
        assertEquals(setOf("a"), store.state.value.waiting)
    }

    @Test fun clips_without_details_can_only_be_deleted() {
        drive.put("video-c", "clip", "c", ByteArray(5))
        val store = signedIn()
        val clip = store.clip("c")
        store.edit(clip, "New", listOf("x"), "", true)
        store.setFavorite(listOf(clip), true)
        store.addToAlbum(listOf(clip), "x")
        store.addBookmark(clip, 5)
        assertEquals(emptySet<String>(), store.state.value.waiting)
        store.delete(listOf(clip), alsoFromPc = false)
        wait("the trash") { "video-c" in drive.trash.keys }
        assertEquals(DeleteFrom.Drive, changes().single().delete)
    }

    @Test fun the_newest_of_two_counts() {
        drive.clip("a", "Old")
        drive.details("a", "New", null, file = "details-2")
        drive.put("video-2", "clip", "a", ByteArray(9))
        val clip = signedIn().clip("a")
        assertEquals("New", clip.details!!.title)
        assertEquals("video-2", clip.videoId)
    }

    @Test fun an_edit_goes_to_the_pc_and_hides_the_picture_until_it_is_covered() {
        drive.clip("a")
        val store = signedIn()
        assertNotNull(store.picture(store.clip("a")))
        val box = HiddenBox(0.5f, 0.5f, 0.25f, 0.25f, during = listOf(2.0, 4.5), phone = true)
        val edit = Edit(listOf(Part("a", 1.0, 3.0), Part("a", 5.0, 8.0)), listOf(box), listOf(Volume("game", 1f, true, phone = true)), null, Crop(CropTo.Tall, 0.25f))
        store.saveEdit(store.clip("a"), edit)
        assertEquals(edit, store.clip("a").details!!.edit)
        assertNull("the PC's picture still shows it", store.picture(store.clip("a")))
        wait("the change on Drive") { changes().size == 1 }
        val sent = drive.files.values.single { it.kind == "change" }.bytes.decodeToString()
        // As the PC reads it, see `change_tests.rs`. An older PC leaves version 2 alone.
        for (part in listOf(""""version":2""", """"during":[2.0,4.5]""", """"shape":"tall"""", """"kind":"game"""", """"phone":true""")) assertTrue(sent, part in sent)

        store.saveEdit(store.clip("a"), edit)
        assertEquals("nothing is different", 1, changes().size)
        val again = open()
        wait("the list after a restart") { again.state.value.clips.isNotEmpty() }
        assertEquals("all of it is there after a restart", edit, again.clip("a").details!!.edit)
        assertEquals(5.0, again.clip("a").editedSecs, 0.001)
        store.setFavorite(listOf(store.clip("a")), true)
        wait("the star on Drive") { changes().size == 2 }
        assertEquals("a PC from before can do this", 1, changes().last().version)
    }

    @Test fun a_picture_that_is_no_longer_named_goes() {
        drive.clip("a")
        val store = signedIn()
        val before = store.clip("a")
        val file = store.picture(before)!!
        val count = store.state.value.pictures
        drive.details("a", "Title", null, """{"x":0.1,"y":0.1,"w":0.1,"h":0.1}""")
        store.again()
        assertNull(store.picture(before))
        assertNull(store.picture(store.clip("a")))
        assertFalse(file.exists())
        assertEquals(1, store.clip("a").details!!.edit!!.blur.size)
        assertTrue(store.state.value.pictures > count)

        // The PC puts the covered one in the same file.
        drive.put("picture-a", "picture", "a", "covered".toByteArray())
        drive.details("a", "Title", "picture-a")
        store.again()
        assertEquals("covered", store.picture(store.clip("a"))!!.readText())
        drive.put("picture-a", "picture", "a", "covered more".toByteArray())
        store.again()
        assertEquals("covered more", store.picture(store.clip("a"))!!.readText())
        assertEquals(1, File(folder, "pictures").list()!!.size)
    }

    @Test fun details_that_cannot_be_fetched_are_not_missing() {
        drive.clip("a", "Kept")
        val store = signedIn()
        drive.details("a", "Changed", "picture-a")
        drive.clip("b")
        drive.instead = { x -> (x.requestURI.path.contains("/details-")).also { if (it) x.send(500, "{}") } }
        store.again()
        assertEquals("Google Drive is busy. Try again in a moment.", store.state.value.problem)
        val kept = store.state.value.clips.single()
        assertEquals("Kept", kept.details!!.title)
        // It may hide something by now.
        assertTrue(kept.details.editUnreadable)
        assertNull(store.picture(kept))

        drive.instead = { false }
        store.again()
        assertNull(store.state.value.problem)
        assertEquals("Changed", store.clip("a").details!!.title)
        assertFalse(store.clip("a").details!!.editUnreadable)
        assertNotNull(store.clip("b").details)
    }

    @Test fun waits_between_refreshes_unless_the_last_one_failed() {
        val store = signedIn()
        store.refresh()
        Thread.sleep(100)
        assertEquals(2, drive.count("/about")) // one for signing in
        ShadowSystemClock.advanceBy(Duration.ofSeconds(31))
        drive.instead = { x -> x.send(503, ""); true }
        store.refresh()
        wait("a failure") { store.state.value.problem != null }
        drive.instead = { false }
        store.settled().refresh()
        wait("another try") { store.state.value.problem == null }
    }

    @Test fun a_refused_token_is_replaced_once() {
        drive.clip("a")
        val store = signedIn()
        val asked = drive.asked.size
        // Google hands out the old one until it's told.
        var given = "token-1"
        val api = DriveApi(drive.base) { refused -> if (refused != null) given = "token-2"; given }
        drive.token = "token-2"
        assertEquals("video a", api.read("video-a").decodeToString())
        assertEquals(listOf("Bearer token-1", "Bearer token-2"), drive.asked.drop(asked).map { it.token })

        var out = 0
        drive.token = "none"
        assertThrows(SignedOut::class.java) { DriveApi(drive.base, { out++ }) { "bad" }.read("video-a") }
        assertEquals(1, out)

        signedOut = true
        store.again2()
        assertEquals(Account.Expired("player@example.com"), store.state.value.account)
        assertEquals(1, store.state.value.clips.size)
        // The same account again repairs it.
        signedOut = false
        runBlocking { store.signIn(drive.token) }
        assertEquals(Account.Connected("player@example.com"), store.settled().state.value.account)
        assertEquals(1, store.state.value.clips.size)
    }

    private fun DriveStore.again2() {
        refresh(byHand = true)
        wait("expired") { state.value.account is Account.Expired }
        settled()
    }

    @Test fun goes_on_with_a_new_token_after_an_hour() {
        drive.clip("a")
        val store = signedIn()
        val clip = store.clip("a")
        drive.token = "token-2"
        assertEquals("video a", play(store, store.videoUri(clip)).decodeToString())
        drive.token = "token-3"
        store.download(clip)
        assertEquals(Download.Done(7), store.end("a"))
        drive.token = "token-4"
        store.again()
        assertEquals(Account.Connected("player@example.com"), store.state.value.account)
        assertEquals("token-1", refusals.first())
    }

    @Test fun a_slow_refresh_does_not_undo_what_latest_found() {
        drive.clip("a")
        val store = signedIn()
        val held = CountDownLatch(1)
        drive.instead = { x -> if (x.requestURI.path.endsWith("/about")) held.await(); false }
        val pages = drive.count("pageToken")
        store.refresh(byHand = true)
        wait("the list") { drive.count("pageToken") > pages }
        Thread.sleep(100)
        drive.details("a", "Title", null, """{"x":0.1,"y":0.1,"w":0.1,"h":0.1}""")
        runBlocking { store.latest(store.clip("a")) }
        held.countDown()
        store.settled()
        assertEquals(1, store.clip("a").details!!.edit!!.blur.size)
        assertNull(store.picture(store.clip("a")))
    }

    @Test fun another_account_shows_nothing_of_the_old_one() {
        drive.clip("a")
        val store = signedIn()
        store.download(store.clip("a"))
        assertEquals(Download.Done(7), store.end("a"))
        val old = store.clip("a")
        drive.account = "account-2"
        drive.files.clear()
        runBlocking { store.signIn(drive.token) }
        store.settled()
        assertEquals(emptyList<Clip>(), store.state.value.clips)
        assertEquals(emptyMap<String, Download>(), store.state.value.downloads)
        assertNull(store.picture(old))
        assertNull(store.video(old))
        assertEquals(listOf("library.json"), folder.list()!!.toList())

        store.disconnect()
        assertEquals(Account.None(), store.state.value.account)
        wait("deleting") { !folder.exists() }
        val next = open()
        wait("the start") { next.state.value.account !is Account.Loading }
        assertEquals(Account.None(), next.state.value.account)
    }

    @Test fun a_broken_list_starts_over() {
        folder.mkdirs()
        File(folder, "library.json").writeText("""{"account":"x","clips":[""")
        val store = open()
        wait("the start") { store.state.value.account !is Account.Loading }
        assertEquals(Account.None(), store.state.value.account)
        assertFalse(folder.exists())
    }

    @Test fun downloads_resumes_and_checks() {
        val video = ByteArray(300_000) { (it * 7).toByte() }
        drive.clip("a", video = video)
        val store = signedIn()
        val clip = store.clip("a")
        // The line breaks after a third.
        drive.instead = { x ->
            x.requestURI.path.endsWith("/video-a").also {
                if (it) { x.sendResponseHeaders(200, 300_000); x.responseBody.write(video, 0, 100_000); x.responseBody.flush() }
            }
        }
        store.download(clip)
        assertEquals("The connection to Google Drive broke off. Try again.", why(store.end("a")))
        assertNull(store.video(clip))
        val part = File(folder, "videos/video-a.part")
        assertTrue(part.length() in 1..100_000)

        drive.instead = { false }
        val from = part.length()
        store.download(clip)
        assertEquals(Download.Done(300_000), store.end("a"))
        assertEquals("bytes=$from-", drive.asked.last().range)
        assertArrayEquals(video, store.video(clip)!!.readBytes())
        assertEquals("file", store.videoUri(clip).scheme)
        assertFalse(part.exists())
        // Played without asking Drive.
        val asked = drive.asked.size
        assertArrayEquals(video, play(store, store.videoUri(clip)))
        assertEquals(asked, drive.asked.size)

        // It's there after a restart, and stays when the clip is gone from Drive until it's removed.
        val next = open()
        wait("the kept list") { next.state.value.account is Account.Connected }
        assertEquals(mapOf("a" to Download.Done(300_000)), next.state.value.downloads)
        drive.files.clear()
        next.again()
        assertArrayEquals(video, next.video(next.clip("a"))!!.readBytes())
        next.removeDownload(clip)
        wait("removing") { next.state.value.clips.isEmpty() }
        assertEquals(0, File(folder, "videos").list()!!.size)
    }

    @Test fun a_damaged_download_is_not_kept() {
        drive.clip("a")
        val store = signedIn()
        drive.instead = { x -> x.requestURI.path.endsWith("/video-a").also { if (it) x.send(200, "VIDEO A") } }
        store.download(store.clip("a"))
        assertEquals("The download came out damaged. Try again.", why(store.end("a")))
        assertEquals(0, File(folder, "videos").list()!!.size)
    }

    @Test fun downloads_only_on_wifi() {
        val video = ByteArray(400_000)
        drive.clip("a", video = video)
        val store = signedIn()
        val clip = store.clip("a")
        val wait = "Downloads wait for Wi-Fi. Connect to it, or turn off \"Use only Wi-Fi\" in Settings."
        wifi(false)
        store.download(clip)
        assertEquals(wait, why(store.end("a")))
        assertEquals(0, drive.count("/video-a"))

        // Wi-Fi is lost halfway.
        wifi(true)
        drive.instead = { x ->
            x.requestURI.path.endsWith("/video-a").also {
                if (it) {
                    x.sendResponseHeaders(200, 400_000)
                    x.responseBody.write(video, 0, 200_000)
                    x.responseBody.flush()
                    wait("the first half") { File(folder, "videos/video-a.part").length() == 200_000L }
                    wifi(false)
                    ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
                    try { x.responseBody.write(video, 0, 200_000) } catch (_: IOException) { }
                }
            }
        }
        store.download(clip)
        assertEquals(wait, why(store.end("a")))
        assertTrue(File(folder, "videos/video-a.part").length() < 400_000)
        assertNull(store.video(clip))

        drive.instead = { false }
        store.setWifiOnly(false)
        store.download(clip)
        assertEquals(Download.Done(400_000), store.end("a"))
    }

    @Test fun a_canceled_download_leaves_nothing() {
        drive.clip("a")
        drive.clip("b")
        val store = signedIn()
        val held = CountDownLatch(1)
        drive.instead = { x ->
            if (x.requestURI.path.endsWith("/video-a")) held.await()
            false
        }
        store.download(store.clip("a"))
        store.download(store.clip("b"))
        assertEquals(Download.Running(0f), store.state.value.downloads["b"])
        wait("the start") { drive.count("/video-a") == 1 }
        store.cancelDownload(store.clip("a"))
        assertNull(store.state.value.downloads["a"])
        held.countDown()
        assertEquals(Download.Done(7), store.end("b"))
        wait("deleting") { File(folder, "videos").list()!!.toList() == listOf("video-b.mp4") }
        assertNull(store.state.value.downloads["a"])
    }

    @Test fun latest_asks_drive_every_time() = runBlocking {
        drive.clip("a", "Before")
        drive.put("video-c", "clip", "c", ByteArray(5))
        val store = signedIn()
        val clip = store.clip("a")
        val bare = store.clip("c")
        drive.details("a", "After", null, """{"x":0.1,"y":0.1,"w":0.1,"h":0.1}""")
        val now = store.latest(clip)
        assertEquals(1, now.details!!.edit!!.blur.size)
        assertEquals(now, store.clip("a"))
        assertNull(store.picture(clip))

        // There weren't any details before.
        assertEquals(NoDetails.Missing, store.latest(bare).noDetails)
        drive.details("c", "Found", null, """{"x":0.1,"y":0.1,"w":0.1,"h":0.1}""")
        assertEquals("Found", store.latest(bare).details!!.title)

        drive.files.remove("video-a")
        assertThrows(IOException::class.java) { runBlocking { store.latest(clip) } }
        drive.instead = { x -> x.requestURI.path.contains("/details-").also { if (it) x.send(500, "") } }
        assertThrows(IOException::class.java) { runBlocking { store.latest(bare) } }
        drive.stop()
        val offline = assertThrows(IOException::class.java) { runBlocking { store.latest(bare) } }
        assertEquals("There's no internet connection.", offline.message)
    }

    private fun video(name: String, bytes: ByteArray): NewVideo {
        val file = File(context.filesDir, "$name.mp4").apply { writeBytes(bytes) }
        return NewVideo(
            Uri.fromFile(file).toString(), "Triple / $name", "Mobile Legends", listOf("ranked"), "2026-12-29T20:00:00Z", 38.0, 1600, 720,
            tracks = listOf(Track("mix", 0)), id = name,
        )
    }
    private fun DriveStore.waits(id: String, what: UploadState) =
        try { wait("$what") { state.value.uploads.find { it.id == id }?.state == what } }
        catch (e: AssertionError) { throw AssertionError("${e.message}, not ${state.value.uploads}") }

    @Test fun uploads_a_video_once() {
        val store = signedIn()
        val bytes = ByteArray(3_000_000) { (it * 7).toByte() }
        store.upload(video("p1", bytes))
        wait("the clip") { store.state.value.clips.isNotEmpty() && store.state.value.uploads.isEmpty() }
        val clip = store.clip("p1")
        assertEquals("Triple / p1", clip.heading)
        assertEquals("Triple _ p1.mp4", clip.fileName)
        assertEquals(listOf("ranked"), clip.tags)
        assertNull(notShareable(clip))
        assertArrayEquals(bytes, drive.files[clip.videoId]!!.bytes)
        assertTrue(drive.files.values.all { it.by == "phone" })
        // The details are there first, because the PC starts as soon as it sees the video.
        assertTrue(drive.files.values.single { it.kind == "details" }.at < drive.files[clip.videoId]!!.at)

        // Again, also after the clip was taken over by the PC.
        store.upload(video("p1", bytes))
        store.again()
        assertEquals(1, store.state.value.clips.size)
        assertEquals(1, drive.files.values.count { it.kind == "clip" })
        assertFalse(File(folder, "uploads.json").exists())
        assertTrue(File(context.filesDir, "p1.mp4").exists())
    }

    @Test fun an_upload_waits_for_wifi_and_goes_on_after_a_restart() {
        val store = signedIn()
        wifi(false)
        val bytes = ByteArray(5_000_000) { (it * 7).toByte() }
        store.upload(video("p1", bytes))
        store.waits("p1", UploadState.Waiting("Waiting for Wi-Fi"))
        val job = context.getSystemService(JobScheduler::class.java).allPendingJobs.single()
        assertTrue(job.isPersisted)
        assertEquals(0, drive.files.size)

        // Wi-Fi is there, and lost again in the second piece.
        wifi(true)
        drive.cutAt = null
        drive.instead = { x ->
            if (x.requestURI.path == "/session" && x.requestHeaders.getFirst("Content-Range").startsWith("bytes 2097152-")) wifi(false)
            false
        }
        store.refresh()
        // The second piece may have been on its way as a whole already.
        wait("a break") { drive.unfinished?.third?.size in setOf(2_097_152, 4_194_304) && store.state.value.uploads.single().state is UploadState.Waiting }
        drive.instead = { false }
        wifi(true)

        val next = open()
        wait("the clip") { next.state.value.clips.any { it.id == "p1" } && next.state.value.uploads.isEmpty() }
        assertArrayEquals(bytes, drive.files[next.clip("p1").videoId]!!.bytes)
        assertEquals(1, drive.count("uploadType=resumable"))
    }

    @Test fun a_lost_answer_does_not_make_a_second_video() {
        val store = signedIn()
        // It arrives, but the phone doesn't hear it.
        var lost = false
        drive.instead = { x ->
            if (!lost && x.requestURI.path.startsWith("/drive/v3/files/new-") && x.requestMethod == "GET") { lost = true; x.send(500, "{}"); true } else false
        }
        store.upload(video("p1", ByteArray(1000) { 5 }))
        store.waits("p1", UploadState.Waiting("Waiting for Google Drive"))
        ShadowSystemClock.advanceBy(Duration.ofSeconds(31))
        runBlocking { assertFalse(store.finishUploads()) }
        assertEquals(1, drive.files.values.count { it.kind == "clip" })
        assertEquals(listOf("p1"), store.state.value.clips.map { it.id })
    }

    @Test fun an_upload_that_needs_the_user_holds_up_no_other() {
        val store = signedIn()
        val gone = video("gone", ByteArray(10))
        File(context.filesDir, "gone.mp4").delete()
        store.upload(gone)
        store.waits("gone", UploadState.Failed("This video isn't on this phone anymore, or Metal TV can't open it."))
        store.upload(video("p1", ByteArray(10)))
        wait("the other") { store.state.value.clips.any { it.id == "p1" } }

        drive.instead = { x -> ("uploadType=resumable" in x.requestURI.query.orEmpty()).also { if (it) { x.requestBody.readBytes(); x.send(403, """{"reason":"storageQuotaExceeded"}""") } } }
        store.upload(video("p2", ByteArray(10)))
        store.waits("p2", UploadState.Failed("Google Drive is full. Make room there, then try again."))
        assertEquals(setOf("p1"), store.state.value.clips.map { it.id }.toSet())
        drive.instead = { false }
        store.retryUpload("p2")
        wait("the retry") { store.state.value.clips.any { it.id == "p2" } }

        store.cancelUpload("gone")
        wait("an empty list") { store.state.value.uploads.isEmpty() }
    }

    @Test fun a_canceled_upload_leaves_nothing() {
        val store = signedIn()
        val held = CountDownLatch(1)
        drive.instead = { x -> if (x.requestURI.path == "/session") held.await(); false }
        store.upload(video("p1", ByteArray(3_000_000)))
        wait("the start") { drive.count("/session") > 0 }
        store.cancelUpload("p1")
        wait("canceling") { store.state.value.uploads.isEmpty() }
        held.countDown()
        wait("deleting") { drive.files.values.all { it.kind == "folder" } }
        Thread.sleep(200)
        assertTrue(drive.files.values.none { it.kind == "clip" })
        assertEquals(emptyList<Clip>(), store.state.value.clips)
    }

    @Test fun a_link_is_public_replaced_and_turned_off() = runBlocking {
        drive.clip("a", "What: a/clip?")
        val store = signedIn()
        val clip = store.clip("a")
        val video = File(context.cacheDir, "made.mp4").apply { writeBytes(ByteArray(300_000) { it.toByte() }) }
        assertNull(store.shareLink(clip))
        val progress = CopyOnWriteArrayList<Float>()
        val link = store.makeShareLink(clip, video, "one") { progress += it }
        val id = drive.public.single()
        assertEquals(ShareLink("https://drive.google.com/file/d/$id/view", "one"), link)
        assertEquals(link, store.shareLink(clip))
        assertEquals("What_ a_clip_.mp4", drive.files[id]!!.name)
        assertEquals("link", drive.files[id]!!.by) // Neither the phone's list nor the PC asks for these.
        assertEquals(1f, progress.last())

        val new = store.makeShareLink(clip, video, "two") {}
        assertEquals(new, store.shareLink(clip))
        assertFalse(id in drive.files.keys)
        store.removeShareLink(clip)
        assertNull(store.shareLink(clip))
        assertTrue(drive.files.keys.none { drive.files[it]!!.kind == "link" })

        // Refused halfway: nothing stays behind that looks like a link.
        drive.instead = { x -> ("/permissions" in x.requestURI.path).also { if (it) x.send(403, "{}") } }
        val refused = try { store.makeShareLink(clip, video, "three") {}; null } catch (e: DriveError) { e.message }
        assertEquals("This Google account isn't allowed to share a link with everyone.", refused)
        assertTrue(drive.files.keys.none { drive.files[it]!!.kind == "link" })
        assertEquals(listOf("a"), store.also { it.again() }.state.value.clips.map { it.id })
    }

    private fun play(store: DriveStore, uri: Uri, from: Long = 0): ByteArray {
        val source = store.playerSource.createDataSource()
        source.open(DataSpec(uri, from, androidx.media3.common.C.LENGTH_UNSET.toLong()))
        try {
            val all = java.io.ByteArrayOutputStream()
            val buffer = ByteArray(1000)
            while (true) {
                val got = source.read(buffer, 0, buffer.size)
                if (got == -1) return all.toByteArray()
                all.write(buffer, 0, got)
            }
        } finally {
            source.close()
        }
    }

    @Test fun streams_and_never_gives_the_token_to_another_host() {
        drive.clip("a")
        val store = signedIn()
        val uri = store.videoUri(store.clip("a"))
        assertEquals("video a", play(store, uri).decodeToString())
        assertEquals("deo a", play(store, uri, 2).decodeToString())

        val other = PretendDrive()
        try {
            other.instead = { x -> x.send(200, "elsewhere"); true }
            drive.instead = { x ->
                x.requestURI.path.endsWith("/video-a").also {
                    if (it) { x.responseHeaders.add("Location", "${other.base}/x"); x.sendResponseHeaders(302, -1) }
                }
            }
            assertEquals("elsewhere", play(store, uri).decodeToString())
            assertEquals("elsewhere", play(store, Uri.parse("${other.base}/y")).decodeToString())
            assertEquals(2, other.asked.size)
            assertTrue(other.asked.all { it.token == null })
        } finally {
            other.stop()
        }

        // Google's own address, signed out: no request without a token.
        store.disconnect()
        assertThrows(IOException::class.java) { play(store, uri) }
    }
}
