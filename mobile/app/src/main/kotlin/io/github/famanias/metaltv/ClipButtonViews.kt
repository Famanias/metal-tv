package io.github.famanias.metaltv

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.view.View

// Over a game, in the recorder's own process. Plain Views, because Compose would take several times the memory.

// The colours of [Metal], which would bring in Compose.
private const val CANVAS = 0xFF0E0F12.toInt()
private const val BORDER = 0xFF343A46.toInt()
private const val TEXT = 0xFFF1F3F5.toInt()
private const val AMBER = 0xFFF59E0B.toInt()

private fun paint(color: Int, stroke: Float? = null) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    this.color = color
    if (stroke != null) {
        style = Paint.Style.STROKE
        strokeWidth = stroke
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
}

/** The floating button that saves a clip. Moving and tapping it is up to its window. */
class ClipButtonView(context: Context) : View(context) {
    private val dp = resources.displayMetrics.density
    private val icon = context.getDrawable(R.drawable.ic_clip_button)!!.mutate().apply { setTint(AMBER) }
    private val back = paint(CANVAS).apply { alpha = 225 }
    private val ring = paint(AMBER, 2 * dp)
    private val quiet = paint(BORDER, 2 * dp)
    private val round = RectF()

    init {
        contentDescription = "Save a clip"
    }

    /** A clip is being saved: part of the ring goes round. */
    var saving = false
        set(on) {
            field = on
            contentDescription = if (on) "Saving a clip" else "Save a clip"
            invalidate()
        }

    /** 48 dp and a little room around it. */
    override fun onMeasure(width: Int, height: Int) = (56 * dp).toInt().let { setMeasuredDimension(it, it) }

    override fun onDraw(canvas: Canvas) {
        val middle = width / 2f
        val radius = 24 * dp - ring.strokeWidth / 2
        canvas.drawCircle(middle, middle, radius, back)
        canvas.drawCircle(middle, middle, radius, if (saving) quiet else ring)
        if (saving) {
            round.set(middle - radius, middle - radius, middle + radius, middle + radius)
            canvas.drawArc(round, (drawingTime % 1000) * 0.36f, 90f, false, ring)
            postInvalidateOnAnimation()
        }
        val half = (13 * dp).toInt()
        icon.setBounds(middle.toInt() - half, middle.toInt() - half, middle.toInt() + half, middle.toInt() + half)
        icon.alpha = if (saving) 128 else 255
        icon.draw(canvas)
    }
}

/** Shows at the bottom while the button is dragged. Dropping it here hides it. */
class HideButtonView(context: Context) : View(context) {
    private val dp = resources.displayMetrics.density
    private val back = paint(CANVAS).apply { alpha = 225 }
    private val edge = paint(BORDER, 2 * dp)
    private val cross = paint(TEXT, 2.2f * dp)

    init {
        contentDescription = "Hide the Clip button"
    }

    /** Letting go now would hide it. */
    var near = false
        set(on) {
            if (field == on) return
            field = on
            edge.color = if (on) AMBER else BORDER
            cross.color = if (on) AMBER else TEXT
            invalidate()
        }

    override fun onMeasure(width: Int, height: Int) = (64 * dp).toInt().let { setMeasuredDimension(it, it) }

    override fun onDraw(canvas: Canvas) {
        val middle = width / 2f
        val radius = (if (near) 31 else 27) * dp - edge.strokeWidth / 2
        canvas.drawCircle(middle, middle, radius, back)
        canvas.drawCircle(middle, middle, radius, edge)
        val arm = 8 * dp
        canvas.drawLine(middle - arm, middle - arm, middle + arm, middle + arm, cross)
        canvas.drawLine(middle - arm, middle + arm, middle + arm, middle - arm, cross)
    }
}

/** Says how saving a clip went, in a pill: "Clip saved • 30 s". */
class ClipMessageView(context: Context) : View(context) {
    private val dp = resources.displayMetrics.density
    private val back = paint(CANVAS).apply { alpha = 235 }
    private val edge = paint(BORDER, dp)
    private val check = paint(AMBER, 2.2f * dp)
    private val letters = paint(TEXT).apply {
        textSize = 15 * resources.displayMetrics.scaledDensity()
        typeface = runCatching { resources.getFont(R.font.inter_regular) }.getOrDefault(Typeface.DEFAULT)
    }
    private val tick = Path()
    private val shape = RectF()
    private var text = ""
    private var good = true

    /** [good] shows a check. Otherwise it's a problem: a whole sentence. */
    fun say(text: String, good: Boolean) {
        this.text = text
        this.good = good
        contentDescription = text
        requestLayout()
        invalidate()
    }

    private val start get() = (if (good) 44 else 20) * dp

    override fun onMeasure(width: Int, height: Int) {
        val wanted = (start + letters.measureText(text) + 20 * dp).toInt() + 1
        val high = maxOf(44 * dp, letters.fontSpacing + 20 * dp).toInt()
        setMeasuredDimension(resolveSize(wanted, width), high)
    }

    override fun onDraw(canvas: Canvas) {
        val middle = height / 2f
        shape.set(0f, 0f, width.toFloat(), height.toFloat())
        shape.inset(edge.strokeWidth / 2, edge.strokeWidth / 2)
        canvas.drawRoundRect(shape, middle, middle, back)
        canvas.drawRoundRect(shape, middle, middle, edge)
        if (good) {
            tick.rewind()
            tick.moveTo(20 * dp, middle)
            tick.lineTo(25 * dp, middle + 5 * dp)
            tick.lineTo(35 * dp, middle - 6 * dp)
            canvas.drawPath(tick, check)
        }
        // A long sentence on a narrow screen gets a little smaller instead of being cut off.
        val room = width - start - 20 * dp
        val wide = letters.measureText(text)
        letters.textScaleX = if (wide > room) (room / wide).coerceAtLeast(0.6f) else 1f
        canvas.drawText(text, start, middle - (letters.ascent() + letters.descent()) / 2, letters)
        letters.textScaleX = 1f
    }
}

@Suppress("DEPRECATION")
private fun android.util.DisplayMetrics.scaledDensity() = scaledDensity
