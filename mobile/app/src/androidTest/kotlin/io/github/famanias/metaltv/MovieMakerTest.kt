package io.github.famanias.metaltv

import android.graphics.Color
import android.graphics.PixelFormat
import android.media.AudioFormat
import android.media.ImageReader
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.TextureView
import androidx.activity.ComponentActivity
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin

/**
 * Makes real videos and looks at what's in them. clip.mp4 is red, green, blue and yellow for a second
 * each at 640x360 and 60 fps, with a mix (440, 880 and 1760 Hz), then the game (440), voice (880) and
 * microphone (1760). tall.mp4 is gray, white and cyan at 360x640 and 30 fps with one 3000 Hz sound.
 */
@RunWith(AndroidJUnit4::class)
@androidx.annotation.OptIn(UnstableApi::class)
class MovieMakerTest {
    private val test = InstrumentationRegistry.getInstrumentation()
    private val context = test.targetContext
    private val clip = source("clip.mp4")
    private val tall = source("tall.mp4")
    private val out = File(context.cacheDir, "out.mp4")

    private fun source(name: String): String {
        val file = File(context.cacheDir, name)
        test.context.assets.open(name).use { from -> file.outputStream().use(from::copyTo) }
        return Uri.fromFile(file).toString()
    }

    private fun make(movie: Movie, quality: Quality = Quality(), maxBytes: Long? = null) =
        runBlocking { withTimeout(120_000) { makeVideo(context, movie, quality, out, maxBytes) } }

    private val tracks = listOf("mix", "game", "voice", "mic").mapIndexed { i, kind -> Track(kind, i) }

    @Test
    fun what_is_hidden_or_muted_is_not_in_the_result() {
        val box = HiddenBox(0.25f, 0.25f, 0.5f, 0.5f)
        val sounds = soundsOf(tracks, listOf(Volume("mic", 1f, true)))
        make(Movie(listOf(Piece(clip, 0, 4000, listOf(box), sounds))))

        for ((ms, color) in listOf(20L to Color.RED, 1500L to Color.GREEN, 2500L to Color.BLUE, 3900L to Color.YELLOW)) {
            assertColor(Color.BLACK, ms, 0.5f, 0.5f)
            for (edge in listOf(0.26f, 0.74f)) assertColor(Color.BLACK, ms, edge, edge)
            for (outside in listOf(0.23f, 0.77f)) assertColor(color, ms, outside, outside)
        }
        val heard = heard(0.5, 3.5)
        assertTrue("$heard", heard[440]!! > 0.05 && heard[880]!! > 0.05)
        assertTrue("The microphone can be heard: $heard", heard[1760]!! < 0.001)
        assertEquals(1, MediaExtractor().run { setDataSource(out.path); (0 until trackCount).count { kind(it).startsWith("audio/") } })
        val frames = number(MediaMetadataRetriever.METADATA_KEY_VIDEO_FRAME_COUNT)
        assertTrue("$frames frames", frames in 118..122)
        assertTrue("${length()} ms", length() in 3950..4100)
    }

    @Test
    fun a_changed_volume_is_heard_once() {
        make(Movie(listOf(Piece(clip, 0, 4000, sounds = soundsOf(tracks, emptyList())))))
        val whole = heard(0.5, 3.5)
        make(Movie(listOf(Piece(clip, 0, 4000, sounds = soundsOf(tracks, listOf(Volume("game", 0.5f, false)))))))
        val changed = heard(0.5, 3.5)
        assertEquals("$whole $changed", 0.5, changed[440]!! / whole[440]!!, 0.05)
        assertEquals("$whole $changed", 1.0, changed[1760]!! / whole[1760]!!, 0.05)
    }

    @Test
    fun pieces_of_two_videos_follow_each_other() {
        // Green from 0 to 0.7, gray and white from 0.7 to 1.7, blue and yellow from 1.7 to 2.7.
        val movie = Movie(
            listOf(
                Piece(clip, 1200, 1900, sounds = listOf(Sound(1), Sound(3))),
                Piece(tall, 500, 1500, sounds = listOf(Sound(0))),
                Piece(clip, 2500, 3500, sounds = listOf(Sound(2))),
            ),
            areas = listOf(EditArea("a", HiddenBox(0f, 0f, 1f, 1f), 1900, 2400)),
        )
        make(movie, Quality(fps = 60))
        assertColor(Color.GREEN, 20, 0.5f, 0.5f)
        assertColor(Color.GREEN, 620, 0.5f, 0.5f)
        assertColor(Color.rgb(128, 128, 128), 800, 0.5f, 0.5f)
        assertColor(Color.BLACK, 800, 0.1f, 0.5f) // It's tall, and the first piece is wide.
        assertColor(Color.WHITE, 1600, 0.5f, 0.5f)
        assertColor(Color.BLUE, 1800, 0.5f, 0.5f)
        for (ms in listOf(1900L, 2100L, 2400L)) assertColor(Color.BLACK, ms, 0.5f, 0.5f)
        assertColor(Color.YELLOW, 2550, 0.5f, 0.5f)
        assertTrue("${length()} ms", length() in 2650..2800)

        val (first, second, third) = listOf(heard(0.1, 0.6), heard(0.8, 1.6), heard(1.8, 2.6))
        val all = "$first $second $third"
        assertEquals(all, setOf(440, 1760), first.filterValues { it > 0.01 }.keys)
        assertEquals(all, setOf(3000), second.filterValues { it > 0.01 }.keys)
        assertEquals(all, setOf(880), third.filterValues { it > 0.01 }.keys)
    }

    @Test
    fun it_can_be_tall_and_silent() {
        make(Movie(listOf(Piece(clip, 0, 1000, listOf(HiddenBox(0f, 0f, 0.5f, 1f)))), crop = CropTo.Tall, cropAt = 0.5f))
        val facts = videoFacts(context, Uri.fromFile(out))!!
        assertEquals(VideoFacts(202, 360, facts.durationMs, 0), facts.copy(fps = null, madeAt = null))
        assertColor(Color.BLACK, 500, 0.4f, 0.5f)
        assertColor(Color.RED, 500, 0.6f, 0.5f)
    }

    private val ids = mapOf("clip" to clip, "tall" to tall)

    /** As Drive has it. [hidden] and [muted] are what the PC did. */
    private fun clipOf(id: String, seconds: Double, width: Int, height: Int, tracks: List<Track>, hidden: List<HiddenBox> = emptyList(), muted: List<String> = emptyList()): Clip {
        val at = "2026-12-30T08:00:00Z"
        val tracksJson = tracks.joinToString(",") { """{"kind":"${it.kind}","stream":${it.stream}}""" }
        val details = readDetails("""{"version":1,"id":"$id","title":"$id","game":"","created_at":"$at","duration_secs":$seconds,
            "width":$width,"height":$height,"tracks":[$tracksJson],"tags":[],"note":"","favorite":false,"bookmarks":[],
            "edit":{"parts":[],"blur":[],"volumes":[],"trim":null},"edit_unreadable":false,"outdated_export":false,"picture":null}""").first!!
        return Clip(id, "video-$id", "$id.mp4", 1000, at, details.copy(edit = details.edit!!.copy(blur = hidden, volumes = muted.map { Volume(it, 1f, true) })))
    }

    @Test
    fun five_clips_become_one_tall_video() {
        // The PC hides the left of the middle, and mutes the voice.
        val all = listOf(clipOf("clip", 4.0, 640, 360, tracks, listOf(HiddenBox(0.3f, 0f, 0.2f, 1f)), listOf("voice")), clipOf("tall", 3.0, 360, 640, listOf(Track("mix", 0))))
        val cuts = listOf(Cut("clip", 0, 1000), Cut("tall", 0, 1000), Cut("clip", 1000, 2000), Cut("tall", 2000, 3000), Cut("clip", 2000, 4000))
        val project = newVideo(cuts, all).let { new ->
            // Hidden on the phone, while the last clip is blue.
            new.copy(crop = CropTo.Tall, areas = listOf(HiddenArea("a", HiddenBox(0.5f, 0f, 0.5f, 1f), listOf(Span("clip", 2000, 3000)))))
        }
        make(project.movie(all) { ids.getValue(it.id) })
        val facts = videoFacts(context, Uri.fromFile(out))!!
        assertEquals(202 to 360, facts.width to facts.height)
        assertTrue("${length()} ms", length() in 5900..6200)
        for ((ms, color) in listOf(500L to Color.RED, 2500L to Color.GREEN, 5500L to Color.YELLOW)) {
            assertColor(Color.BLACK, ms, 0.3f, 0.5f)
            assertColor(color, ms, 0.7f, 0.5f)
        }
        assertColor(Color.CYAN, 3500, 0.5f, 0.5f)
        assertColor(Color.BLACK, 4500, 0.7f, 0.5f)
        val heard = heard(0.1, 0.9)
        assertTrue("$heard", heard[440]!! > 0.01 && heard[880]!! < 0.001)
    }

    @Test
    fun the_editor_plays_what_is_left() {
        val all = listOf(clipOf("clip", 4.0, 640, 360, tracks), clipOf("tall", 3.0, 360, 640, listOf(Track("mix", 0))))
        val movie = newVideo(listOf(Cut("clip", 0, 700), Cut("tall", 500, 1200), Cut("clip", 3000, 3700)), all).movie(all) { it.id }
        val sources = ids.mapValues { (id, uri) -> File(Uri.parse(uri).path!!).let { EditSource(it, videoFacts(context, Uri.fromFile(it))!!, emptyList()) } }
        val scope = CoroutineScope(Dispatchers.Main)
        val problems = AtomicInteger()
        val positions = java.util.concurrent.CopyOnWriteArrayList<Long>()
        ActivityScenario.launch(ComponentActivity::class.java).use { screen ->
            lateinit var player: EditPlayer
            screen.onActivity { activity ->
                val view = TextureView(activity)
                activity.setContentView(view)
                player = EditPlayer(context, sources, scope)
                player.onChange = { playing, at -> if (playing && at != null) positions += at }
                player.onProblem = { problems.incrementAndGet() }
                player.show(view)
                player.show(movie, 0)
                player.start()
                player.play()
            }
            val until = System.currentTimeMillis() + 30_000
            while (System.currentTimeMillis() < until && (positions.lastOrNull() ?: 0) < 1800 && problems.get() == 0) {
                screen.onActivity { player.tick() }
                Thread.sleep(50)
            }
            // As when the editor closes: the picture goes first.
            screen.onActivity { it.setContentView(android.view.View(it)) }
            Thread.sleep(200)
            screen.onActivity { player.stop() }
        }
        scope.cancel()
        assertEquals(0, problems.get())
        assertTrue("$positions", positions.last() >= 1800 && positions.first() < 1000)
    }

    @Test
    fun it_fits_in_a_small_file() {
        // The file's index alone gets 400 KB.
        val most = 600_000L
        make(Movie(listOf(Piece(clip, 0, 4000, sounds = listOf(Sound(0))))), maxBytes = most)
        assertTrue("${out.length()}", out.length() in 1..most)
    }

    @Test
    fun a_player_can_show_it_without_making_it() = runBlocking {
        val movie = Movie(listOf(Piece(clip, 0, 600, sounds = listOf(Sound(1), Sound(2))), Piece(tall, 0, 600, sounds = listOf(Sound(0))), Piece(clip, 3000, 3600)))
        // It has to reach the end every time, not only when the timing is right.
        repeat(5) { play(movie, 1800) }
    }

    @Test
    fun a_player_goes_on_after_a_long_part() = runBlocking {
        // The parts start between two keyframes, and are longer than what the phone keeps ready to play.
        val sounds = listOf(Sound(1), Sound(2, 0.5f))
        val movie = Movie(listOf(0L to 2500L, 1000L to 3500L, 1500L to 4000L).map { (from, to) -> Piece(clip, from, to, listOf(HiddenBox(0.1f, 0.1f, 0.2f, 0.2f)), sounds) })
        repeat(2) { play(movie, 7500) }
    }

    private suspend fun play(movie: Movie, lengthMs: Int) = withContext(Dispatchers.Main) {
        val end = CompletableDeferred<Unit>()
        // Something has to take the pictures, or the player waits for room.
        val screen = ImageReader.newInstance(640, 360, PixelFormat.RGBA_8888, 3)
        var pictures = 0
        screen.setOnImageAvailableListener({ it.acquireLatestImage()?.run { pictures++; close() } }, Handler(Looper.getMainLooper()))
        val player = previewPlayer(context)
        try {
            player.addListener(object : Player.Listener {
                override fun onPlaybackStateChanged(state: Int) {
                    if (state == Player.STATE_ENDED) end.complete(Unit)
                }
                override fun onPlayerError(error: PlaybackException) { end.completeExceptionally(error) }
            })
            player.setVideoSurface(screen.surface, androidx.media3.common.util.Size(640, 360))
            player.setComposition(previewOf(movie, factsOf(context, movie), 1080))
            player.prepare()
            player.play()
            val ended = withTimeoutOrNull(lengthMs * 4L + 15_000) { end.await() }
            assertTrue("Stopped at ${player.currentPosition} ms in state ${player.playbackState} after $pictures pictures", ended != null)
            assertTrue("$pictures pictures", pictures > 5)
            assertEquals(lengthMs.toDouble(), player.duration.toDouble(), 20.0)
        } finally {
            player.release()
            screen.close()
        }
    }

    private fun <T> look(what: (MediaMetadataRetriever) -> T): T = MediaMetadataRetriever().run {
        setDataSource(out.path)
        try { what(this) } finally { release() }
    }

    private fun number(key: Int) = look { it.extractMetadata(key)!!.toInt() }
    private fun length() = number(MediaMetadataRetriever.METADATA_KEY_DURATION)

    private fun assertColor(wanted: Int, ms: Long, x: Float, y: Float) = look {
        val picture = it.getFrameAtTime(ms * 1000, MediaMetadataRetriever.OPTION_CLOSEST)!!
        val seen = picture.getPixel((x * picture.width).toInt(), (y * picture.height).toInt())
        val far = maxOf(abs(Color.red(wanted) - Color.red(seen)), abs(Color.green(wanted) - Color.green(seen)), abs(Color.blue(wanted) - Color.blue(seen)))
        assertTrue("At $ms ms and $x, $y it's ${Integer.toHexString(seen)}, not ${Integer.toHexString(wanted)}", far < 45)
    }

    private fun MediaExtractor.kind(track: Int) = getTrackFormat(track).getString(MediaFormat.KEY_MIME)!!

    /** How loud each tone is between two times in seconds, by its frequency. */
    private fun heard(from: Double, to: Double): Map<Int, Double> {
        val file = MediaExtractor().apply { setDataSource(out.path) }
        val track = (0 until file.trackCount).first { file.kind(it).startsWith("audio/") }
        file.selectTrack(track)
        val codec = MediaCodec.createDecoderByType(file.kind(track))
        codec.configure(file.getTrackFormat(track), null, null, 0)
        codec.start()
        val samples = ArrayList<Float>()
        var rate = 0
        var channels = 0
        val info = MediaCodec.BufferInfo()
        while (true) {
            val i = codec.dequeueInputBuffer(1_000)
            if (i >= 0) {
                val size = file.readSampleData(codec.getInputBuffer(i)!!, 0)
                codec.queueInputBuffer(i, 0, maxOf(size, 0), maxOf(file.sampleTime, 0), if (size < 0) MediaCodec.BUFFER_FLAG_END_OF_STREAM else 0)
                file.advance()
            }
            val o = codec.dequeueOutputBuffer(info, 1_000)
            if (o == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                rate = codec.outputFormat.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                channels = codec.outputFormat.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                check(codec.outputFormat.getInteger(MediaFormat.KEY_PCM_ENCODING, AudioFormat.ENCODING_PCM_16BIT) == AudioFormat.ENCODING_PCM_16BIT)
            }
            if (o < 0) continue
            val sound = codec.getOutputBuffer(o)!!.order(ByteOrder.nativeOrder()).asShortBuffer()
            for (n in 0 until info.size / 2 step channels) samples += sound.get(n) / 32768f
            codec.releaseOutputBuffer(o, false)
            if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) break
        }
        codec.release()
        file.release()
        val part = samples.subList((from * rate).toInt(), (to * rate).toInt())
        return listOf(440, 880, 1760, 3000).associateWith { tone ->
            var a = 0.0
            var b = 0.0
            // Faded in and out, or a loud tone would leak into the others.
            for ((n, s) in part.withIndex()) {
                val faded = s * (1 - cos(2 * PI * n / part.size))
                a += faded * cos(2 * PI * tone * n / rate)
                b += faded * sin(2 * PI * tone * n / rate)
            }
            2 * hypot(a, b) / part.size
        }
    }
}
