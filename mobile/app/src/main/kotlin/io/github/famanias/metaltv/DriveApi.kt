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
import kotlinx.serialization.json.Json
import java.io.IOException
import java.io.InputStream
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.URL
import java.net.URLEncoder
import java.net.UnknownHostException
import java.security.MessageDigest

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

    /** Every file of the PC's, or only those of one clip. All of it or an exception, never a part. */
    fun list(clip: String? = null): List<RemoteFile> {
        val (key, value) = if (clip == null) "by" to "pc" else "clip" to clip
        val query = encode("appProperties has { key='$key' and value='$value' } and trashed=false")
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

    /**
     * An answer with contents, or 416 if there's nothing at [from]. 200 instead of 206 means it
     * starts at 0 after all. The caller disconnects it.
     */
    fun open(address: String, from: Long = 0, length: Long? = null): HttpURLConnection {
        val range = if (from == 0L && length == null) null else "bytes=$from-${length?.let { from + it - 1 } ?: ""}"
        try {
            val first = token(null)
            var reply = send(address, range, first)
            if (reply.responseCode == 401) {
                reply.disconnect()
                reply = send(address, range, token(first))
            }
            if (reply.responseCode in 200..299 || reply.responseCode == 416) return reply
            try { throw refusal(reply) } finally { reply.disconnect() }
        } catch (e: SignedOut) {
            onSignedOut()
            throw e
        }
    }

    /** Follows redirects itself, so that no other host ever gets the token. */
    private fun send(address: String, range: String?, token: String): HttpURLConnection {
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
            try {
                if (c.responseCode !in setOf(301, 302, 303, 307, 308)) return c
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

    private fun <T> json(address: String, what: DeserializationStrategy<T>): T = try {
        googleJson.decodeFromString(what, body(address).decodeToString())
    } catch (_: IllegalArgumentException) {
        throw unusable()
    }

    private fun refusal(reply: HttpURLConnection): IOException {
        val status = reply.responseCode
        val why = if (status == 403) reply.errorStream?.use { it.readBytes().decodeToString() }.orEmpty() else ""
        return when {
            // Signed in, but without access to Drive.
            status == 401 || "insufficientPermissions" in why -> SignedOut()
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
        val googleJson = Json { ignoreUnknownKeys = true }
    }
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
