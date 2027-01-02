package app.crosswave

import android.content.*
import android.graphics.*
import android.hardware.display.DisplayManager
import android.opengl.GLES30.*
import android.opengl.GLUtils
import android.os.*
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.util.Log
import android.view.*
import kotlinx.coroutines.flow.MutableStateFlow
import java.time.LocalDateTime
import java.util.concurrent.CountDownLatch
import kotlin.math.roundToInt

internal const val SKY = 0xff172d50.toInt()
internal const val SEA = 0xff417795.toInt()

/** How often a picture that cannot be drawn is set up again before it waits for a change. */
private const val RETRIES = 3
private const val SECOND = 1_000_000_000L
private const val LOST = "The wave can’t be drawn right now. Close and open Crosswave to try again."

/**
 * One looper owns one Choreographer and one thread-local Rust player for its entire life. [hint]: whether the picture itself
 * says what is missing. [inApp]: this is the preview beside the settings, which shows what [edit] says and not the file.
 */
internal class Player(
    private val context: Context,
    private val hint: Boolean,
    private val inApp: Boolean,
    private val palette: ((Int, Int) -> Unit)? = null,
) : Choreographer.FrameCallback {
    private val thread = HandlerThread("Crosswave", Process.THREAD_PRIORITY_DISPLAY).apply { start() }
    private val worker = Handler(thread.looper)
    private val main = Handler(Looper.getMainLooper())
    private val vsync by lazy { Choreographer.getInstance() }
    private val dir = context.store
    private val power = context.getSystemService(PowerManager::class.java)
    private val display = (if (Build.VERSION.SDK_INT >= 30) runCatching { context.display }.getOrNull() else null)
        ?: context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)

    /** Why there is no wave. In the app, the preview is too small for words, and nobody could hear them. */
    val trouble = MutableStateFlow<String?>(null)

    private val saver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = reload(false)
    }

    // For the service thread.
    private var watching = false
    private var holder: SurfaceHolder? = null
    @Volatile private var active = false

    // For the render thread.
    private var surface: Surface? = null
    private var width = 0
    private var height = 0
    /** The last settings that could be read. */
    private var text: String? = null
    private var ready = false
    private var running = false
    private var retries = 0
    /** Since when there has been no image, by a clock that goes on while the phone sleeps. */
    private var hiddenAt: Long? = null
    private var date = 0
    private var second = 0
    private var clockAt = 0L
    private var coloursAt = 0L
    /** The display's rate at the moment, its highest one, and what it was asked for. In images per second. */
    private var present = 60f
    private var highest = 60f
    private var asked = -1f

    /** Redraw can precede visibility. Post exactly one buffer in that case. */
    fun show(holder: SurfaceHolder, animate: Boolean = true, redraw: Boolean = false, wait: Boolean = false) {
        val target = holder.surface
        val bounds = Rect(holder.surfaceFrame)
        if (!target.isValid || bounds.isEmpty) return
        this.holder = holder
        active = animate
        if (animate && !watching) {
            watching = true
            val filter = IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
            if (Build.VERSION.SDK_INT >= 33) context.registerReceiver(saver, filter, Context.RECEIVER_NOT_EXPORTED)
            else context.registerReceiver(saver, filter)
        }
        dispatch(wait) {
            if (animate && !active) return@dispatch
            worker.removeCallbacks(release)
            val same = ready && surface === target && width == bounds.width() && height == bounds.height()
            // While the phone wakes up, Android reports the same surface again and again.
            if (same && running && animate && !redraw) return@dispatch
            surface = target
            width = bounds.width()
            height = bounds.height()
            retries = 0
            try {
                if (same) configure(immediate = true) else bind()
            } finally {
                // The picture often becomes visible right afterwards and can then go on with what is there.
                if (!animate) worker.postDelayed(release, 2_000)
            }
        }
    }

    fun edit(settings: String) {
        worker.post {
            if (settings == text) return@post
            text = settings
            update()
        }
    }

    fun reload(pack: Boolean) {
        worker.post {
            if (!pack) return@post update()
            retries = 0
            if (active) bind()
        }
    }

    private fun update() {
        if (!active) return
        if (ready) return configure()
        // It has given up. Whoever changes something wants to see it, so it is worth another try.
        if (retries > RETRIES) {
            retries = 0
            bind()
        }
    }

    private val retry = Runnable { if (active) bind() }
    private val release = Runnable { if (!active) detach() }

    private fun bind() {
        val target = surface?.takeIf { it.isValid } ?: return
        vsync.removeFrameCallback(this)
        worker.removeCallbacks(retry)
        ready = false
        running = false
        asked = -1f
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
            Native.READY -> {
                ready = true
                configure(immediate = true)
            }
            Native.NO_PACK -> say(if (inApp) "Choose your update file again. The button is at the end of this page."
                else "Open Crosswave to choose PS3UPDAT.PUP")
            Native.TOO_WEAK -> say("This phone’s graphics chip can’t draw the wave")
            else -> recover()
        }
    }

    private fun say(text: String) {
        trouble.value = text
        placeholder(width, height, text.takeIf { hint })
        if (!Native.present()) recover()
    }

    private fun recover() {
        ready = false
        running = false
        Ears.leave(this)
        Native.detach(true)
        // Give the compositor a buffer even during context recovery.
        val target = surface?.takeIf { it.isValid } ?: return
        if (Native.attach(target, "") == Native.NO_PACK) {
            placeholder(width, height, LOST.takeIf { hint })
            Native.present()
        }
        if (!active) return
        if (retries < RETRIES) worker.postDelayed(retry, 250L * (retries + 1))
        else if (retries == RETRIES) {
            Log.w("Crosswave", "Gave up drawing after $RETRIES more tries")
            trouble.value = LOST
        }
        retries++
    }

    private fun configure(immediate: Boolean = false) {
        if (surface?.isValid != true) return
        val mode = display?.mode
        highest = display?.supportedModes?.filter {
            it.physicalWidth == mode?.physicalWidth && it.physicalHeight == mode.physicalHeight
        }?.maxOfOrNull { it.refreshRate } ?: display?.refreshRate ?: 60f
        // A file that cannot be read for a moment must not look like a reset.
        if (!inApp || text == null) dir.readStored(CONFIG)?.let { text = it }
        if (!Native.configure(text.orEmpty(), power.isPowerSaveMode, inApp, width, height)) return recover()
        val listens = Native.listens()
        hiddenAt?.let {
            Ears.wake(context, (SystemClock.elapsedRealtimeNanos() - it) / SECOND.toFloat(), listens)
            hiddenAt = null
        }
        if (active && listens) Ears.listen(this, context, Native.covers()) else Ears.leave(this)
        vsync.removeFrameCallback(this)
        running = active
        clockAt = 0L
        coloursAt = 0L
        if (immediate) render(System.nanoTime()) else {
            vote()
            vsync.postFrameCallback(this)
        }
    }

    /** Asks the display for as many images as the picture needs now. Without music those are fewer. */
    private fun vote() {
        val rate = (if (active && ready) Native.rate() else 0f).coerceAtMost(highest)
        if (rate == asked || Build.VERSION.SDK_INT < 30) return
        asked = rate
        runCatching { surface?.setFrameRate(rate, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT) }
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
            present = display?.refreshRate ?: 60f
            clockAt = frameTimeNanos + SECOND
            if (active && palette != null && frameTimeNanos >= coloursAt) {
                coloursAt = frameTimeNanos + 60 * SECOND
                val pair = Native.colours(date, second)
                if (pair != 0L) main.post { if (active) palette.invoke((pair ushr 32).toInt(), pair.toInt()) }
            }
        }
        val next = Native.frame(frameTimeNanos, date, second, present)
        if (next < -1) return recover()
        retries = 0
        trouble.value = null
        vote()
        if (next == -1L || !active) return
        val wait = (next - System.nanoTime()) / 1_000_000L
        if (wait >= 1) vsync.postFrameCallbackDelayed(this, wait) else vsync.postFrameCallback(this)
    }

    /** The preview can move to another view, and that one's surface may come before the old one goes. */
    fun hide(old: SurfaceHolder) {
        // In any case, nobody may draw on it after this.
        if (holder === old) hide(wait = true) else dispatch(wait = true) {}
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
        worker.removeCallbacks(release)
        if (ready) hiddenAt = SystemClock.elapsedRealtimeNanos()
        ready = false
        running = false
        Ears.leave(this)
        vote()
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
    val brush = TextPaint(Paint.ANTI_ALIAS_FLAG)
    brush.shader = LinearGradient(0f, 0f, 0f, h.toFloat(), SKY, SEA, Shader.TileMode.CLAMP)
    canvas.drawPaint(brush)
    if (hint != null) {
        brush.shader = null
        brush.color = Color.WHITE
        // Android's picker may show this much smaller than the screen, so a few large words in several lines.
        brush.textSize = minOf(w, h) / 14f
        val text = StaticLayout.Builder.obtain(hint, 0, hint.length, brush, w * 17 / 20)
            .setAlignment(Layout.Alignment.ALIGN_CENTER).build()
        canvas.translate(w * 0.075f, (h - text.height) / 2f)
        text.draw(canvas)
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
