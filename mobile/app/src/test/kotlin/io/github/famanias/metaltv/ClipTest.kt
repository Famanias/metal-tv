package io.github.famanias.metaltv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.Instant
import java.time.ZoneOffset
import java.time.ZonedDateTime

class ClipTest {
    /** As the PC writes it. */
    private val json = """{"version":1,"id":"a1","title":"Ascent 1v4 Clutch","game":"VALORANT",
        "created_at":"2026-12-23T07:34:00.123456789Z","duration_secs":30.0,"size_bytes":5,"width":1920,"height":1080,"fps":60,
        "tracks":[{"kind":"mix","stream":0,"gain":1.0,"muted":false}],"tags":["clutch"],"note":"n","favorite":true,
        "bookmarks":[{"at_ms":4100,"kind":"bookmark","source":"hotkey","label":""}],
        "edit":{"parts":[{"clip":null,"start":0.5,"end":2.0}],"blur":[{"x":0.1,"y":0.2,"w":0.3,"h":0.4,"style":"heavy"}],
        "volumes":[{"kind":"mic","gain":0.0,"muted":true}],"trim":[1.0,9.5],"thumbnail_at":null},
        "edit_unreadable":false,"outdated_export":false,"video":"v1","picture":"p1"}"""

    @Test fun reads_what_the_pc_writes() {
        val (details, problem) = readDetails(json)
        assertNull(problem)
        assertEquals("Ascent 1v4 Clutch", details!!.title)
        assertEquals(listOf(Bookmark(4100)), details.bookmarks)
        assertEquals(HiddenBox(0.1f, 0.2f, 0.3f, 0.4f), details.edit!!.blur.single())
        assertEquals(Volume("mic", 0f, true), details.edit.volumes.single())
        assertEquals(listOf(1.0, 9.5), details.edit.trim)
        assertEquals(Kind.Clip, details.kind)
        assertEquals("from before it was added", "", details.map)
        assertEquals(Kind.Export, readDetails(json.replace("\"id\"", "\"kind\":\"export\",\"id\"")).first!!.kind)
    }

    @Test fun never_guesses_when_it_cannot_read_something() {
        assertEquals(null to NoDetails.NeedsUpdate, readDetails(json.replace("\"version\":1", "\"version\":2")))
        // A later version may look quite different.
        assertEquals(null to NoDetails.NeedsUpdate, readDetails("""{"version":2,"clips":[]}"""))
        for (broken in listOf("", "[]", "{}", json.dropLast(9), json.replace("\"blur\"", "\"hidden\""),
            json.replace("\"edit_unreadable\":false,", ""), json.replace("2026-12-23T07", "yesterday"))) {
            assertEquals(null to NoDetails.Unreadable, readDetails(broken))
        }
    }

    @Test fun says_things_as_the_pc_does() {
        val now = ZonedDateTime.of(2026, 12, 23, 15, 42, 0, 0, ZoneOffset.UTC)
        fun at(text: String) = formatWhen(Instant.parse(text), now)
        assertEquals("Today 00:05", at("2026-12-23T00:05:00Z"))
        assertEquals("Yesterday 23:59", at("2026-12-22T23:59:00Z"))
        assertEquals("Dec 09 08:30", at("2026-12-09T08:30:00Z"))
        assertEquals("Dec 19, 2025", at("2025-12-19T08:30:00Z"))
        assertEquals("02:00", formatDuration(119.6))
        assertEquals("90:00", formatDuration(5400.0))
        assertEquals("210 MB", formatBytes(210L shl 20))
        assertEquals("9.8 GB", formatBytes(10_522_669_875))
    }

    @Test fun a_made_up_title_is_not_shown() {
        val clip = Clip("a", "v", "x.mp4", 1, "2026-12-23T07:34:00Z", readDetails(json).first)
        val now = ZonedDateTime.of(2026, 12, 23, 15, 42, 0, 0, ZoneOffset.UTC)
        assertEquals("Ascent 1v4 Clutch", clip.heading)
        assertEquals("VALORANT • Today 07:34", clip.subline(now))
        val mirage = clip.copy(details = readDetails(json.replace("\"id\"", "\"map\":\"Mirage\",\"id\"")).first)
        assertEquals("VALORANT • Mirage • Today 07:34", mirage.subline(now))
        assertEquals(listOf(mirage), filterClips(listOf(clip, mirage), Filters("mirage clutch")))
        val auto = clip.copy(details = clip.details!!.copy(title = "VALORANT_2026-12-23_07-34-00"))
        assertEquals("VALORANT", auto.heading)
        assertEquals("Today 07:34", auto.subline(now))
        val kills = auto.copy(details = auto.details!!.copy(title = "VALORANT Triple Kill_2026-12-23_07-34-00"))
        assertEquals("VALORANT Triple Kill", kills.heading)
        assertEquals("Today 07:34", kills.subline(now))
        // As the file name has it.
        val replaced = kills.details!!.copy(game = "A: B", title = "A_ B Ace_2026-12-23_07-34-00")
        assertEquals("A_ B Ace", kills.copy(details = replaced).heading)
        // Another game whose name starts the same.
        assertEquals("VAL", kills.copy(details = kills.details!!.copy(game = "VAL")).heading)
        assertEquals("x", clip.copy(details = null).heading)
    }
}
