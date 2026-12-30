package io.github.famanias.metaltv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

class MovieTest {
    private val box = HiddenBox(0.1f, 0.1f, 0.1f, 0.1f)
    private val other = HiddenBox(0.5f, 0.5f, 0.2f, 0.2f)
    private val tracks = listOf(Track("mix", 0), Track("game", 1), Track("mic", 2))

    private fun clip(id: String, edit: Edit?) = sampleClip(sampleDetails(id, id, "VALORANT", edit = edit, seconds = 30.0))
    private fun muted(vararg kinds: String) = kinds.map { Volume(it, 1f, true) }
    private fun movie(clip: Clip, vararg others: Clip) = movieOf(clip, listOf(clip, *others)) { it.id }

    @Test fun an_unchanged_clip_is_whole_with_the_mix() {
        assertEquals(Movie(listOf(Piece("a", 0, 30_000, emptyList(), listOf(Sound(0))))), movie(clip("a", sampleEdit())))
        assertEquals(listOf(5_000L to 12_500L), movie(clip("a", sampleEdit(trim = listOf(5.0, 12.5)))).pieces.map { it.startMs to it.endMs })
    }

    @Test fun a_muted_sound_means_the_mix_is_not_used() {
        assertEquals(listOf(Sound(1)), soundsOf(tracks, muted("mic")))
        assertEquals(listOf(Sound(1)), soundsOf(tracks, listOf(Volume("mic", 0f, false))))
        assertEquals(listOf(Sound(1, 2f), Sound(2)), soundsOf(tracks, listOf(Volume("game", 5f, false))))
        assertEquals(emptyList<Sound>(), soundsOf(tracks, muted("mic", "game")))
        assertEquals(listOf(Sound(0)), soundsOf(tracks, listOf(Volume("mic", 1f, false))))
        // An old clip has no mix.
        assertEquals(listOf(Sound(0), Sound(1)), soundsOf(tracks = listOf(Track("game", 0), Track("mic", 1)), volumes = emptyList()))
        assertEquals(emptyList<Sound>(), soundsOf(listOf(Track("mix", 0)), muted("mix")))
    }

    @Test fun nothing_is_made_if_a_muted_sound_may_be_in_another() {
        for (unsure in listOf(emptyList(), listOf(Track("mix", 0)))) assertThrows(CannotMake::class.java) { soundsOf(unsure, muted("mic")) }
        assertEquals(listOf(Sound(0)), soundsOf(emptyList(), emptyList()))
    }

    @Test fun each_piece_also_keeps_what_its_own_clip_hides() {
        val second = clip("b", sampleEdit(blur = listOf(other), volumes = muted("mic")))
        val first = clip("a", sampleEdit(parts = listOf(Part("a", 0.0, 2.0), Part("b", 3.0, 4.0), Part("b", 5.0, 5.01)), blur = listOf(box)))
        assertEquals(
            listOf(Piece("a", 0, 2_000, listOf(box), listOf(Sound(0))), Piece("b", 3_000, 4_000, listOf(box, other), listOf(Sound(1)))),
            movie(first, second).pieces,
        )
        assertThrows(CannotMake::class.java) { movie(first) }
        assertThrows(CannotMake::class.java) { movie(first, clip("b", null)) }
        // The PC no longer knows which clip it was, and must not get a piece of this one instead.
        assertThrows(CannotMake::class.java) { movie(clip("a", sampleEdit(parts = listOf(Part(null, 0.0, 2.0))))) }
    }

    @Test fun nothing_is_made_of_a_clip_with_unknown_edits() {
        assertThrows(CannotMake::class.java) { movie(clip("a", null)) }
        val bare = sampleClips.last()
        assertEquals(NotShareable.NoDetails.why, assertThrows(CannotMake::class.java) { movie(bare) }.message)
        val old = clip("a", sampleEdit()).let { it.copy(details = it.details!!.copy(outdatedExport = true)) }
        assertThrows(CannotMake::class.java) { movie(old) }
    }

    @Test fun sizes_are_even_and_never_bigger_than_the_video() {
        assertEquals(1920 to 1080, sizeFor(2560, 1440, CropTo.Original, 1080))
        assertEquals(1280 to 720, sizeFor(1280, 720, CropTo.Original, 1080))
        assertEquals(1080 to 1920, sizeFor(1440, 2560, CropTo.Original, 1080))
        assertEquals(810 to 1440, sizeFor(2560, 1440, CropTo.Tall, 1080))
        assertEquals(1080 to 1080, sizeFor(1920, 1080, CropTo.Square, 1080))
    }

    @Test fun boxes_grow_to_even_pixels_inside_the_picture() {
        assertEquals(listOf(0, 0, 1920, 1080), pixelsOf(HiddenBox(-1f, 0f, 5f, 1f), 1920, 1080))
        assertEquals(listOf(192, 108, 194, 110), pixelsOf(HiddenBox(0.1001f, 0.1001f, 0.0001f, 0.0001f), 1920, 1080))
        assertNull(pixelsOf(HiddenBox(0f, 0f, 0f, 1f), 1920, 1080))
        assertNull(pixelsOf(HiddenBox(0f, 0f, Float.NaN, 1f), 1920, 1080))
    }

    @Test fun a_size_limit_lowers_the_quality() {
        val good = bitrateFor(1080, 30, 60_000)!!
        assertEquals(good, bitrateFor(1080, 30, 5_000, 20_000_000))
        val small = bitrateFor(1080, 30, 60_000, 20_000_000)!!
        assertEquals(true, (small + SOUND_BITRATE) * 60L / 8 < 20_000_000 && small > 2_000_000)
        assertEquals(720, shortFor(small))
        assertNull(bitrateFor(1080, 30, 3_600_000, 20_000_000))
    }
}
