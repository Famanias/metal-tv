package io.github.famanias.metaltv

import android.net.Uri
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.BaseDataSource
import androidx.media3.datasource.DataSourceException
import androidx.media3.datasource.DataSpec
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.IOException
import java.io.InputStream
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.NoRouteToHostException
import java.net.ProtocolException
import java.net.SocketTimeoutException
import java.net.URL
import java.net.URLEncoder
import java.net.UnknownHostException
import java.security.MessageDigest
import java.util.UUID

const val GOOGLE = "https://www.googleapis.com"

/** [message] is a whole sentence for the user, in our own words: Google's answer can repeat what it was sent. */
class DriveError(override val message: String, val status: Int = 0) : IOException(message)

/** Only the user can fix it, by connecting again. */
class SignedOut : IOException("Connect Google Drive again.")

/** Why something didn't work, as a whole sentence for the user. */
fun sentence(e: Throwable): String = when (e) {
    is DriveError, is SignedOut -> e.message!!
    is UnknownHostException, is ConnectException, is NoRouteToHostException -> "There's no internet connection."
    is SocketTimeoutException -> "Google Drive didn't answer. Try again."
    else -> "The connection to Google Drive broke off. Try again."
}

@Serializable
data class RemoteFile(
    val id: String = "",
    val name: String = "",
    val size: String? = null,
    val md5Checksum: String? = null,
    val createdTime: String = "",
    val modifiedTime: String = "",
    val trashed: Boolean = false,
    val appProperties: Map<String, String> = emptyMap(),
)

/** A file for Drive. Ask for its [id] and save that first, so trying again never makes a second one. */
data class NewFile(val id: String, val name: String, val type: String, val properties: Map<String, String>, val parent: String)

@Serializable private class NewFileJson(
    val id: String? = null, val name: String, val mimeType: String, val parents: List<String>? = null, val appProperties: Map<String, String>,
)
@Serializable private class Properties(val appProperties: Map<String, String>)
@Serializable private class Permission(val role: String, val type: String, val allowFileDiscovery: Boolean)
@Serializable private class Trash(val trashed: Boolean)
@Serializable private class Ids(val ids: List<String>)
@Serializable private class FilePage(val nextPageToken: String? = null, val files: List<RemoteFile>)
@Serializable private class User(val permissionId: String, val emailAddress: String)
@Serializable private class Quota(val limit: String? = null, val usage: String? = null)
@Serializable private class AboutAnswer(val user: User, val storageQuota: Quota = Quota())

/** [id] is Google's own for the account, which stays the same if the address changes. */
data class About(val id: String, val email: String, val space: DriveSpace)

fun mediaAddress(base: String, id: String) = "$base/drive/v3/files/$id?alt=media"

/** What the phone needs from Drive. Everything here waits for the network, so never call it on the main thread. */
class DriveApi(
    private val base: String,
    private val onSignedOut: () -> Unit = {},
    /** Gives an access token, other than the one Google refused. */
    private val token: (refused: String?) -> String,
) {
    private val files = "$base/drive/v3/files"

    fun about(): About {
        val fields = encode("user(permissionId,emailAddress),storageQuota(limit,usage)")
        val it = json("$base/drive/v3/about?fields=$fields", AboutAnswer.serializer())
        val space = DriveSpace(it.storageQuota.usage?.toLongOrNull() ?: 0, it.storageQuota.limit?.toLongOrNull())
        return About(it.user.permissionId, it.user.emailAddress, space)
    }

    /**
     * Every file that the PC or a phone made, or only those of one clip. All of it or an exception,
     * never a part.
     */
    fun list(clip: String? = null): List<RemoteFile> {
        fun has(key: String, value: String) = "appProperties has { key='$key' and value='$value' }"
        val which = if (clip == null) "(${has("by", "pc")} or ${has("by", "phone")})" else has("clip", clip)
        val query = encode("$which and trashed=false")
        val address = "$files?q=$query&pageSize=1000&fields=${encode("nextPageToken,files($FILE)")}"
        val all = mutableListOf<RemoteFile>()
        var next: String? = null
        do {
            val page = json(address + (next?.let { "&pageToken=${encode(it)}" } ?: ""), FilePage.serializer())
            all += page.files
            next = page.nextPageToken
        } while (next != null)
        return all
    }

    /** Null if it was deleted. */
    fun file(id: String): RemoteFile? = try {
        json("$files/${encode(id)}?fields=${encode(FILE)}", RemoteFile.serializer()).takeUnless { it.trashed }
    } catch (e: DriveError) {
        if (e.status == 404) null else throw e
    }

    fun read(id: String): ByteArray = body(media(id))

    fun media(id: String) = mediaAddress(base, id)

    /** The links for a clip. They're in no other list, so that nobody takes them for clips. */
    fun links(clip: String): List<RemoteFile> {
        val query = encode("appProperties has { key='link' and value='$clip' } and trashed=false")
        return json("$files?q=$query&orderBy=createdTime desc&pageSize=100&fields=${encode("files($FILE)")}".replace(" ", "+"), FilePage.serializer()).files
    }

    /** Lets anyone who has the file's address watch it. */
    fun openToAll(id: String) {
        val anyone = googleJson.encodeToString(Permission("reader", "anyone", false)).encodeToByteArray()
        change("POST", "$files/${encode(id)}/permissions?fields=id", JSON, anyone).close()
    }

    /** For files to make. */
    fun newIds(count: Int): List<String> =
        json("$files/generateIds?count=$count&space=drive&fields=ids", Ids.serializer()).ids
            .also { if (it.size != count) throw unusable() }

    /** The app's own folder, which the PC uses too, or a new one. */
    fun folder(): String {
        val query = encode("appProperties has { key='metal' and value='folder' } and mimeType='$FOLDER' and trashed=false")
        // The oldest, so the answer stays the same if there are two.
        val found = json("$files?q=$query&orderBy=createdTime&pageSize=1&fields=${encode("files(id)")}", FilePage.serializer())
        found.files.firstOrNull()?.let { return it.id }
        val new = NewFileJson(name = "Metal TV", mimeType = FOLDER, appProperties = mapOf("metal" to "folder", "by" to "phone"))
        return change("POST", "$files?fields=id", JSON, googleJson.encodeToString(new).encodeToByteArray()).use {
            decode(it.inputStream.readBytes(), RemoteFile.serializer()).id
        }
    }

    /** Makes a small file, or replaces its name, properties and contents if it's there already. */
    fun putSmall(file: NewFile, contents: ByteArray) {
        fun send(method: String, address: String, about: NewFileJson) {
            val edge = "metaltv-${UUID.randomUUID()}"
            val body = ByteArrayOutputStream()
            body.write("--$edge\r\nContent-Type: $JSON\r\n\r\n${googleJson.encodeToString(about)}\r\n--$edge\r\nContent-Type: ${file.type}\r\n\r\n".encodeToByteArray())
            body.write(contents)
            body.write("\r\n--$edge--\r\n".encodeToByteArray())
            change(method, "$address?uploadType=multipart&fields=id", "multipart/related; boundary=$edge", body.toByteArray()).close()
        }
        val upload = "$base/upload/drive/v3/files"
        try {
            send("POST", upload, file.json(new = true))
        } catch (e: DriveError) {
            if (e.status != 409) throw e
            send("PATCH", "$upload/${encode(file.id)}", file.json(new = false))
        }
    }

    /** Changes only the properties named here. */
    fun setProperties(id: String, properties: Map<String, String>) =
        change("PATCH", "$files/${encode(id)}?fields=id", JSON, googleJson.encodeToString(Properties(properties)).encodeToByteArray()).close()

    /** Moves a file to Drive's trash, where the user can get it back for 30 days. Fine if it's gone already. */
    fun trash(id: String) = unlessGone {
        change("PATCH", "$files/${encode(id)}?fields=id", JSON, googleJson.encodeToString(Trash(true)).encodeToByteArray()).close()
    }

    /** Deletes a file for good. Fine if it's gone already. */
    fun delete(id: String) = unlessGone { change("DELETE", "$files/${encode(id)}?fields=id").close() }

    private fun unlessGone(what: () -> Unit) = try {
        what()
    } catch (e: DriveError) {
        if (e.status != 404) throw e else Unit
    }

    /**
     * Starts an upload and gives its address, which goes on working for a week and is as secret as a
     * password. [DriveError.status] is 409 if a file with this ID was made before.
     */
    fun startUpload(file: NewFile, size: Long): String {
        val extra = mapOf("X-Upload-Content-Type" to file.type, "X-Upload-Content-Length" to "$size")
        val about = googleJson.encodeToString(file.json(new = true)).encodeToByteArray()
        return change("POST", "$base/upload/drive/v3/files?uploadType=resumable&fields=id", JSON, about, extra).use {
            it.getHeaderField("Location")?.takeIf { address -> URL(address).protocol == URL(base).protocol } ?: throw unusable()
        }
    }

    /**
     * Sends what Drive doesn't have yet to an address from [startUpload]. [from] opens the file at a
     * position. [onProgress] gets the bytes that are there so far, and can throw to stop.
     * [DriveError.status] is 404 if Drive has let go of the unfinished upload.
     */
    fun upload(address: String, size: Long, from: (Long) -> InputStream, onProgress: (Long) -> Unit) {
        // The address works without a token, but signed out means no requests at all.
        signedIn { token(null) }
        var at = put(address, "bytes */$size", ByteArray(0), 0) ?: return
        onProgress(at)
        var broken = 0
        while (at < size) {
            // In pieces, so what a bad connection got through isn't lost.
            val piece = ByteArray(minOf(PIECE, size - at).toInt())
            from(at).use { DataInputStream(it).readFully(piece) }
            val next = put(address, "bytes $at-${at + piece.size - 1}/$size", piece, piece.size) { onProgress(at + it) }
            if (next == null) return onProgress(size)
            // Nothing of it was kept.
            if (next <= at && ++broken == 3) break
            at = next
        }
        throw unusable()
    }

    /** Where to go on, or null if Drive has everything. */
    private fun put(address: String, range: String, piece: ByteArray, size: Int, onSent: (Long) -> Unit = {}): Long? {
        val c = URL(address).openConnection() as HttpURLConnection
        try {
            c.requestMethod = "PUT"
            c.instanceFollowRedirects = false
            c.useCaches = false
            c.connectTimeout = 15_000
            c.readTimeout = 60_000
            c.doOutput = true
            c.setRequestProperty("Content-Range", range)
            c.setFixedLengthStreamingMode(size)
            c.outputStream.use {
                var sent = 0
                while (sent < size) {
                    val some = minOf(64 * 1024, size - sent)
                    it.write(piece, sent, some)
                    sent += some
                    onSent(sent.toLong())
                }
            }
            return when (c.responseCode) {
                in 200..299 -> null
                // Without a range, Drive has nothing yet.
                308 -> c.getHeaderField("Range")?.let { it.removePrefix("bytes=0-").toLongOrNull()?.plus(1) ?: throw unusable() } ?: 0
                // The address itself is the key here, not the sign-in. 400 is for a file of another size.
                400, 401 -> throw DriveError("Google Drive let go of an unfinished upload.", 404)
                else -> throw refusal(c)
            }
        } finally {
            c.disconnect()
        }
    }

    private fun NewFile.json(new: Boolean) =
        NewFileJson(id.takeIf { new }, name, type, listOf(parent).takeIf { new }, properties)

    /** A request that changes something. The caller closes the answer. */
    private fun change(
        method: String, address: String, type: String? = null, body: ByteArray? = null, extra: Map<String, String> = emptyMap(),
    ): Answer = Answer(ask { send(address, null, it, method, body, extra + (type?.let { t -> mapOf("Content-Type" to t) } ?: emptyMap())) })

    private class Answer(private val c: HttpURLConnection) : AutoCloseable {
        val inputStream: InputStream get() = c.inputStream
        fun getHeaderField(name: String): String? = c.getHeaderField(name)
        override fun close() = c.disconnect()
    }

    /**
     * An answer with contents, or 416 if there's nothing at [from]. 200 instead of 206 means it
     * starts at 0 after all. The caller disconnects it.
     */
    fun open(address: String, from: Long = 0, length: Long? = null): HttpURLConnection {
        val range = if (from == 0L && length == null) null else "bytes=$from-${length?.let { from + it - 1 } ?: ""}"
        return ask { send(address, range, it) }
    }

    /** Asks with a token, and once more with a new one if Google refuses it. */
    private fun ask(send: (token: String) -> HttpURLConnection): HttpURLConnection = signedIn {
        val first = token(null)
        var reply = send(first)
        if (reply.responseCode == 401) {
            reply.disconnect()
            reply = send(token(first))
        }
        if (reply.responseCode in 200..299 || reply.responseCode == 416) reply
        else try { throw refusal(reply) } finally { reply.disconnect() }
    }

    private fun <T> signedIn(what: () -> T): T = try {
        what()
    } catch (e: SignedOut) {
        onSignedOut()
        throw e
    }

    /** Follows redirects itself, so that no other host ever gets the token. */
    private fun send(
        address: String, range: String?, token: String,
        method: String = "GET", body: ByteArray? = null, headers: Map<String, String> = emptyMap(),
    ): HttpURLConnection {
        val home = URL(base)
        var url = URL(address)
        repeat(5) {
            val c = url.openConnection() as HttpURLConnection
            c.instanceFollowRedirects = false
            c.useCaches = false
            c.connectTimeout = 15_000
            c.readTimeout = 20_000
            // Compressed on the way, a video's size and ranges would be of something else.
            if (address.endsWith("alt=media")) c.setRequestProperty("Accept-Encoding", "identity")
            if (range != null) c.setRequestProperty("Range", range)
            if (url.protocol == home.protocol && url.authority == home.authority) c.setRequestProperty("Authorization", "Bearer $token")
            for ((name, value) in headers) c.setRequestProperty(name, value)
            try {
                c.setMethod(method)
                if (body != null) {
                    c.doOutput = true
                    c.setFixedLengthStreamingMode(body.size)
                    c.outputStream.use { it.write(body) }
                }
                if (method != "GET" || c.responseCode !in setOf(301, 302, 303, 307, 308)) return c
            } catch (e: IOException) {
                c.disconnect()
                throw e
            }
            val next = c.getHeaderField("Location")?.let { URL(url, it) }
            c.disconnect()
            if (next == null || next.protocol != home.protocol) throw unusable()
            url = next
        }
        throw unusable()
    }

    private fun body(address: String): ByteArray {
        val reply = open(address)
        return try {
            // Read to the end, the connection can be used again: hundreds of small files come this way.
            reply.inputStream.use { it.readBytes() }
        } catch (e: IOException) {
            reply.disconnect()
            throw e
        }
    }

    private fun <T> json(address: String, what: DeserializationStrategy<T>): T = decode(body(address), what)

    private fun <T> decode(answer: ByteArray, what: DeserializationStrategy<T>): T = try {
        googleJson.decodeFromString(what, answer.decodeToString())
    } catch (_: IllegalArgumentException) {
        throw unusable()
    }

    private fun refusal(reply: HttpURLConnection): IOException {
        val status = reply.responseCode
        val why = if (status == 403) reply.errorStream?.use { it.readBytes().decodeToString() }.orEmpty() else ""
        return when {
            // Signed in, but without access to Drive.
            status == 401 || "insufficientPermissions" in why -> SignedOut()
            "storageQuotaExceeded" in why -> DriveError("Google Drive is full.", FULL)
            status == 404 || status == 410 -> DriveError("This isn't on Google Drive anymore.", 404)
            status == 408 || status == 429 || status >= 500 || "LimitExceeded" in why ->
                DriveError("Google Drive is busy. Try again in a moment.", status)
            else -> DriveError("Google Drive doesn't allow this (HTTP $status).", status)
        }
    }

    private fun unusable() = DriveError("Google sent an answer that can't be used. Try again.")

    private fun encode(text: String) = URLEncoder.encode(text, "UTF-8")

    private companion object {
        const val FILE = "id,name,size,md5Checksum,createdTime,modifiedTime,trashed,appProperties"
        const val JSON = "application/json; charset=UTF-8"
        const val FOLDER = "application/vnd.google-apps.folder"
        /** Google wants a multiple of 256 KB. It's kept in memory while it's sent. */
        const val PIECE = 2L * 1024 * 1024
        val googleJson = Json { ignoreUnknownKeys = true; explicitNulls = false }
    }
}

/** [DriveError.status] when there's no room left on Drive, which Google says in its own way. */
const val FULL = 507

/** Android can send a PATCH. Java, where the tests run, can't, and Google also takes it this way. */
private fun HttpURLConnection.setMethod(method: String) = try {
    requestMethod = method
} catch (_: ProtocolException) {
    requestMethod = "POST"
    setRequestProperty("X-HTTP-Method-Override", method)
}

/** Lowercase hex, as Drive has it. */
fun MessageDigest.hex(): String = digest().joinToString("") { "%02x".format(it) }

fun md5(bytes: ByteArray): String = MessageDigest.getInstance("MD5").apply { update(bytes) }.hex()

/** Lets the player read a video on Drive. */
@UnstableApi
class DriveSource(private val api: () -> DriveApi) : BaseDataSource(/* isNetwork = */ true) {
    private var reply: HttpURLConnection? = null
    private var stream: InputStream? = null
    private var uri: Uri? = null

    override fun open(spec: DataSpec): Long {
        transferInitializing(spec)
        val length = spec.length.takeIf { it != C.LENGTH_UNSET.toLong() }
        val reply = api().open(spec.uri.toString(), spec.position, length).also { reply = it }
        uri = spec.uri
        if (reply.responseCode == 416) {
            // The player may ask for what comes after the last byte.
            val size = reply.getHeaderField("Content-Range")?.substringAfter("*/", "")?.toLongOrNull()
            if (size != spec.position) throw DataSourceException(PlaybackException.ERROR_CODE_IO_READ_POSITION_OUT_OF_RANGE)
            stream = ByteArray(0).inputStream()
            transferStarted(spec)
            return 0
        }
        if (spec.position > 0 && reply.responseCode != 206) throw IOException("Not the part that was asked for")
        stream = reply.inputStream
        transferStarted(spec)
        return length ?: reply.contentLengthLong
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        if (length == 0) return 0
        val got = stream!!.read(buffer, offset, length)
        if (got == -1) return C.RESULT_END_OF_INPUT
        bytesTransferred(got)
        return got
    }

    override fun getUri(): Uri? = uri

    override fun close() {
        val started = stream != null
        stream = null
        uri = null
        reply?.disconnect()
        reply = null
        if (started) transferEnded()
    }
}
