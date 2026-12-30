package io.github.famanias.metaltv

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

/**
 * Keeps the app running while it makes or sends videos, also with the screen off or another app in
 * front, and shows how far it is. The work itself is in [ClipSharer]. For the main thread.
 */
class ExportService : Service() {
    private var awake: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?) = null

    override fun onCreate() {
        here = this
        awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "metaltv:export").apply { acquire(LONGEST_MS) }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == CANCEL) running.values.toList().forEach { it.cancel() }
        val type = when {
            Build.VERSION.SDK_INT >= 35 -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING
            Build.VERSION.SDK_INT >= 29 -> ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            else -> 0
        }
        // Android wants this for every start, also if the work is over by now.
        try {
            ServiceCompat.startForeground(this, PROGRESS, progress(this), type)
        } catch (e: RuntimeException) {
            // Used up for today, or the app isn't in front anymore. The work goes on for as long as Android lets it.
            android.util.Log.w("MetalTv", "Exporting without a notification", e)
            stopSelf()
        }
        if (running.isEmpty()) stopSelf()
        return START_NOT_STICKY
    }

    /** Android only allows so many hours of this a day. */
    override fun onTimeout(startId: Int, type: Int) {
        running.values.toList().forEach { it.cancel() }
        stopSelf()
    }

    override fun onDestroy() {
        here = null
        awake?.run { if (isHeld) release() }
    }

    private class Running(val title: String, val work: Work, val cancel: () -> Unit)

    companion object {
        private const val CANCEL = "cancel"
        private const val PROGRESS = 1
        private const val LONGEST_MS = 60 * 60 * 1000L
        private var here: ExportService? = null
        private val running = LinkedHashMap<String, Running>()

        /** What's on the screen right now. That doesn't need a notification when it's done. */
        private val watched = mutableSetOf<String>()

        /** To call with each change of what's shared, by its [key]. */
        fun show(context: Context, key: String, title: String, state: ShareState, cancel: () -> Unit) {
            val work = state.work
            val old = running[key]
            if (work == null) {
                if (running.remove(key) == null) return
                if (running.isEmpty()) here?.stopSelf()
                val said = state.message ?: state.problem
                if (key !in watched && said != null) notify(context, key.hashCode(), about(context, DONE, title).setContentText(said).setStyle(NotificationCompat.BigTextStyle().bigText(said)).setAutoCancel(true).build())
                return
            }
            running[key] = Running(title, work, cancel)
            if (old == null && here == null) try {
                context.startForegroundService(Intent(context, ExportService::class.java))
            } catch (e: IllegalStateException) {
                android.util.Log.w("MetalTv", "Exporting without a service", e) // It was started from the background.
            }
            // Android drops them if there are too many.
            else if (here != null && (old?.work?.what != work.what || percent(old.work) != percent(work))) notify(context, PROGRESS, progress(context))
        }

        fun watch(context: Context, key: String, on: Boolean) {
            if (on) {
                watched += key
                context.getSystemService(NotificationManager::class.java).cancel(key.hashCode())
            } else watched -= key
        }

        private fun percent(work: Work) = work.fraction?.let { (it * 100).toInt() }

        private const val MAKING = "making"
        private const val DONE = "done"

        private fun about(context: Context, channel: String, title: String): NotificationCompat.Builder {
            context.getSystemService(NotificationManager::class.java).createNotificationChannels(
                listOf(
                    NotificationChannel(MAKING, "Making videos", NotificationManager.IMPORTANCE_LOW),
                    NotificationChannel(DONE, "Finished videos", NotificationManager.IMPORTANCE_DEFAULT),
                ),
            )
            val open = Intent(context, MainActivity::class.java).setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            return NotificationCompat.Builder(context, channel).setSmallIcon(R.drawable.ic_film).setContentTitle(title)
                .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
        }

        private fun progress(context: Context): Notification {
            val now = running.values.firstOrNull()
            val percent = now?.work?.let(::percent)
            val cancel = PendingIntent.getService(context, 0, Intent(context, ExportService::class.java).setAction(CANCEL), PendingIntent.FLAG_IMMUTABLE)
            return about(context, MAKING, now?.title ?: "Metal TV").setOngoing(true).setOnlyAlertOnce(true)
                .setContentText(now?.work?.what.orEmpty() + percent?.let { " • $it%" }.orEmpty())
                .setProgress(100, percent ?: 0, percent == null)
                .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
                .addAction(0, "Cancel", cancel).build()
        }

        private fun notify(context: Context, id: Int, what: Notification) = try {
            context.getSystemService(NotificationManager::class.java).notify(id, what)
        } catch (_: SecurityException) {
            // The user doesn't want any.
        }
    }
}
