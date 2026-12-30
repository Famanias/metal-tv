package io.github.famanias.metaltv

import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.MalformedURLException
import java.net.URL
import java.util.UUID

/** Discord's limit without Nitro or a boosted server. Counted in the smaller kind of megabyte, to be safe. */
const val DISCORD_MAX_BYTES = 20_000_000L

/** [message] is a whole sentence for the user. It never repeats Discord's answer, which could have the address in it. */
class DiscordError(override val message: String, val badAddress: Boolean = false) : IOException(message)

const val NOT_A_WEBHOOK = "That isn't a Discord webhook address. In Discord, open the channel's settings, then Integrations, Webhooks, Copy Webhook URL."

/** The same rules as `parse_webhook` on the PC. Null if it's something else. */
fun webhookOf(text: String): URL? {
    val url = try { URL(text.trim()) } catch (_: MalformedURLException) { return null }
    val known = listOf("discord.com", "discordapp.com").any { url.host == it || url.host.endsWith(".$it") }
    val parts = url.path.trim('/').split('/')
    val fits = parts.size in 4..5 && parts[0] == "api" && parts[parts.size - 3] == "webhooks" &&
        Regex("[0-9]{1,20}").matches(parts[parts.size - 2]) && Regex("[A-Za-z0-9_-]+").matches(parts.last())
    return url.takeIf { fits && known && url.protocol == "https" && url.userInfo == null && url.port == -1 }
        ?.let { URL("https", url.host, url.path.trimEnd('/')) }
}

/**
 * Posts a video to the channel of a webhook. Waits for the network. [onProgress] gets a fraction and
 * can throw to stop. Nothing here may write [webhook] anywhere: whoever has it can post.
 */
fun postToDiscord(webhook: URL, video: File, title: String, wait: (Long) -> Unit = Thread::sleep, onProgress: (Float) -> Unit) {
    if (video.length() > DISCORD_MAX_BYTES) throw DiscordError("Discord takes videos up to 20 MB, and this one is bigger.")
    val edge = "metaltv-${UUID.randomUUID()}"
    val message = buildJsonObject {
        put("content", title.take(2000))
        // A title like "@everyone" must not notify anybody.
        putJsonObject("allowed_mentions") { putJsonArray("parse") {} }
    }
    val before = ("--$edge\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n$message\r\n" +
        "--$edge\r\nContent-Disposition: form-data; name=\"files[0]\"; filename=\"clip.mp4\"\r\nContent-Type: video/mp4\r\n\r\n").encodeToByteArray()
    val after = "\r\n--$edge--\r\n".encodeToByteArray()
    val size = video.length()
    for (attempt in 1..3) {
        val c = URL("$webhook?wait=true").openConnection() as HttpURLConnection
        try {
            c.requestMethod = "POST"
            c.instanceFollowRedirects = false
            c.useCaches = false
            c.connectTimeout = 15_000
            c.readTimeout = 60_000
            c.doOutput = true
            // Discord asks apps to say what they are in this way.
            c.setRequestProperty("User-Agent", "DiscordBot (MetalTV, ${BuildConfig.VERSION_NAME})")
            c.setRequestProperty("Content-Type", "multipart/form-data; boundary=$edge")
            c.setFixedLengthStreamingMode(before.size + size + after.size)
            c.outputStream.use { to ->
                to.write(before)
                video.inputStream().use { from ->
                    val piece = ByteArray(64 * 1024)
                    var sent = 0L
                    while (true) {
                        val got = from.read(piece)
                        if (got < 0) break
                        to.write(piece, 0, got)
                        sent += got
                        onProgress(sent.toFloat() / size)
                    }
                }
                to.write(after)
            }
            when (val status = c.responseCode) {
                in 200..299 -> return
                401, 403, 404 -> throw DiscordError("Discord doesn't know this webhook anymore. Create a new one and enter its address.", badAddress = true)
                413 -> throw DiscordError("This video is too big for Discord.")
                429 -> {
                    val seconds = c.getHeaderField("Retry-After")?.toDoubleOrNull()?.toLong()?.plus(1) ?: 5
                    if (attempt == 3 || seconds > 60) throw DiscordError("Discord is getting too many posts. Try again in a few minutes.")
                    wait(seconds * 1000)
                }
                in 500..599 -> throw DiscordError("Discord has a problem right now. Try again later.")
                else -> throw DiscordError("Discord didn't take the video (HTTP $status).")
            }
        } finally {
            c.disconnect()
        }
    }
}
