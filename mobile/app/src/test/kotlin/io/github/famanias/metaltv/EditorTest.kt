package io.github.famanias.metaltv

import androidx.compose.ui.graphics.ImageBitmap
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** Writes down what the editor asks the player for. */
class SamplePreview(private val picture: () -> ImageBitmap? = { null }) : EditPreview {
    val movies = mutableListOf<Movie>()
    val calls = mutableListOf<String>()
    val added = mutableSetOf<String>()
    override fun add(more: Map<String, EditSource>) { added += more.keys }
    override fun show(movie: Movie, atMs: Long) { movies += movie }
    override fun play() { calls += "play" }
    override fun pause() { calls += "pause" }
    override fun seek(ms: Long) { calls += "seek $ms" }
    override fun frame(clip: String, atMs: Long) = picture()
}

class EditorTest {
    private val box = HiddenBox(0.1f, 0.1f, 0.2f, 0.2f)
    private val preview = SamplePreview()
    private var saved: Project? = null

    private fun clip(id: String, edit: Edit = sampleEdit(), seconds: Double = 60.0, tracks: List<Track>? = null, width: Int = 1920, height: Int = 1080) =
        sampleClip(sampleDetails(id, id, "VALORANT", edit = edit, seconds = seconds).let { it.copy(tracks = tracks ?: it.tracks, width = width, height = height) })

    private fun open(vararg clips: Clip) = Editor(projectOf(clips[0], clips.toList()), clips.toList(), preview, { saved = it }) {}
    private fun join(vararg clips: Clip) = Editor(newVideo(clips.flatMap(::cutsOf), clips.toList()), clips.toList(), preview, { saved = it }) {}
    private fun Editor.splitAt(ms: Long) { seek(ms); split() }
    private fun Editor.lengths() = state.parts.map { it.startMs to it.endMs }

    @Test fun trims_splits_removes_and_undoes() {
        val editor = open(clip("a"))
        editor.splitAt(20_000)
        editor.splitAt(40_000)
        assertEquals(listOf(0L to 20_000L, 20_000L to 40_000L, 40_000L to 60_000L), editor.lengths())
        assertEquals("nothing is different to see yet", 1, preview.movies.size)
        editor.choosePart(editor.state.parts[1].id)
        editor.removePart()
        assertEquals(40_000L, editor.state.lengthMs)
        assertEquals(20_000L, editor.state.positionMs)
        assertEquals(listOf(0L to 20_000L, 40_000L to 60_000L), preview.movies.last().pieces.map { it.startMs to it.endMs })
        // One finger movement is one step.
        val first = editor.state.parts[0].id
        for (end in 19_000L downTo 15_000L step 1000) editor.trim(first, 0, end)
        val before = preview.movies.size
        editor.settle()
        assertEquals(before + 1, preview.movies.size)
        assertEquals(listOf(0L to 15_000L, 40_000L to 60_000L), editor.lengths())
        editor.undo()
        assertEquals(listOf(0L to 20_000L, 40_000L to 60_000L), editor.lengths())
        repeat(3) { editor.undo() }
        assertFalse(editor.state.canUndo)
        assertEquals(listOf(0L to 60_000L), editor.lengths())
        repeat(4) { editor.redo() }
        assertEquals(listOf(0L to 15_000L, 40_000L to 60_000L), editor.lengths())
        assertFalse(editor.state.canRedo)
        // Too close to an end, and the last part stays.
        editor.splitAt(100)
        assertNotNull(editor.state.problem)
        editor.removePart()
        editor.removePart()
        assertEquals(1, editor.state.parts.size)
    }

    @Test fun a_preview_that_hangs_starts_again_but_not_forever() {
        val stuck = Stuck(3_000)
        fun look(now: Long, at: Long?) = stuck.look(now, at).name
        assertEquals("Fine", look(0, 7_000))
        assertEquals("Fine", look(2_900, 7_000))
        assertEquals("Again", look(3_000, 7_000))
        assertEquals("Fine", look(4_000, 7_000))
        assertEquals("it got further", "Fine", look(9_000, 12_000))
        assertEquals("Again", look(12_000, 12_000))
        assertEquals("Hopeless", look(15_000, 12_000))
        stuck.forget()
        assertEquals("Fine", look(16_000, 12_000))
        assertEquals("paused", "Fine", look(17_000, null))
        assertEquals("Fine", look(30_000, 12_000))
        assertEquals("Again", look(33_000, 12_000))
    }

    @Test fun times_go_by_what_the_cuts_leave() {
        val clip = clip("a", sampleEdit(parts = listOf(Part("a", 10.0, 20.0), Part("a", 40.0, 45.0))))
        val cuts = playedCuts(clip)
        assertEquals(15.0, clip.editedSecs, 0.001)
        assertEquals(listOf(null, 5_000L, null, 12_000L), listOf(5_000L, 15_000L, 30_000L, 42_000L).map { cuts.shownAt(it) })
        assertEquals(listOf(10_000L, 15_000L, 40_000L, 42_000L, 45_000L), listOf(0L, 5_000L, 10_000L, 12_000L, 99_000L).map(cuts::sourceAt))
        assertEquals(emptyList<Cut>(), playedCuts(clip("a")))
        assertEquals(60.0, clip("a").editedSecs, 0.001)
        assertEquals(25.0, clip("a", sampleEdit(trim = listOf(5.0, 30.0))).editedSecs, 0.001)
        val joined = clip("a", sampleEdit(parts = listOf(Part("a", 0.0, 10.0), Part("b", 0.0, 5.0))))
        assertEquals("its other clip isn't here to play", emptyList<Cut>(), playedCuts(joined))
        assertEquals(15.0, joined.editedSecs, 0.001)
    }

    private fun Editor.add(vararg clips: Clip) = (all + clips).let { now -> add(with(clips.map { it.id }, now), clips.toList()) }

    @Test fun adds_other_clips_after_the_chosen_part_and_moves_them() {
        val b = clip("b", sampleEdit(trim = listOf(10.0, 20.0), blur = listOf(box)))
        val editor = open(clip("a"))
        editor.splitAt(20_000)
        editor.choosePart(editor.state.parts[0].id)
        editor.crop(CropTo.Tall)
        editor.addArea()
        val area = editor.state.chosenArea!!
        editor.moveArea(area, box.copy(x = 0.5f))
        editor.timeArea(area, 0, 5_000)
        editor.settle()
        editor.add(b, clip("c", seconds = 5.0))
        assertEquals(listOf("a", "b", "c", "a"), editor.state.parts.map { it.clip })
        assertEquals("with its own cuts", 10_000L to 20_000L, editor.lengths()[1])
        assertEquals("where to look", 20_000L to editor.state.parts[1].id, editor.state.positionMs to editor.state.chosenPart)
        assertEquals(CropTo.Tall, editor.state.crop)
        assertTrue(editor.state.problem!!, "all the time" in editor.state.problem!!)
        val made = editor.project.movie(editor.all) { it.id }
        assertTrue("what was hidden for a while is now hidden in all parts", made.pieces.all { it.hidden.any { h -> h.x == 0.5f } })
        assertTrue("and what the other clip hides stays hidden", made.pieces[1].hidden.any { it.x == 0.1f })
        assertEquals(listOf(Part("a", 0.0, 20.0), Part("b", 10.0, 20.0), Part("c", 0.0, 5.0), Part("a", 20.0, 60.0)), editor.project.toEdit(clip("a")).parts)

        editor.movePart(-1)
        assertEquals(listOf("b", "a", "c", "a"), editor.state.parts.map { it.clip })
        assertEquals(0L, editor.state.positionMs)
        editor.movePart(-1)
        assertEquals("it's the first already", "b", editor.state.parts[0].clip)
        editor.undo()
        editor.undo()
        assertEquals(listOf("a", "a"), editor.state.parts.map { it.clip })
        assertEquals("its times are back", 5_000L, editor.state.areas.single().toMs)
        editor.redo()
        assertEquals(4, editor.state.parts.size)
    }

    @Test fun a_clip_whose_sound_cannot_follow_is_not_added() {
        val editor = open(clip("a"))
        editor.setMuted("mic", true)
        val phone = clip("p", tracks = listOf(Track("mix", 0)))
        val why = org.junit.Assert.assertThrows(CannotMake::class.java) { editor.add(phone) }
        assertTrue(why.message, "all its sounds in one" in why.message)
        assertEquals(1, editor.state.parts.size)
        editor.setMuted("mic", false)
        editor.add(phone)
        assertEquals(2, editor.state.parts.size)
    }

    @Test fun boxes_of_both_clips_cover_the_moment_between_them() {
        val other = clip("b", sampleEdit(blur = listOf(box)), seconds = 5.0)
        val mine = box.copy(x = 0.5f, during = listOf(2.0, 3.0))
        val joined = clip("a", sampleEdit(parts = listOf(Part("a", 0.0, 10.0), Part("b", 0.0, 5.0)), blur = listOf(mine)))
        val movie = joinedOf(joined, listOf(joined, other))!!
        fun at(ms: Long) = movie.hiddenAt(ms).map { it.x }
        assertEquals(listOf(emptyList(), listOf(0.5f), listOf(0.1f), listOf(0.1f)), listOf(1_000L, 2_500L, 9_800L, 14_000L).map(::at))
        assertEquals(listOf("a", "b"), listOf(9_999L, 10_000L).map { movie.cuts.clipAt(it) })
        assertEquals("a moment of the other clip isn't one of this", null, movie.cuts.shownAt(11_000, "a"))
        assertEquals(null, joinedOf(joined, listOf(joined)))
    }

    @Test fun an_edit_is_saved_and_opened_as_it_was() {
        val clip = clip("a")
        val editor = open(clip)
        editor.splitAt(20_000)
        editor.splitAt(30_000)
        editor.choosePart(editor.state.parts[1].id)
        editor.removePart()
        editor.crop(CropTo.Tall)
        editor.moveCrop(0.25f)
        editor.setMuted("mic", true)
        editor.setGain("game", 0.5f)
        editor.addArea()
        val area = editor.state.chosenArea!!
        editor.moveArea(area, box)
        editor.timeArea(area, 15_000, 25_000)
        editor.save()
        val edit = saved!!.toEdit(clip)
        assertEquals(
            Edit(
                listOf(Part("a", 0.0, 20.0), Part("a", 30.0, 60.0)),
                // Up to what's cut out, in case that comes back.
                listOf(box.copy(during = listOf(15.0, 30.0), phone = true), box.copy(during = listOf(20.0, 35.0), phone = true)),
                listOf(Volume("mic", 1f, true, phone = true), Volume("game", 0.5f, false, phone = true)), null, Crop(CropTo.Tall, 0.25f),
            ),
            edit,
        )
        // As `EditList` and `PhoneChange` on the PC read it.
        val json = metalJson.encodeToString(Change("2026-12-30T09:00:00Z", listOf("a"), edit = edit))
        assertTrue(json, """"crop":{"shape":"tall","at":0.25}""" in json && """"during":[15.0,30.0],"phone":true""" in json && """"version":2""" in json)
        assertEquals(edit, metalJson.decodeFromString<Change>(json).edit)

        val now = clip.copy(details = clip.details!!.copy(edit = edit))
        val again = projectOf(now, listOf(now))
        assertEquals(edit, again.toEdit(now))
        assertEquals(15_000L to 25_000L, again.whenShown(again.areas.single()))
        // What's shared is what the editor showed.
        assertEquals(saved!!.movie(listOf(clip)) { it.id }, movieOf(now, listOf(now)) { it.id })
        assertEquals(listOf(15_000L to 20_000L, 20_000L to 25_000L), movieOf(now, listOf(now)) { it.id }.areas.map { it.fromMs to it.toMs })
        // Back to how it was recorded is no edit at all.
        assertEquals(sampleEdit(), projectOf(clip, listOf(clip)).toEdit(clip))
    }

    @Test fun one_part_is_a_trim_as_on_the_pc() {
        val clip = clip("a", sampleEdit(trim = listOf(5.0, 50.0)))
        val editor = open(clip)
        assertEquals(listOf(5_000L to 50_000L), editor.lengths())
        editor.trim(editor.state.parts[0].id, 6_000, 50_000)
        editor.save()
        assertEquals(sampleEdit(trim = listOf(6.0, 50.0)), saved!!.toEdit(clip))
    }

    @Test fun what_the_pc_hid_or_muted_stays() {
        val edit = sampleEdit(blur = listOf(box), volumes = listOf(Volume("mic", 1f, true), Volume("game", 1.5f, false)))
        val clip = clip("a", edit)
        val editor = open(clip)
        assertEquals(listOf(box), preview.movies.last().pieces.single().hidden)
        assertTrue("it isn't one to change", editor.state.areas.isEmpty())
        editor.setMuted("mic", false)
        assertNotNull(editor.state.problem)
        editor.setGain("mic", 0.7f)
        assertFalse(editor.state.canUndo)
        assertTrue(editor.state.sounds.single { it.kind == "mic" }.muted)
        editor.setMuted("game", true)
        editor.save()
        val new = saved!!.toEdit(clip)
        assertEquals(listOf(box), new.blur)
        assertEquals(setOf(Volume("mic", 1f, true), Volume("game", 1.5f, true, phone = true)), new.volumes.toSet())
        // Also if the phone didn't know of it yet.
        val late = sampleEdit(blur = listOf(box.copy(phone = true)), volumes = listOf(Volume("mic", 0.5f, false, phone = true))).keeping(edit)
        assertEquals(listOf(box, box.copy(phone = true)), late.blur)
        assertEquals(listOf(Volume("mic", 1f, true)), late.volumes)
        // What was muted here can be heard again.
        val mine = clip("a", sampleEdit(volumes = listOf(Volume("mic", 1f, true, phone = true))))
        val other = open(mine)
        other.setMuted("mic", false)
        assertNull(other.state.problem)
        other.save()
        assertEquals(sampleEdit(), saved!!.toEdit(mine))
    }

    @Test fun an_area_stays_on_what_it_covers() {
        val editor = open(clip("a"))
        editor.addArea()
        val id = editor.state.chosenArea!!
        editor.timeArea(id, 30_000, 40_000)
        editor.settle()
        val part = editor.state.parts[0].id
        editor.trim(part, 10_000, 60_000)
        editor.settle()
        assertEquals(20_000L to 30_000L, editor.state.areas.single().let { it.fromMs to it.toMs })
        editor.trim(part, 45_000, 60_000)
        assertTrue("it was cut out", editor.state.areas.isEmpty())
        editor.trim(part, 0, 60_000)
        editor.settle()
        assertEquals(30_000L to 40_000L, editor.state.areas.single().let { it.fromMs to it.toMs })
        // To the very end of a shorter part, and then the part gets longer.
        editor.trim(part, 0, 50_000)
        editor.settle()
        editor.timeArea(id, 30_000, 50_000)
        editor.settle()
        editor.trim(part, 0, 60_000)
        assertEquals(60_000L, editor.state.areas.single().toMs)
    }

    @Test fun joined_clips_keep_what_each_of_them_hides() {
        val first = clip("a", sampleEdit(trim = listOf(0.0, 10.0), volumes = listOf(Volume("mic", 1f, true, phone = true))))
        val second = clip("b", sampleEdit(blur = listOf(box.copy(during = listOf(2.0, 4.0), phone = true))), 20.0)
        val editor = join(first, second)
        assertEquals(30_000L, editor.state.lengthMs)
        editor.addArea()
        editor.save()
        val movie = saved!!.movie(listOf(first, second)) { it.id }
        assertEquals(listOf(listOf(Sound(1)), listOf(Sound(0))), movie.pieces.map { it.sounds })
        assertEquals(listOf(1, 1), movie.pieces.map { it.hidden.size })
        assertEquals(listOf(12_000L to 14_000L), movie.areas.map { it.fromMs to it.toMs })
        assertEquals(box, movie.areas.single().box)
        assertFalse("it can still be heard in the other one", editor.state.sounds.single { it.kind == "mic" }.muted)
        val unknown = clip("c").let { it.copy(details = it.details!!.copy(editUnreadable = true)) }
        assertThrows(CannotMake::class.java) { join(first, unknown) }
    }

    @Test fun a_sound_that_is_in_a_mix_cannot_be_muted_alone() {
        val editor = join(clip("a"), clip("b", tracks = listOf(Track("mix", 0))))
        editor.setMuted("mic", true)
        assertNotNull(editor.state.problem)
        assertFalse(editor.state.canUndo)
        editor.setMuted("mix", true)
        assertNull(editor.state.problem)
        editor.setMuted("mic", true)
        assertNull(editor.state.problem)
        assertEquals(listOf(listOf(Sound(1)), emptyList()), preview.movies.last().pieces.map { it.sounds })
    }

    @Test fun an_area_on_a_clip_of_another_shape_is_where_it_was_drawn() {
        // A tall video in the middle of a wide one: its left edge is at 34%.
        val moved = HiddenBox(0.342f, 0f, 0.158f, 1f).onto(16 / 9f, 9 / 16f)
        assertEquals(0f, moved.x, 0.002f)
        assertEquals(0.5f, moved.w, 0.002f)
        assertEquals(1f, moved.h, 0f)
        assertEquals("beside it", 0f, HiddenBox(0f, 0f, 0.2f, 1f).onto(16 / 9f, 9 / 16f).w, 0f)
        val same = HiddenBox(0.3f, 0.3f, 0.2f, 0.2f)
        assertEquals(same.x, same.onto(16 / 9f, 16 / 9f).x, 1e-6f)
        val editor = join(clip("a"), clip("b", width = 1080, height = 1920))
        editor.addArea()
        editor.moveArea(editor.state.chosenArea!!, HiddenBox(0.342f, 0f, 0.158f, 1f))
        editor.save()
        val hidden = saved!!.movie(listOf(clip("a"), clip("b", width = 1080, height = 1920))) { it.id }.pieces.map { it.hidden.single().w }
        assertEquals(0.158f, hidden[0], 0.001f)
        assertEquals(0.5f, hidden[1], 0.002f)
    }

    @Test fun parts_from_the_pc_that_are_other_clips_stay() {
        val main = clip("a", sampleEdit(parts = listOf(Part("a", 0.0, 10.0), Part("b", 5.0, 8.0)), blur = listOf(box)))
        val other = clip("b")
        val editor = open(main, other)
        editor.addArea()
        editor.timeArea(editor.state.chosenArea!!, 0, 5_000)
        assertNotNull(editor.state.problem)
        editor.save()
        val edit = saved!!.toEdit(main)
        assertEquals(listOf("a", "b"), edit.parts.map { it.clip })
        assertEquals(listOf(null, null), edit.blur.map { it.during })
        assertEquals(listOf(2, 2), saved!!.movie(listOf(main, other)) { it.id }.pieces.map { it.hidden.size })
        val gone = clip("a", sampleEdit(parts = listOf(Part("a", 0.0, 1.0), Part(null, 0.0, 1.0))))
        assertThrows(CannotMake::class.java) { projectOf(gone, listOf(gone)) }
        assertThrows(CannotMake::class.java) { movieOf(gone, listOf(gone)) { it.id } }
    }

    @Test fun areas_follow_a_video_that_is_shorter_than_it_says() {
        val area = EditArea("x", box, 10_500, 11_000)
        val movie = Movie(listOf(Piece("a", 0, 10_000), Piece("b", 0, 5_000)), listOf(area, EditArea("y", box, 9_980, 10_100))).within { if (it == "a") 9_900 else 60_000 }
        assertEquals(listOf(9_900L, 5_000L), movie.pieces.map { it.endMs })
        assertEquals(listOf(10_400L to 10_900L, 9_900L to 9_900L, 9_900L to 10_000L).toSet(), movie.areas.map { it.fromMs to it.toMs }.toSet())
    }
}
