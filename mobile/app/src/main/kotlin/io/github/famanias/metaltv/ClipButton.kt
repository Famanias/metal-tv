package io.github.famanias.metaltv

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.graphics.PixelFormat
import android.graphics.Point
import android.hardware.display.DisplayManager
import android.os.Build
import android.provider.Settings
import android.util.Log
import android.view.Display
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import android.view.WindowManager.LayoutParams
import androidx.core.content.edit
import kotlin.math.hypot
import kotlin.math.roundToInt

/**
 * The floating button over the game, and the message after a tap. Only plain Views, because it's in
 * the recorder's process, which has to stay small.
 */
@SuppressLint("ClickableViewAccessibility") // A tap does call performClick.
class ClipButton private constructor(private val context: Context, onTap: () -> Unit) {
    private val windows = context.getSystemService(WindowManager::class.java)
    private val kept = context.getSharedPreferences("clip-button", Context.MODE_PRIVATE)
    private val button = ClipButtonView(context)
    private val message = ClipMessageView(context)
    private val where = window(LayoutParams.FLAG_NOT_FOCUSABLE).apply { gravity = Gravity.TOP or Gravity.LEFT }
    private var moving: ValueAnimator? = null
    private val hide = Runnable { message.animate().alpha(0f).setDuration(250).withEndAction { message.visibility = View.GONE } }

    init {
        button.contentDescription = "Save a clip"
        button.setOnClickListener {
            it.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
            onTap()
        }
        button.setOnTouchListener(Drag())
        message.visibility = View.GONE
    }

    private fun window(flags: Int) = LayoutParams(
        LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT, LayoutParams.TYPE_APPLICATION_OVERLAY,
        flags or LayoutParams.FLAG_LAYOUT_IN_SCREEN or LayoutParams.FLAG_LAYOUT_NO_LIMITS, PixelFormat.TRANSLUCENT,
    ).apply {
        title = "Metal TV"
        if (Build.VERSION.SDK_INT >= 28) layoutInDisplayCutoutMode = LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
    }

    private fun open() {
        button.measure(0, 0)
        place()
        windows.addView(button, where)
        val top = window(LayoutParams.FLAG_NOT_FOCUSABLE or LayoutParams.FLAG_NOT_TOUCHABLE).apply {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            y = (24 * context.resources.displayMetrics.density).roundToInt()
            // Android doesn't let touches through to the game under a window that is more solid.
            alpha = 0.8f
        }
        windows.addView(message, top)
    }

    private fun screen() = Point().also {
        @Suppress("DEPRECATION") // The new way needs Android 11.
        context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY).getRealSize(it)
    }

    /** Where the user left it, also after the phone was turned. */
    fun place() {
        moving?.cancel()
        val screen = screen()
        where.x = if (kept.getBoolean("right", true)) screen.x - button.measuredWidth else 0
        where.y = ((screen.y - button.measuredHeight) * kept.getFloat("down", 0.5f)).roundToInt()
        if (button.isAttachedToWindow) windows.updateViewLayout(button, where)
    }

    fun saving(on: Boolean) { button.saving = on }

    fun say(text: String, good: Boolean) {
        message.removeCallbacks(hide)
        message.animate().cancel()
        message.say(text, good)
        message.alpha = 1f
        message.visibility = View.VISIBLE
        message.postDelayed(hide, if (good) 1_800 else 3_500)
    }

    fun close() {
        moving?.cancel()
        message.removeCallbacks(hide)
        for (view in listOf(button, message)) runCatching { windows.removeViewImmediate(view) }
    }

    /** Follows the finger, then goes to the nearer side. */
    private inner class Drag : View.OnTouchListener {
        private val slop = ViewConfiguration.get(context).scaledTouchSlop
        private var fromX = 0f
        private var fromY = 0f
        private var startX = 0
        private var startY = 0
        private var dragging = false

        override fun onTouch(view: View, event: MotionEvent): Boolean {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    moving?.cancel()
                    fromX = event.rawX
                    fromY = event.rawY
                    startX = where.x
                    startY = where.y
                    dragging = false
                    view.isPressed = true
                }
                MotionEvent.ACTION_MOVE -> {
                    val (dx, dy) = event.rawX - fromX to event.rawY - fromY
                    if (!dragging && hypot(dx, dy) > slop) {
                        dragging = true
                        view.isPressed = false
                    }
                    if (dragging) {
                        val screen = screen()
                        where.x = (startX + dx).roundToInt().coerceIn(0, (screen.x - view.width).coerceAtLeast(0))
                        where.y = (startY + dy).roundToInt().coerceIn(0, (screen.y - view.height).coerceAtLeast(0))
                        windows.updateViewLayout(view, where)
                    }
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    view.isPressed = false
                    if (dragging) settle() else if (event.actionMasked == MotionEvent.ACTION_UP) view.performClick()
                }
            }
            return true
        }

        private fun settle() {
            val screen = screen()
            val right = where.x + button.width / 2 > screen.x / 2
            kept.edit {
                putBoolean("right", right)
                putFloat("down", where.y.toFloat() / (screen.y - button.height).coerceAtLeast(1))
            }
            moving = ValueAnimator.ofInt(where.x, if (right) screen.x - button.width else 0).setDuration(180).apply {
                addUpdateListener {
                    where.x = it.animatedValue as Int
                    if (button.isAttachedToWindow) windows.updateViewLayout(button, where)
                }
                start()
            }
        }
    }

    companion object {
        fun allowed(context: Context) = Settings.canDrawOverlays(context)

        /** Null without the permission. Then the notification still saves clips. */
        fun show(context: Context, onTap: () -> Unit): ClipButton? = try {
            if (allowed(context)) ClipButton(context, onTap).apply { open() } else null
        } catch (e: RuntimeException) {
            Log.w(TAG, "No button", e)
            null
        }
    }
}
