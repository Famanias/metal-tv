package io.github.famanias.metaltv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ChangeTest {
    private val at = "2026-12-30T09:00:00.123Z"
    private val clip = sampleClip(
        sampleDetails("a", "Old", "VALORANT", tags = listOf("Ranked", "ace"), note = "Hi", bookmarks = listOf(Bookmark(2000), Bookmark(9000, "Ace")))
            .copy(moments = listOf(Moment(2000, "bookmark", "hotkey"), Moment(5000, "kill", "valorant", "Triple Kill"), Moment(9000, "bookmark", "hotkey", "Ace"))),
    )

    @Test fun only_what_is_different_is_in_a_change() {
        assertNull(clip.edited(at, "Old", listOf("Ranked", "ace"), "Hi", false))
        assertNull("a title can't be empty", clip.edited(at, " \n", listOf("Ranked", "ace"), "Hi", false))
        val change = clip.edited(at, " New\n name ", listOf("ranked", "ace", "#Best  of"), "Hi", true)!!
        // As `PhoneChange` on the PC reads it.
        assertEquals(
            """{"at":"$at","clips":["a"],"title":"New name","favorite":true,"remove_tags":["Ranked"],"add_tags":["ranked","Best of"],"version":1}""",
            metalJson.encodeToString(change),
        )
        val after = clip.with(change).details!!
        assertEquals(listOf("ace", "ranked", "Best of"), after.tags)
        assertEquals(listOf("New name", "Hi", true), listOf(after.title, after.note, after.favorite))
        assertEquals(clip, clip.with(change.copy(clips = listOf("b"))))
    }

    @Test fun long_text_is_cut_as_on_the_pc() {
        assertEquals("🎮".repeat(32), tidyTag("#" + "🎮".repeat(40)))
        val change = clip.edited(at, "x".repeat(300), clip.tags, "n".repeat(20_000), false)!!
        assertEquals(listOf(200, 10_000), listOf(change.title!!.length, change.note!!.length))
    }

    @Test fun bookmarks_go_by_their_time() {
        val new = bookmark(clip, at, 2000, " Peek ")
        assertEquals(listOf(Bookmark(2001, "Peek")), new.bookmarks)
        assertEquals("a kill can be at the same time", 5000L, bookmark(clip, at, 5000, "").bookmarks.single().atMs)
        val named = clip.with(new).with(renamed(clip, at, 9000, "Clutch"))
        assertEquals(listOf("Bookmark", "Peek", "Triple Kill", "Clutch"), named.moments.map { it.name })
        val less = named.with(Change(at, listOf("a"), removeBookmarks = listOf(2000, 5000)))
        assertEquals(listOf(2001L, 5000L, 9000L), less.moments.map { it.atMs })
        assertEquals("for older phones", listOf(Bookmark(2001, "Peek"), Bookmark(9000, "Clutch")), less.details!!.bookmarks)
    }

    @Test fun details_from_an_older_pc_keep_their_bookmarks() {
        val old = clip.copy(details = clip.details!!.copy(moments = emptyList()))
        assertEquals(listOf(2000L, 3000L, 9000L), old.with(bookmark(old, at, 3000, "")).moments.map { it.atMs })
    }
}
