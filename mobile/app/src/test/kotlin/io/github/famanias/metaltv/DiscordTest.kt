package io.github.famanias.metaltv

import com.sun.net.httpserver.HttpServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.net.InetSocketAddress
import java.net.URL

class DiscordTest {
    private val answers = mutableListOf<Int>()
    private val bodies = mutableListOf<String>()
    private val server = HttpServer.create(InetSocketAddress("localhost", 0), 0).apply {
        createContext("/") { x ->
            bodies += "${x.requestURI} " + x.requestBody.readBytes().toString(Charsets.ISO_8859_1)
            if (answers.first() == 429) x.responseHeaders.add("Retry-After", "2")
            val text = "secret".toByteArray()
            x.sendResponseHeaders(answers.removeAt(0), text.size.toLong())
            x.responseBody.use { it.write(text) }
        }
        start()
    }
    private val hook = URL("http://localhost:${server.address.port}/api/webhooks/1/secret")
    private val video = File.createTempFile("video", ".mp4").apply { writeText("the video"); deleteOnExit() }
    private val waits = mutableListOf<Long>()

    @After fun stop() = server.stop(0)

    private fun post(title: String = "Ace") = postToDiscord(hook, video, title, { waits += it }) {}

    @Test fun posts_the_video_without_notifying_anyone() {
        answers += listOf(429, 200)
        post("@everyone \"look\"")
        assertEquals(listOf(3000L), waits)
        val body = bodies.last()
        assertTrue(body, body.startsWith("/api/webhooks/1/secret?wait=true "))
        assertTrue(body, """{"content":"@everyone \"look\"","allowed_mentions":{"parse":[]}}""" in body && "\r\n\r\nthe video\r\n--" in body)
    }

    @Test fun says_what_went_wrong_without_the_address() {
        for ((status, bad) in listOf(404 to true, 401 to true, 413 to false, 500 to false, 400 to false)) {
            answers += status
            val e = assertThrows(DiscordError::class.java) { post() }
            assertEquals(bad, e.badAddress)
            assertFalse(e.message, "secret" in e.message)
        }
        answers += listOf(429, 429, 429)
        assertThrows(DiscordError::class.java) { post() }
    }
}
