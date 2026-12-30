package io.github.famanias.metaltv

import android.graphics.Color
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.lang.reflect.Proxy

/** Opens a clip in the whole app, edits it, saves and watches it, with the phone's real decoders. */
@RunWith(AndroidJUnit4::class)
@androidx.annotation.OptIn(UnstableApi::class)
class SaveAndPlayTest {
    private val test = InstrumentationRegistry.getInstrumentation()
    private val context = test.targetContext
    private fun file(name: String) = File(context.cacheDir, "saved-$name").also { to -> test.context.assets.open(name).use { from -> to.outputStream().use(from::copyTo) } }
    private val file = file("clip.mp4")
    private val tall = file("tall.mp4")

    private val details = ClipDetails(
        DETAILS_VERSION, "saved", "Ace", "VALORANT", "2026-12-30T12:00:00Z", 4.0, 640, 360,
        listOf("mix", "game", "voice", "mic").mapIndexed { i, kind -> Track(kind, i) }, emptyList(), "", false, emptyList(),
        Edit(emptyList(), emptyList(), emptyList(), null), editUnreadable = false, outdatedExport = false, picture = null,
    )
    private val clip = Clip("saved", "video-saved", "saved.mp4", file.length(), details.createdAt, details)

    private val other = Clip(
        "other", "video-other", "other.mp4", tall.length(), details.createdAt,
        details.copy(id = "other", title = "Second", durationSecs = 3.0, width = 360, height = 640, tracks = listOf(Track("mix", 0))),
    )

    /** Whatever is saved, half a second goes at both ends. The screens hear of it [lateMs] later. With null it's saved as it is. */
    private fun storeOf(lateMs: Long?): ClipStore {
        val state = MutableStateFlow(StoreState(Account.Connected("player@example.com"), listOf(clip, other), downloads = mapOf(clip.id to Download.Done(file.length()), other.id to Download.Done(tall.length()))))
        fun save(edit: Edit) { state.value = state.value.copy(clips = listOf(clip.copy(details = details.copy(edit = edit)), other)) }
        fun fileOf(clip: Any?) = if ((clip as Clip).id == other.id) tall else file
        return Proxy.newProxyInstance(ClipStore::class.java.classLoader, arrayOf(ClipStore::class.java)) { self, method, given ->
            when (method.name) {
                "equals" -> self === given[0]
                "hashCode" -> System.identityHashCode(self)
                "toString" -> "store"
                "getState" -> state
                "video" -> fileOf(given[0])
                "videoUri" -> Uri.fromFile(fileOf(given[0]))
                "getPlayerSource" -> DefaultDataSource.Factory(context)
                "latest" -> given[0]
                "saveEdit" -> {
                    val shorter = details.edit!!.copy(trim = listOf(0.5, 3.5))
                    when (lateMs) {
                        null -> save(given[1] as Edit)
                        0L -> save(shorter)
                        else -> Handler(Looper.getMainLooper()).postDelayed({ save(shorter) }, lateMs)
                    }
                    null
                }
                else -> null
            }
        } as ClipStore
    }

    private fun all(from: AccessibilityNodeInfo? = test.uiAutomation.rootInActiveWindow): List<AccessibilityNodeInfo> =
        if (from == null) emptyList() else listOf(from) + (0 until from.childCount).flatMap { all(from.getChild(it)) }

    private val AccessibilityNodeInfo.says get() = listOfNotNull(text, contentDescription).joinToString(" ")

    private fun <T : Any> waitFor(what: String, get: () -> T?): T {
        val until = System.currentTimeMillis() + 20_000
        while (System.currentTimeMillis() < until) {
            get()?.let { return it }
            Thread.sleep(50)
        }
        throw AssertionError("No $what. The screen says ${all().map { it.says }.filter { it.isNotEmpty() }}")
    }

    private fun tap(name: String) = waitFor(name) {
        var at = all().firstOrNull { it.says == name || it.says.startsWith("$name ") }
        while (at != null && !at.isClickable) at = at.parent
        at?.takeIf { it.isEnabled && it.performAction(AccessibilityNodeInfo.ACTION_CLICK) }
    }

    private fun watch(length: String) {
        waitFor("playing of $length") { all().firstOrNull { Regex("00:0[1-9] / $length").matches(it.says) } }
        val picture = test.uiAutomation.takeScreenshot()
        val bright = (picture.height / 10 until picture.height / 2 step 20).count { y -> picture.getPixel(picture.width / 2, y).let { Color.red(it) + Color.green(it) + Color.blue(it) } > 200 }
        assertTrue("There's no picture", bright > 3)
    }

    private fun saveAndWatch(lateMs: Long) {
        ActivityScenario.launch(ComponentActivity::class.java).use { screen ->
            val store = storeOf(lateMs)
            screen.onActivity { it.setContent { MetalTheme { MetalApp(store) {} } } }
            tap("Ace")
            watch("00:04")
            repeat(2) {
                tap("Edit")
                waitFor("editor") { all().firstOrNull { it.says == "Save" } }
                tap("Play")
                waitFor("preview") { all().firstOrNull { Regex("00:0[1-9] / .*").matches(it.says) } }
                tap("Save")
                watch("00:03")
            }
        }
    }

    @Test fun it_plays_right_after_saving() = saveAndWatch(0)
    @Test fun it_plays_when_the_edit_arrives_a_moment_later() = saveAndWatch(40)
    @Test fun it_plays_when_the_edit_arrives_while_it_plays() = saveAndWatch(600)

    @Test fun a_clip_added_in_the_editor_plays_after_saving() {
        ActivityScenario.launch(ComponentActivity::class.java).use { screen ->
            val store = storeOf(null)
            screen.onActivity { it.setContent { MetalTheme { MetalApp(store) {} } } }
            tap("Ace")
            watch("00:04")
            tap("Edit")
            tap("Add Clip")
            tap("Second")
            tap("Add 1")
            waitFor("two parts") { all().firstOrNull { it.says == "Move Left" } }
            tap("Play")
            // It starts where the new clip does.
            waitFor("preview of it") { all().firstOrNull { Regex("00:0[5-7] / 00:07").matches(it.says) } }
            tap("Save")
            watch("00:07")
            waitFor("playing of the other clip") { all().firstOrNull { Regex("00:0[5-7] / 00:07").matches(it.says) } }
            watch("00:07")
        }
    }
}
