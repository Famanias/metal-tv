package io.github.famanias.metaltv

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.ComposeContentTestRule
import java.io.File

/** A phone of today, for `@Config(qualifiers = PHONE)`. */
const val PHONE = "w411dp-h891dp-xxhdpi"

/** Robolectric's own code crashes at times if two threads read its first pictures at once, so one is read before. */
private val firstPicture by lazy {
    val file = File.createTempFile("first", ".png")
    file.outputStream().use { Bitmap.createBitmap(2, 2, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
    BitmapFactory.decodeFile(file.path).also { file.delete() }
}

fun ComposeContentTestRule.show(screen: @Composable () -> Unit) {
    firstPicture
    setContent { MetalTheme { Box(Modifier.fillMaxSize().background(Metal.Canvas)) { screen() } } }
}

/** Saves what the screen looks like in `app/build/shots`, to look at. Dialogs and sheets are on top of the page. */
fun ComposeContentTestRule.shot(name: String) {
    waitForIdle()
    val windows = onAllNodes(isRoot())
    for (i in windows.fetchSemanticsNodes().indices) {
        val file = File(System.getProperty("shots")!!, if (i == 0) "$name.png" else "$name-$i.png")
        file.parentFile!!.mkdirs()
        // `captureToImage` waits for a frame that never comes here.
        val view = (windows[i].fetchSemanticsNode().root as ViewRootForTest).view.rootView
        val picture = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
        view.draw(Canvas(picture))
        file.outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
