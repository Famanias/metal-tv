package io.github.famanias.metaltv

import android.Manifest
import android.app.Activity
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.RemoteException
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContract
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat
import androidx.core.content.edit
import androidx.core.graphics.drawable.toBitmap
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.util.UUID
import kotlin.coroutines.resume

/** The app's side of [RecorderService]: what the user chose, asking for permissions, and how it's going. [onSaved] is called for each new clip. */
class PhoneRecorder(private val context: Context, private val onSaved: () -> Unit) {
    private val kept = context.getSharedPreferences("recorder", Context.MODE_PRIVATE)
    private val mutable = MutableStateFlow(
        RecorderState(
            options = RecordOptions(
                kept.getInt("seconds", 30), kept.getInt("height", 720), kept.getInt("fps", 30), kept.getBoolean("microphone", false),
                kept.getBoolean("button", true),
            ),
        ),
    )
    val state: StateFlow<RecorderState> = mutable

    /** Asks before the page where Android lets apps draw over others, because that page explains nothing. */
    val askForButton = MutableStateFlow<CompletableDeferred<Boolean>?>(null)
    private var starting: Job? = null

    fun setOptions(to: RecordOptions) {
        mutable.update { it.copy(options = to) }
        kept.edit { putInt("seconds", to.seconds).putInt("height", to.height).putInt("fps", to.fps).putBoolean("microphone", to.microphone).putBoolean("button", to.button) }
    }

    // While the app is open it listens to the service, if that runs. It never starts it by listening.

    private var bound = false
    private val ears = Messenger(Handler(Looper.getMainLooper()) { message ->
        if (message.what == RecorderService.STATE) hear(message)
        true
    })
    private val connection = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, service: IBinder) = try {
            Messenger(service).send(Message.obtain(null, RecorderService.HELLO).apply { replyTo = ears })
        } catch (_: RemoteException) {
        }

        override fun onServiceDisconnected(name: ComponentName) = over()

        // This connection never comes back, so make a new one for the next start.
        override fun onBindingDied(name: ComponentName) {
            over()
            if (bound) { unlisten(); listen() }
        }
    }

    private fun hear(message: Message) {
        val say = message.data
        val now = if (!say.getBoolean("on")) Recording.Off(say.getString("problem"))
        else Recording.On(say.getString("game")?.let { Game(it, say.getString("name").orEmpty()) }, say.getInt("saved"))
        mutable.update { it.copy(recording = now) }
        onSaved()
    }

    /** The service is gone. If it had a reason, it said so before. */
    private fun over() = mutable.update { if (it.recording is Recording.On) it.copy(recording = Recording.Off()) else it }

    fun listen() {
        if (bound) return
        bound = context.bindService(Intent(context, RecorderService::class.java), connection, 0)
    }

    fun unlisten() {
        if (!bound) return
        bound = false
        context.unbindService(connection)
        // Nobody says when it stops from now on. The next [listen] brings the state back.
        over()
    }

    suspend fun findGames() {
        val games = withContext(Dispatchers.IO) { installedGames(context.packageManager, context.packageName) }
        mutable.update { it.copy(games = games) }
    }

    suspend fun icon(game: Game): ImageBitmap? = withContext(Dispatchers.IO) {
        try {
            context.packageManager.getApplicationIcon(game.id).toBitmap(144, 144).asImageBitmap()
        } catch (_: PackageManager.NameNotFoundException) {
            null
        }
    }

    /** Asks Android for what's missing, starts recording, and opens the [game]. */
    fun start(activity: ComponentActivity, game: Game?) {
        if (starting?.isActive == true || mutable.value.recording !is Recording.Off) return
        starting = activity.lifecycleScope.launch {
            mutable.update { it.copy(recording = Recording.Starting) }
            var problem: String? = null
            try {
                problem = begin(activity, game)
            } finally {
                mutable.update { if (it.recording is Recording.Starting) it.copy(recording = Recording.Off(problem)) else it }
            }
        }
    }

    /** Returns what went wrong, if the user needs to know. */
    private suspend fun begin(activity: ComponentActivity, game: Game?): String? {
        val options = mutable.value.options
        // Android has one permission for the microphone and for the sound of other apps.
        val wanted = listOfNotNull(
            Manifest.permission.RECORD_AUDIO.takeIf { Build.VERSION.SDK_INT >= 29 || options.microphone },
            "android.permission.POST_NOTIFICATIONS".takeIf { Build.VERSION.SDK_INT >= 33 },
        ).filter { context.checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (wanted.isNotEmpty()) activity.ask(RequestMultiplePermissions(), wanted.toTypedArray())

        if (!options.button && !context.getSystemService(NotificationManager::class.java).areNotificationsEnabled()) {
            return "Without the Clip button, clips are saved from the recorder's notification. Allow notifications for Metal TV, or turn on Show Clip button."
        }
        if (options.button && !ClipButton.allowed(context)) {
            val answer = CompletableDeferred<Boolean>()
            askForButton.value = answer
            val yes = try { answer.await() } finally { askForButton.value = null }
            if (!yes) return null
            val page = Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, "package:${context.packageName}".toUri())
            try {
                activity.ask(StartActivityForResult(), page)
            } catch (_: android.content.ActivityNotFoundException) {
                // Some phones don't have it. The notification saves clips too.
            }
        }

        val screens = context.getSystemService(MediaProjectionManager::class.java)
        val answer = activity.ask(StartActivityForResult(), screens.createScreenCaptureIntent())
        val permission = answer.data
        if (answer.resultCode != Activity.RESULT_OK || permission == null) return null
        ContextCompat.startForegroundService(
            context,
            RecorderService.intent(context, RecorderService.START)
                .putExtra("result", answer.resultCode).putExtra("permission", permission)
                .putExtra("seconds", options.seconds).putExtra("height", options.height).putExtra("fps", options.fps)
                .putExtra("microphone", options.microphone).putExtra("button", options.button).putExtra("game", game?.id).putExtra("name", game?.name),
        )
        // Not before it runs: Android only gives the microphone to an app that is open.
        val now = withTimeoutOrNull(30_000) { state.map { it.recording }.first { it !is Recording.Starting } }
            ?: return "The recorder didn't start. Try again."
        if (now is Recording.On && game != null) {
            val open = context.packageManager.getLaunchIntentForPackage(game.id) ?: return null
            try {
                activity.startActivity(open)
            } catch (_: android.content.ActivityNotFoundException) {
            }
        }
        return null
    }

    fun stop() {
        if (mutable.value.recording is Recording.On) context.startService(RecorderService.intent(context, RecorderService.STOP))
    }
}

/** Opens one of Android's pages and waits for the answer. */
private suspend fun <I, O> ComponentActivity.ask(what: ActivityResultContract<I, O>, input: I): O {
    lateinit var launcher: ActivityResultLauncher<I>
    try {
        return suspendCancellableCoroutine { go ->
            launcher = activityResultRegistry.register("recorder-${UUID.randomUUID()}", what) { go.resume(it) }
            launcher.launch(input)
        }
    } finally {
        launcher.unregister()
    }
}

/** What the phone lists as games, by name. */
fun installedGames(packages: PackageManager, self: String): List<Game> =
    packages.queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0)
        .map { it.activityInfo.applicationInfo }
        .filter { it.packageName != self && it.isGame }
        .distinctBy { it.packageName }
        .map { Game(it.packageName, it.loadLabel(packages).toString()) }
        .sortedBy { it.name.lowercase() }

@Suppress("DEPRECATION") // Older games only have the flag.
private val ApplicationInfo.isGame get() = category == ApplicationInfo.CATEGORY_GAME || flags and ApplicationInfo.FLAG_IS_GAME != 0

@Composable
fun RecordRoute(onBack: () -> Unit) {
    val activity = LocalActivity.current as? ComponentActivity
    val recorder = (LocalContext.current.applicationContext as App).recorder
    val state by recorder.state.collectAsStateWithLifecycle()
    // Again after coming back, because a game may have been installed.
    LifecycleStartEffect(recorder) {
        val finding = lifecycleScope.launch { recorder.findGames() }
        onStopOrDispose { finding.cancel() }
    }
    fun start(game: Game?) { activity?.let { recorder.start(it, game) } }
    RecordScreen(state, recorder::icon, recorder::setOptions, ::start, { start(null) }, recorder::stop, onBack)

    val asked by recorder.askForButton.collectAsStateWithLifecycle()
    asked?.let { answer ->
        Question(
            "Allow the Clip button?",
            "It floats over your game, and saves a clip when you tap it. On the next page, find Metal TV and turn on \"Display over other apps\".",
            "Continue", { answer.complete(true) },
            onClose = { answer.complete(false) }, // Does nothing after the answer above.
        )
    }
}
