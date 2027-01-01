package app.crosswave

import android.content.*
import android.graphics.*
import android.hardware.display.DisplayManager
import android.opengl.GLES30.*
import android.opengl.GLUtils
import android.os.*
import android.view.*
import java.time.LocalDateTime
import java.util.concurrent.CountDownLatch
import kotlin.math.roundToInt

internal const val SKY = 0xff172d50.toInt()
internal const val SEA = 0xff417795.toInt()

/** One looper owns one Choreographer and one thread-local Rust player for its entire life. */
internal class Player(
    private val context: Context,
    private val hint: Boolean,
    private val palette: ((Int, Int) -> Unit)? = null,
) : Choreographer.FrameCallback {
    private val thread = HandlerThread("Crosswave").apply { start() }
    private val worker = Handler(thread.looper)
    private val main = Handler(Looper.getMainLooper())
    private val vsync by lazy { Choreographer.getInstance() }
    private val dir = context.store
    private val power = context.getSystemService(PowerManager::class.java)
    private val display = (if (Build.VERSION.SDK_INT >= 30) runCatching { context.display }.getOrNull() else null)
        ?: context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)
    private val saver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = reload(false)
    }

    private var watching = false
    @Volatile private var active = false
    private var surface: Surface? = null
    private var width = 0
    private var height = 0
    private var text: String? = null
    private var ready = false
    private var retries = 0
    private var date = 0
    private var second = 0
    private var clockAt = 0L
    private var sampleAt = 0L
    private var refreshHz = 60f

    /** Redraw can precede visibility. Post exactly one buffer in that case. */
    fun show(holder: SurfaceHolder, animate: Boolean = true, redraw: Boolean = false, wait: Boolean = false) {
        val target = holder.surface
        val bounds = Rect(holder.surfaceFrame)
        if (!target.isValid || bounds.isEmpty) return
        active = animate
        if (animate && !watching) {
            watching = true
            val filter = IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
            if (Build.VERSION.SDK_INT >= 33) context.registerReceiver(saver, filter, Context.RECEIVER_NOT_EXPORTED)
            else context.registerReceiver(saver, filter)
        }
        dispatch(wait) {
            if (animate && !active) return@dispatch
            val reuse = redraw && ready && surface === target && width == bounds.width() && height == bounds.height()
            surface = target
            width = bounds.width()
            height = bounds.height()
            retries = 0
            try {
                if (reuse) configure(immediate = true) else bind()
            } finally {
                if (!animate) detach()
            }
        }
    }

    fun edit(settings: String) {
        worker.post {
            text = settings
            if (active && ready) configure()
        }
    }

    fun reload(pack: Boolean) {
        worker.post {
            if (!active) return@post
            if (pack) bind() else if (ready) configure()
        }
    }

    private val retry = Runnable { if (active) bind() }

    private fun bind() {
        val target = surface?.takeIf { it.isValid } ?: return
        vsync.removeFrameCallback(this)
        worker.removeCallbacks(retry)
        ready = false
        if (!Native.available) {
            // Only a build with no native library can permanently give the
            // surface to Canvas. Never connect Canvas to an EGL window.
            runCatching {
                val canvas = target.lockHardwareCanvas()
                try {
                    background(canvas, if (hint) "Install the complete Crosswave APK" else null)
                } finally {
                    target.unlockCanvasAndPost(canvas)
                }
            }
            return
        }
        when (Native.attach(target, dir.resolve(PACK).path)) {
            0 -> {
                ready = true
                configure(immediate = true)
            }
            1 -> {
                placeholder(width, height, if (hint) "Open Crosswave to choose PS3UPDAT.PUP" else null)
                if (!Native.present()) recover()
            }
            else -> recover()
        }
    }

    private fun recover() {
        ready = false
        Ears.leave(this)
        Native.detach(true)
        // Give the compositor a buffer even during context recovery.
        val target = surface?.takeIf { it.isValid } ?: return
        if (Native.attach(target, "") == 1) {
            placeholder(width, height, if (hint) "This display couldn’t draw the wave" else null)
            Native.present()
        }
        if (active && retries++ < 3) worker.postDelayed(retry, 250L * retries)
    }

    private fun configure(immediate: Boolean = false) {
        val target = surface?.takeIf { it.isValid } ?: return
        val mode = display?.mode
        refreshHz = display?.supportedModes?.filter {
            it.physicalWidth == mode?.physicalWidth && it.physicalHeight == mode.physicalHeight
        }?.maxOfOrNull { it.refreshRate } ?: display?.refreshRate ?: 60f
        val settings = text ?: runCatching { dir.readSettings() }.getOrDefault("")
        val cap = Native.configure(settings, power.isPowerSaveMode, refreshHz, width, height)
        if (active && Native.listens()) Ears.listen(this, context) else Ears.leave(this)
        val rate = when {
            !active || cap < 0 -> 0f
            cap == 0 -> refreshHz
            else -> cap.toFloat().coerceAtMost(refreshHz)
        }
        if (Build.VERSION.SDK_INT >= 30) {
            runCatching { target.setFrameRate(rate, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT) }
        }
        vsync.removeFrameCallback(this)
        clockAt = 0L
        sampleAt = 0L
        if (immediate) render(System.nanoTime()) else vsync.postFrameCallback(this)
    }

    override fun doFrame(frameTimeNanos: Long) {
        if (!active || !ready) return
        render(frameTimeNanos)
    }

    private fun render(frameTimeNanos: Long) {
        if (frameTimeNanos >= clockAt) {
            val local = LocalDateTime.now()
            date = local.year * 10000 + local.monthValue * 100 + local.dayOfMonth
            second = local.toLocalTime().toSecondOfDay()
            clockAt = frameTimeNanos + 1_000_000_000L
        }
        val sample = active && palette != null && frameTimeNanos >= sampleAt
        val next = Native.frame(frameTimeNanos, date, second, sample)
        if (next < -1) return recover()
        retries = 0
        if (sample) {
            val pair = Native.colours()
            if (pair != 0L) {
                main.post { if (active) palette?.invoke((pair ushr 32).toInt(), pair.toInt()) }
                sampleAt = frameTimeNanos + if (sampleAt == 0L) 6_000_000_000L else 60_000_000_000L
            }
        }
        if (next == -1L || !active) return
        // Wake one refresh early for capped animation. Rust keeps the absolute deadline.
        val wait = next - System.nanoTime() - (1_000_000_000L / refreshHz).toLong()
        if (wait >= 1_000_000L) vsync.postFrameCallbackDelayed(this, wait / 1_000_000L)
        else vsync.postFrameCallback(this)
    }

    fun hide(wait: Boolean = false) {
        active = false
        if (watching) {
            context.unregisterReceiver(saver)
            watching = false
        }
        dispatch(wait, ::detach)
    }

    private fun detach() {
        vsync.removeFrameCallback(this)
        worker.removeCallbacks(retry)
        ready = false
        Ears.leave(this)
        if (Build.VERSION.SDK_INT >= 30) {
            runCatching { surface?.setFrameRate(0f, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT) }
        }
        if (Native.available) Native.detach(false)
        surface = null
    }

    // Only Android's synchronous surface callbacks require a fence. The GL
    // thread never waits for the service thread, even when publishing colours.
    private fun dispatch(wait: Boolean, work: () -> Unit) {
        val fence = if (wait) CountDownLatch(1) else null
        if (worker.post {
                try {
                    work()
                } finally {
                    fence?.countDown()
                }
            }) fence?.await()
    }

    fun close() {
        hide()
        worker.post {
            if (Native.available) Native.detach(true)
            thread.quitSafely()
        }
    }
}

private fun background(canvas: Canvas, hint: String?) {
    val w = canvas.width
    val h = canvas.height
    val brush = Paint(Paint.ANTI_ALIAS_FLAG)
    brush.shader = LinearGradient(0f, 0f, 0f, h.toFloat(), SKY, SEA, Shader.TileMode.CLAMP)
    canvas.drawPaint(brush)
    if (hint != null) {
        brush.shader = null
        brush.color = Color.WHITE
        brush.textAlign = Paint.Align.CENTER
        brush.textSize = w / 24f
        brush.textSize *= (w * 0.85f / brush.measureText(hint)).coerceAtMost(1f)
        canvas.drawText(hint, w / 2f, h / 2f, brush)
    }
}

// A small one-shot bitmap provides platform text shaping. Blit through the same
// EGL producer so a canvas connection never prevents later animation.
private fun placeholder(width: Int, height: Int, hint: String?) {
    val w = 768
    val h = (w.toFloat() * height / width).roundToInt().coerceIn(1, 3072)
    val bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
    background(Canvas(bitmap), hint)
    val ids = IntArray(2)
    glGenTextures(1, ids, 0)
    glBindTexture(GL_TEXTURE_2D, ids[0])
    GLUtils.texImage2D(GL_TEXTURE_2D, 0, bitmap, 0)
    bitmap.recycle()
    glGenFramebuffers(1, ids, 1)
    glBindFramebuffer(GL_READ_FRAMEBUFFER, ids[1])
    glFramebufferTexture2D(GL_READ_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, ids[0], 0)
    glBindFramebuffer(GL_DRAW_FRAMEBUFFER, 0)
    glBlitFramebuffer(0, h, w, 0, 0, 0, width, height, GL_COLOR_BUFFER_BIT, GL_LINEAR)
    glDeleteFramebuffers(1, ids, 1)
    glDeleteTextures(1, ids, 0)
}
