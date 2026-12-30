package io.github.famanias.metaltv

import android.os.Looper
import android.view.TextureView
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.SimpleBasePlayer
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture

/** Plays nothing: its video stays empty. */
@UnstableApi
class SamplePlayer(private val durationMs: Long = 120_000, private val size: VideoSize = VideoSize(1920, 1080)) :
    SimpleBasePlayer(Looper.getMainLooper()) {
    /** Every video it was given, with where it started. */
    val loaded = mutableListOf<Pair<MediaItem, Long>>()
    var released = false
    /** Loads forever. */
    var stalls = false
    var video: TextureView? = null
    private var play = false
    private var at = 0L
    private var index = 0
    var items = emptyList<MediaItem>(); private set
    private var speed = PlaybackParameters.DEFAULT
    private var phase = STATE_IDLE
    private var error: PlaybackException? = null

    fun become(phase: Int, error: PlaybackException? = null) {
        this.phase = phase
        this.error = error
        invalidateState()
    }

    override fun getState(): State = State.Builder()
        .setAvailableCommands(Player.Commands.Builder().addAllCommands().build())
        .setPlaylist(
            items.mapIndexed { i, item ->
                val cut = item.clippingConfiguration
                val length = if (cut.endPositionMs > 0) cut.endPositionMs - cut.startPositionMs else durationMs
                MediaItemData.Builder("video $i").setMediaItem(item).setDurationUs(length * 1000).build()
            },
        )
        .setCurrentMediaItemIndex(if (items.isEmpty()) androidx.media3.common.C.INDEX_UNSET else index)
        .setPlayWhenReady(play, PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST)
        .setPlaybackState(phase).setPlayerError(error)
        .setContentPositionMs(at).setPlaybackParameters(speed)
        .setVideoSize(if (phase == STATE_READY) size else VideoSize.UNKNOWN)
        .build()

    private fun done(): ListenableFuture<*> = Futures.immediateVoidFuture()

    override fun handleSetMediaItems(mediaItems: List<MediaItem>, startIndex: Int, startPositionMs: Long): ListenableFuture<*> {
        at = startPositionMs.coerceAtLeast(0)
        items = mediaItems.toList()
        index = startIndex.coerceAtLeast(0)
        loaded += mediaItems[index] to at
        return done()
    }

    override fun handlePrepare(): ListenableFuture<*> { phase = if (stalls) STATE_BUFFERING else STATE_READY; error = null; return done() }
    override fun handleSetPlayWhenReady(playWhenReady: Boolean): ListenableFuture<*> { play = playWhenReady; return done() }
    override fun handleSeek(mediaItemIndex: Int, positionMs: Long, seekCommand: Int): ListenableFuture<*> {
        at = positionMs
        index = mediaItemIndex.coerceAtLeast(0)
        if (phase == STATE_ENDED) phase = STATE_READY
        return done()
    }
    override fun handleSetPlaybackParameters(playbackParameters: PlaybackParameters): ListenableFuture<*> {
        speed = playbackParameters
        return done()
    }
    override fun handleSetVideoOutput(videoOutput: Any): ListenableFuture<*> {
        video = videoOutput as TextureView
        // Only when drawn into a bitmap, as in tests, it would keep the size it was first drawn with.
        @Suppress("DEPRECATION") video!!.addOnLayoutChangeListener { view, _, _, _, _, _, _, _, _ -> view.destroyDrawingCache() }
        return done()
    }
    override fun handleClearVideoOutput(videoOutput: Any?): ListenableFuture<*> = done()
    override fun handleRelease(): ListenableFuture<*> { released = true; return done() }
}
