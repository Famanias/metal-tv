package io.github.famanias.metaltv

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.graphics.PixelFormat
import android.graphics.Rect
import android.provider.Settings
import android.util.Log
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import android.view.WindowManager.LayoutParams
import androidx.core.animation.doOnEnd
import androidx.core.content.edit
import kotlin.math.hypot
import kotlin.math.roundToInt

/**
 * The floating button over the game, and the message after a tap. Only plain Views, because it's in
 * the recorder's process, which has to stay small.
 */
@SuppressLint("ClickableViewAccessibility", "RtlHardcoded") // A tap does call performClick, and the sides are those of the phone.
class ClipButton private constructor(private val context: Context, shown: Boolean, onTap: () -> Unit, private val onHide: () -> Unit) {
    private val windows = context.getSystemService(WindowManager::class.java)
    private val kept = context.getSharedPreferences("clip-button", Context.MODE_PRIVATE)
    private val button = ClipButtonView(context)
    private val message = ClipMessageView(context)
    private val cross = HideButtonView(context)
    private val where = window(LayoutParams.FLAG_NOT_FOCUSABLE)
    private var moving: ValueAnimator? = null
    private val hide = Runnable { message.animate().alpha(0f).setDuration(250).withEndAction { message.visibility = View.GONE } }

    init {
        button.setOnClickListener {
            it.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
            onTap()
        }
        button.setOnTouchListener(Drag())
        button.visibility = if (shown) View.VISIBLE else View.GONE
        message.visibility = View.GONE
        cross.visibility = View.GONE
    }

    /** The message still shows without it. */
    var shown = shown
        set(on) {
            field = on
            moving?.end()
            rest()
            update()
            button.visibility = if (on) View.VISIBLE else View.GONE
        }

    /** Android keeps such a window clear of its own bars and the camera, also when they come and go. */
    private fun window(flags: Int) = LayoutParams(
        LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT, LayoutParams.TYPE_APPLICATION_OVERLAY, flags, PixelFormat.TRANSLUCENT,
    ).apply { title = "Metal TV" }

    private fun open() {
        rest()
        // First, so that the button is dragged over it.
        windows.addView(cross, window(LayoutParams.FLAG_NOT_FOCUSABLE or LayoutParams.FLAG_NOT_TOUCHABLE).apply {
            gravity = Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL
            y = (16 * context.resources.displayMetrics.density).roundToInt()
        })
        windows.addView(button, where)
        val top = window(LayoutParams.FLAG_NOT_FOCUSABLE or LayoutParams.FLAG_NOT_TOUCHABLE).apply {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            y = (12 * context.resources.displayMetrics.density).roundToInt()
            // Android doesn't let touches through to the game under a window that is more solid.
            alpha = 0.8f
        }
        windows.addView(message, top)
    }

    /** At a side, where the user left it. It's a part of the height, so it also fits after the phone is turned. */
    private fun rest() {
        where.gravity = Gravity.TOP or if (kept.getBoolean("right", true)) Gravity.RIGHT else Gravity.LEFT
        where.x = 0
        where.y = 0
        where.verticalMargin = kept.getFloat("down", 0.42f)
    }

    private fun update() { if (button.isAttachedToWindow) windows.updateViewLayout(button, where) }

    fun saving(on: Boolean) { button.saving = on }

    fun say(text: String, good: Boolean) {
        message.removeCallbacks(hide)
        message.animate().cancel()
        message.say(text, good)
        message.alpha = 1f
        message.visibility = View.VISIBLE
        message.postDelayed(hide, 1_000L + 60 * text.length) // Time to read it.
    }

    fun close() {
        moving?.end()
        message.removeCallbacks(hide)
        for (view in listOf(cross, button, message)) runCatching { windows.removeViewImmediate(view) }
    }

    /** Follows the finger, then goes to the nearer side. */
    private inner class Drag : View.OnTouchListener {
        private val slop = ViewConfiguration.get(context).scaledTouchSlop
        private val area = Rect()
        private val spot = IntArray(2)
        private var fromX = 0f
        private var fromY = 0f
        /** Where the button is in [area] when it's touched. */
        private var startX = 0
        private var startY = 0
        private var dragging = false

        override fun onTouch(view: View, event: MotionEvent): Boolean {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    moving?.end()
                    fromX = event.rawX
                    fromY = event.rawY
                    view.getWindowVisibleDisplayFrame(area)
                    view.getLocationOnScreen(spot)
                    startX = spot[0] - area.left
                    startY = spot[1] - area.top
                    dragging = false
                    view.isPressed = true
                }
                MotionEvent.ACTION_MOVE -> follow(view, event)
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    // A quick flick on a busy phone can end without a move before it. That isn't a tap.
                    if (event.actionMasked == MotionEvent.ACTION_UP) follow(view, event)
                    view.isPressed = false
                    val drop = dragging && event.actionMasked == MotionEvent.ACTION_UP && isOverCross()
                    cross.visibility = View.GONE
                    if (drop) onHide() else if (dragging) settle() else if (event.actionMasked == MotionEvent.ACTION_UP) view.performClick()
                }
            }
            return true
        }

        private fun follow(view: View, event: MotionEvent) {
            val (dx, dy) = event.rawX - fromX to event.rawY - fromY
            if (!dragging && hypot(dx, dy) > slop) {
                dragging = true
                view.isPressed = false
                cross.visibility = View.VISIBLE
            }
            if (!dragging) return
            where.gravity = Gravity.TOP or Gravity.LEFT
            where.verticalMargin = 0f
            where.x = (startX + dx).roundToInt().coerceIn(0, (area.width() - view.width).coerceAtLeast(0))
            where.y = (startY + dy).roundToInt().coerceIn(0, (area.height() - view.height).coerceAtLeast(0))
            update()
            cross.near = isOverCross()
        }

        /** By where the button should be, because its window follows a little later. */
        private fun isOverCross(): Boolean {
            if (cross.visibility != View.VISIBLE || cross.width == 0) return false
            cross.getLocationOnScreen(spot)
            val dx = area.left + where.x + button.width / 2f - (spot[0] + cross.width / 2f)
            val dy = area.top + where.y + button.height / 2f - (spot[1] + cross.height / 2f)
            return hypot(dx, dy) < cross.width * 0.75f
        }

        private fun settle() {
            val most = area.width() - button.width
            val right = where.x > most / 2
            kept.edit {
                putBoolean("right", right)
                putFloat("down", where.y.toFloat() / area.height().coerceAtLeast(1))
            }
            moving = ValueAnimator.ofInt(where.x, if (right) most else 0).setDuration(180).apply {
                addUpdateListener {
                    where.x = it.animatedValue as Int
                    update()
                }
                doOnEnd {
                    rest()
                    update()
                }
                start()
            }
        }
    }

    companion object {
        fun allowed(context: Context) = Settings.canDrawOverlays(context)

        /** Null without the permission. Then the notification still saves clips. */
        fun show(context: Context, shown: Boolean, onTap: () -> Unit, onHide: () -> Unit): ClipButton? = try {
            if (allowed(context)) ClipButton(context, shown, onTap, onHide).apply { open() } else null
        } catch (e: RuntimeException) {
            Log.w(TAG, "No button", e)
            null
        }
    }
}
