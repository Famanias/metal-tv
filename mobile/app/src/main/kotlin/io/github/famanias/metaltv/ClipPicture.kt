package io.github.famanias.metaltv

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/** Pictures that were just on screen, so scrolling back doesn't read them again. */
internal val recentPictures = object : LruCache<String, ImageBitmap>((Runtime.getRuntime().maxMemory() / 8).toInt()) {
    override fun sizeOf(key: String, value: ImageBitmap) = value.asAndroidBitmap().allocationByteCount
}

/** A clip's preview, about [width] pixels wide. Without a [file] it's a dark area with a play icon. */
@Composable
fun ClipPicture(file: File?, width: Int, modifier: Modifier = Modifier) {
    // An older picture may show what is hidden by now, so it's gone as soon as the file or its date changes.
    val key = file?.let { "${it.path} ${it.lastModified()} ${it.length()} $width" }
    var picture by remember(key) { mutableStateOf(key?.let(recentPictures::get)) }
    LaunchedEffect(key) {
        if (key == null || picture != null) return@LaunchedEffect
        picture = withContext(Dispatchers.IO) { readPicture(file, width) }?.also { recentPictures.put(key, it) }
    }
    Box(modifier.background(Metal.Control), Alignment.Center) {
        when (val shown = picture) {
            null -> MetalIcon(R.drawable.ic_play, null, Metal.BorderStrong, 44.dp)
            else -> Image(shown, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        }
    }
}

private fun readPicture(file: File, width: Int): ImageBitmap? {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.path, options)
    options.inSampleSize = (options.outWidth / width).coerceAtLeast(1).takeHighestOneBit()
    options.inJustDecodeBounds = false
    return BitmapFactory.decodeFile(file.path, options)?.asImageBitmap()?.apply { prepareToDraw() }
}
