package io.github.famanias.metaltv

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.content.res.Configuration
import android.graphics.Point
import android.hardware.display.DisplayManager
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.Process
import android.os.RemoteException
import android.util.Log
import android.view.Display
import androidx.core.content.IntentCompat
import java.util.concurrent.Executors

/**
 * Records the screen while the user plays, in a process of its own: the library can be closed
 * meanwhile, and stopping gives all the memory back. It keeps the last seconds in a [ReplayBuffer]
 * and saves them when the user taps the Clip button. [PhoneRecorder] starts it and hears from it.
 */
class RecorderService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private val saver = Executors.newSingleThreadExecutor()
    private val folder by lazy { PhoneFolder(this) }
    private var options = RecordOptions()
    private var game: Game? = null
    private var saved = 0
    private var running: Running? = null
    private var saving = false
    /** Between [stop] and [ended]. */
    private var ending = false
    /** Null if Android doesn't allow it. */
    private var button: ClipButton? = null
    /** How the last save went, for the notification while there is no button. */
    private var said: String? = null
    private var client: Messenger? = null

    /** What there is while recording. */
    private class Running(val projection: MediaProjection, val thread: HandlerThread, val replay: ReplayBuffer, val screen: ScreenRecorder) {
        val handler = Handler(thread.looper)
        @Volatile var sound: SoundRecorder? = null
        lateinit var turned: DisplayManager.DisplayListener
        lateinit var showDisplay: () -> Unit
    }

    private val inbox = Messenger(Handler(Looper.getMainLooper()) { message ->
        if (message.what == HELLO) {
            client = message.replyTo
            tell()
        }
        true
    })

    override fun onCreate() {
        super.onCreate()
        alive++
        saver.execute { folder.tidy() }
    }

    override fun onBind(intent: Intent): IBinder = inbox.binder

    override fun onUnbind(intent: Intent): Boolean {
        client = null
        return false
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            // Android wants to hear it for every start, also for one too many.
            START -> if (running == null) begin(intent) else foreground()
            SAVE -> save()
            SHOW -> showButton(true)
            HIDE -> showButton(false)
            STOP -> stop(null)
        }
        // From a button of a notification that was already on its way out.
        if (running == null && !ending) stopSelf()
        // Android's permission is only for this one time, so it can't be started again without the user.
        return START_NOT_STICKY
    }

    private fun begin(intent: Intent) {
        options = RecordOptions(
            intent.getIntExtra("seconds", 30), intent.getIntExtra("height", 720), intent.getIntExtra("fps", 30), intent.getBooleanExtra("microphone", false),
            intent.getBooleanExtra("button", true),
        )
        game = intent.getStringExtra("game")?.let { Game(it, intent.getStringExtra("name").orEmpty()) }
        try {
            // Has to be first: Android only hands out the screen to a service that says it's recording.
            foreground()
            val permission = IntentCompat.getParcelableExtra(intent, "permission", Intent::class.java)!!
            val projection = getSystemService(MediaProjectionManager::class.java).getMediaProjection(intent.getIntExtra("result", 0), permission)
                ?: throw SecurityException("No projection")
            running = record(projection)
        } catch (e: Exception) {
            Log.e(TAG, "Not started", e)
            stop("This phone couldn't start recording. Try again, or choose 720p and 30 fps.")
            return
        } catch (e: OutOfMemoryError) {
            Log.e(TAG, "No memory", e)
            stop("This phone doesn't have enough free memory for that. Choose shorter clips or 720p.")
            return
        }
        button = ClipButton.show(this, options.button, onTap = ::save, onHide = { showButton(false) })
        // It was made before the button.
        renew()
        tell()
    }

    /** For this recording only. The option is for all of them. */
    private fun showButton(on: Boolean) {
        val button = button ?: return
        if (button.shown == on) return
        button.shown = on
        if (!on) button.say("Save clips from the notification", true)
        said = null
        renew()
    }

    private fun renew() {
        if (running != null) getSystemService(NotificationManager::class.java).notify(NOTE, notification())
    }

    private fun foreground() {
        val notifications = getSystemService(NotificationManager::class.java)
        notifications.createNotificationChannel(
            // Without a sound, but not among the silent ones: those are at the bottom and folded, without their buttons.
            NotificationChannel(CHANNEL, "Recorder", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Shows while Metal TV records a game, and saves clips"
                setSound(null, null)
            },
        )
        if (Build.VERSION.SDK_INT >= 29) {
            var types = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
            if (Build.VERSION.SDK_INT >= 30 && options.microphone && SoundRecorder.allowed(this)) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            startForeground(NOTE, notification(), types)
        } else startForeground(NOTE, notification())
    }

    private fun notification(): Notification {
        fun open() = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE,
        )
        fun action(text: String, what: String) = Notification.Action.Builder(
            null, text, PendingIntent.getService(this, 0, Intent(this, RecorderService::class.java).setAction(what), PendingIntent.FLAG_IMMUTABLE),
        ).build()
        val clips = when (saved) { 0 -> "" 1 -> " 1 clip saved." else -> " $saved clips saved." }
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_clip_button)
            .setColor(0xFFF59E0B.toInt())
            .setContentTitle(if (game == null) "Recording your screen" else "Recording ${game!!.name}")
            .setContentText(said ?: "Tap ${if (button?.shown == true) "the floating button" else "Save Clip"} to save the last ${options.seconds} seconds.$clips")
            .setContentIntent(open())
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .addAction(action("Save Clip", SAVE))
            .apply { button?.let { addAction(if (it.shown) action("Hide Button", HIDE) else action("Show Button", SHOW)) } }
            .addAction(action("Stop", STOP))
            .apply { if (Build.VERSION.SDK_INT >= 31) setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE) }
            .build()
    }

    private fun record(projection: MediaProjection): Running {
        val tracks = SoundRecorder.most(options)
        val replay = ReplayBuffer(options.replayBytes(tracks), options.replaySamples(tracks), options.keepUs)
        val thread = HandlerThread("screen", Process.THREAD_PRIORITY_DISPLAY).apply { start() }
        val handler = Handler(thread.looper)
        val failed = { e: Exception ->
            Log.e(TAG, "Stopped", e)
            main.post { stop("Recording stopped because of a problem with this phone's video chip. Start it again to go on.") }
            Unit
        }
        val screen = ScreenRecorder(projection, options, replay, resources.displayMetrics.densityDpi, handler, failed)
        val new = Running(projection, thread, replay, screen)
        val displays = getSystemService(DisplayManager::class.java)

        fun show(width: Int, height: Int) = try {
            screen.show(width, height)
        } catch (e: Exception) {
            failed(e)
        }
        fun showDisplay() {
            // The app's own metrics may leave out the bars, or still be those from before the turn.
            @Suppress("DEPRECATION")
            val size = Point().also { displays.getDisplay(Display.DEFAULT_DISPLAY).getRealSize(it) }
            show(size.x, size.y)
        }
        new.showDisplay = ::showDisplay
        projection.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() {
                main.post { stop("Android stopped the recording. That also happens when you lock the phone.") }
            }

            // Also when the user chose a single app to record, which can have another size than the screen.
            override fun onCapturedContentResize(width: Int, height: Int) {
                show(width, height)
            }
        }, handler)
        new.turned = object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(id: Int) {}
            override fun onDisplayRemoved(id: Int) {}
            override fun onDisplayChanged(id: Int) {
                if (id == Display.DEFAULT_DISPLAY && Build.VERSION.SDK_INT < 34) showDisplay()
            }
        }
        displays.registerDisplayListener(new.turned, handler)
        handler.post { showDisplay() }
        new.sound = SoundRecorder.open(this, projection, options, replay)
        return new
    }

    private fun save() {
        val now = running ?: return
        if (saving) return
        saving = true
        button?.saving(true)
        saver.execute {
            val end = saveNow(now)
            main.post {
                saving = false
                button?.saving(false)
                end.fold(
                    onSuccess = {
                        saved++
                        say("Clip saved • ${formatSeconds(it.details.durationSecs, options.seconds)}", true)
                        tell()
                    },
                    onFailure = {
                        Log.w(TAG, "Not saved", it)
                        say(
                            when (it) {
                                is PhoneFolder.NoRoom -> "There isn't enough room on this phone."
                                is TooEarly -> "Nothing to save yet. Try again in a moment."
                                else -> "This phone couldn't save the clip."
                            },
                            false,
                        )
                    },
                )
            }
        }
    }

    private fun say(text: String, good: Boolean) {
        button?.say(text, good)
        said = text.takeIf { button?.shown != true }
        renew()
    }

    private class TooEarly : Exception()

    private fun saveNow(now: Running): Result<PhoneClip> = runCatching {
        val picture = now.screen.format ?: throw TooEarly()
        val part = now.replay.pin(options.seconds * 1_000_000L, System.nanoTime() / 1000) ?: throw TooEarly()
        try {
            // The screen may have been turned since the format was read.
            if (now.screen.format !== picture) throw TooEarly()
            val sound = now.sound?.formats()
            folder.save(now.replay, part, picture, sound.orEmpty(), now.sound?.kinds.orEmpty(), game, options.fps)
        } finally {
            now.replay.release()
        }
    }

    /** [problem] is null if the user wanted it. */
    private fun stop(problem: String?) {
        val old = running
        running = null
        if (old == null && problem == null) return
        ending = true
        button?.close()
        button = null
        if (old != null) {
            getSystemService(DisplayManager::class.java).unregisterDisplayListener(old.turned)
            // After a clip that is being saved.
            saver.execute {
                old.sound?.close()
                old.handler.post {
                    old.screen.close()
                    old.projection.stop()
                    old.thread.quitSafely()
                }
                old.thread.join(3_000)
                main.post { ended(problem) }
            }
        } else ended(problem)
    }

    private fun ended(problem: String?) {
        ending = false
        if (running != null) return
        val heard = tell(problem)
        stopForeground(STOP_FOREGROUND_REMOVE)
        // Someone in a game doesn't see the app.
        if (problem != null && !heard) getSystemService(NotificationManager::class.java).notify(
            PROBLEM,
            Notification.Builder(this, CHANNEL).setSmallIcon(R.drawable.ic_clip_button).setContentTitle("The recorder stopped")
                .setContentText(problem).setStyle(Notification.BigTextStyle().bigText(problem)).setAutoCancel(true)
                .setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)).build(),
        )
        stopSelf()
    }

    /** Tells the app's screens how it is. False if they're closed. */
    private fun tell(problem: String? = null): Boolean = try {
        client?.send(Message.obtain(null, STATE).apply {
            data = Bundle().apply {
                putBoolean("on", running != null)
                putString("game", game?.id)
                putString("name", game?.name)
                putInt("saved", saved)
                putString("problem", problem)
            }
        }) != null
    } catch (_: RemoteException) {
        client = null
        false
    }

    override fun onConfigurationChanged(to: Configuration) {
        super.onConfigurationChanged(to)
        // The listener may hear of a turn before this service has the new size.
        if (Build.VERSION.SDK_INT < 34) running?.run { handler.post { showDisplay() } }
    }

    override fun onDestroy() {
        // Android may also end the service by itself.
        running?.let { stop(null) }
        alive--
        // An empty process would stay in memory for a while. This is after the last clip is saved.
        saver.execute { main.postDelayed({ if (alive == 0) Process.killProcess(Process.myPid()) }, 1_500) }
        saver.shutdown()
        super.onDestroy()
    }

    companion object {
        const val START = "start"
        const val SAVE = "save"
        const val SHOW = "show"
        const val HIDE = "hide"
        const val STOP = "stop"
        const val HELLO = 1
        const val STATE = 2
        const val PROBLEM = 2
        private const val NOTE = 1
        private const val CHANNEL = "recording"

        /** How many of these there are in this process. A new one can start before the last one's process is gone. */
        private var alive = 0

        fun intent(context: Context, action: String) = Intent(context, RecorderService::class.java).setAction(action)
    }
}

/** `30 s` if it's the length that was asked for: a clip starts with a whole picture, so it can have a second more. */
fun formatSeconds(seconds: Double, asked: Int): String = "${if (seconds >= asked) asked else seconds.toInt().coerceAtLeast(1)} s"
