package io.github.famanias.metaltv

import android.content.Context
import android.net.Uri
import androidx.compose.ui.geometry.Rect
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.PlaybackException
import androidx.media3.common.Timeline
import androidx.media3.common.TrackGroup
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.exoplayer.RendererCapabilities
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.exoplayer.source.TrackGroupArray
import androidx.media3.exoplayer.upstream.DefaultBandwidthMeter
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@UnstableApi
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
class PlayerTest {
    private val context: Context = ApplicationProvider.getApplicationContext()

    @Test fun boxes_are_rounded_outwards_and_stay_on_the_picture() {
        val box = HiddenBox(0.42f, 0.35f, 0.16f, 0.07f)
        assertEquals(Rect(172f, 80f, 239f, 98f), box.on(411f, 231f)) // wide
        assertEquals(Rect(172f, 255f, 239f, 308f), box.on(411f, 731f)) // tall
        assertEquals(Rect(172f, 143f, 239f, 173f), box.on(411f, 411f)) // square
        assertEquals(Rect(0f, 0f, 100f, 100f), HiddenBox(-0.2f, 0f, 1.4f, 1f).on(100f, 100f))
        assertEquals(Rect(25f, 25f, 50f, 50f), HiddenBox(0.5f, 0.5f, -0.25f, -0.25f).on(100f, 100f))
    }

    @Test fun a_tap_close_to_a_bookmark_means_the_bookmark() {
        val marks = listOf(Bookmark(75_000), Bookmark(78_000), Bookmark(500_000))
        fun at(x: Float, marks: List<Bookmark>, ms: Long = 120_000) =
            markAt(x, 1200f, 48f, ms, markMoments(marks.map { Moment(it.atMs, "bookmark") }, ms, 1200f, 10f))?.atMs
        assertEquals(75_000L, at(710f, marks))
        assertEquals(78_000L, at(770f, marks))
        assertNull(at(600f, marks))
        assertNull(at(1200f, marks)) // After the end.
        assertNull(at(0f, listOf(Bookmark(0)), 0)) // Not known yet how long it is.
    }

    @Test fun plays_the_first_sound_track_whatever_the_others_are() {
        class Renderer(private val type: Int, private val support: Int) : RendererCapabilities {
            override fun getName() = "test"
            override fun getTrackType() = type
            override fun supportsFormat(format: Format) = RendererCapabilities.create(
                if (androidx.media3.common.MimeTypes.getTrackType(format.sampleMimeType) == type) support else C.FORMAT_UNSUPPORTED_TYPE,
            )
            override fun supportsMixedMimeTypeAdaptation() = RendererCapabilities.ADAPTIVE_NOT_SUPPORTED
        }
        fun sound(id: String, rate: Int, flags: Int = 0) = TrackGroup(
            id, Format.Builder().setId(id).setSampleMimeType("audio/mp4a-latm").setLanguage("en")
                .setAverageBitrate(rate).setSelectionFlags(flags).build(),
        )
        val video = TrackGroup("video", Format.Builder().setSampleMimeType("video/avc").build())
        fun chosen(support: Int): List<String?> {
            val selector = FirstSoundOnly(context)
            selector.init({}, DefaultBandwidthMeter.Builder(context).build())
            val sounds = arrayOf(sound("mix", 1), sound("voice", 900_000, C.SELECTION_FLAG_DEFAULT), sound("mic", 500))
            val result = selector.selectTracks(
                arrayOf(Renderer(C.TRACK_TYPE_VIDEO, support), Renderer(C.TRACK_TYPE_AUDIO, support)),
                TrackGroupArray(video, *sounds), MediaSource.MediaPeriodId("clip"), Timeline.EMPTY,
            )
            return result.selections.map { it?.trackGroup?.id }
        }
        assertEquals(listOf("video", "mix"), chosen(C.FORMAT_HANDLED))
        assertEquals(null, chosen(C.FORMAT_UNSUPPORTED_SUBTYPE)[1])
    }

    @Test fun says_what_went_wrong_in_plain_words() {
        fun say(code: Int, cause: Throwable? = null) = sentenceFor(PlaybackException("secret", cause, code))
        val network = PlaybackException.ERROR_CODE_IO_UNSPECIFIED
        assertEquals("There's no internet connection.", say(network, java.net.UnknownHostException("secret")))
        assertEquals("This clip isn't on Google Drive anymore.", say(network, DriveError("This isn't on Google Drive anymore.", 404)))
        assertEquals("Google Drive is busy.", say(network, DriveError("Google Drive is busy.", 429)))
        assertEquals("Connect Google Drive again.", say(network, SignedOut()))
        assertEquals("This phone can't play this video.", say(PlaybackException.ERROR_CODE_DECODER_INIT_FAILED))
        assertEquals("This phone can't play this video.", say(PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED, java.io.IOException("secret")))
        assertEquals("The video couldn't be played.", say(PlaybackException.ERROR_CODE_UNSPECIFIED, IllegalStateException("secret")))
    }

    @Test fun goes_on_from_drive_when_its_download_is_removed() {
        val player = SamplePlayer()
        val (file, drive) = Uri.parse("file:///a.mp4") to Uri.parse("https://example.com/a")
        val playback = Playback(player, file, 0)
        playback.pause()
        player.seekTo(30_000)
        playback.moveTo(file)
        assertEquals(1, player.loaded.size)
        playback.moveTo(drive)
        assertEquals(drive to 30_000L, player.loaded.last().let { it.first.localConfiguration!!.uri to it.second })
        assertEquals(false, player.playWhenReady)
    }

    @Test fun a_new_edit_goes_on_at_the_same_moment_in_the_same_player() {
        val player = SamplePlayer()
        val playback = Playback(player, Uri.parse("file:///a.mp4"), 120_000)
        playback.goTo(30_000)
        playback.playOnly(listOf(Cut("a", 10_000, 20_000), Cut("a", 25_000, 60_000)))
        assertEquals(2, player.items.size)
        assertEquals(1 to 5_000L, player.currentMediaItemIndex to player.currentPosition)
        assertEquals(45_000L to 15_000L, playback.durationMs to playback.positionMs)
        // That moment is gone now.
        playback.playOnly(listOf(Cut("a", 0, 5_000)))
        assertEquals(0L, playback.positionMs)
        assertEquals(true, player.playWhenReady)
    }

    @Test fun the_editor_can_be_left_while_its_picture_is_still_there() {
        // Leaving takes the picture away first, and then the player.
        val source = EditSource(java.io.File("a.mp4"), VideoFacts(1920, 1080, 60_000, 0), emptyList())
        val player = EditPlayer(context, mapOf("a" to source), kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.Dispatchers.Main))
        val texture = android.graphics.SurfaceTexture(false)
        player.onSurfaceTextureAvailable(texture, 100, 100)
        player.show(Movie(listOf(Piece("a", 0, 60_000))), 0)
        player.start()
        player.onSurfaceTextureDestroyed(texture)
        player.stop()
    }

    @Test fun the_real_player_can_be_made() = clipPlayer(context, DefaultDataSource.Factory(context)).release()
}
