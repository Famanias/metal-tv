package io.github.famanias.metaltv

import android.content.Context
import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSource
import kotlinx.coroutines.flow.MutableStateFlow
import java.io.File

/** The user's own Google Drive, and what's kept of it on this phone. */
class DriveStore(context: Context) : ClipStore {
    override val state = MutableStateFlow(StoreState(Account.None()))
    override fun connect(activity: ComponentActivity) = TODO()
    override fun disconnect() = TODO()
    override fun refresh() {}
    override fun setWifiOnly(on: Boolean) = TODO()
    override fun download(clip: Clip) = TODO()
    override fun cancelDownload(clip: Clip) = TODO()
    override fun removeDownload(clip: Clip) = TODO()
    override fun removeAllDownloads() = TODO()
    override fun picture(clip: Clip): File? = null
    override fun video(clip: Clip): File? = null
    override fun videoUri(clip: Clip): Uri = TODO()
    @get:UnstableApi
    override val playerSource: DataSource.Factory get() = TODO()
    override suspend fun latest(clip: Clip): Clip = TODO()
}
