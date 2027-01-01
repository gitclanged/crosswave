package app.crosswave

import java.util.concurrent.CancellationException
import java.util.concurrent.atomic.AtomicBoolean

internal data class VideoSize(val width: Int, val height: Int, val fps: Int)

// Preserve the display aspect apart from rounding down to codec block boundaries.
// Search both rates independently so full-size 30 wins over downscaled 60.
internal fun videoSizes(
    screenWidth: Int, screenHeight: Int,
    widthAlignment: Int, heightAlignment: Int,
    maxWidth: Int, maxHeight: Int,
    supported: (Int, Int, Int) -> Boolean,
): List<VideoSize> {
    val w = minOf(screenWidth, screenHeight)
    val h = maxOf(screenWidth, screenHeight)
    if (w <= 0 || widthAlignment <= 0 || heightAlignment <= 0) return emptyList()
    val limit = minOf(h.toLong(), maxHeight.toLong(), maxWidth.toLong() * h / w).toInt()
    return listOf(60, 30).mapNotNull { rate ->
        // Keep the unrounded height here. At native size each side can then
        // be aligned independently without throwing away another column.
        var previous: VideoSize? = null
        for (y in limit downTo 1) {
            val width = (y.toLong() * w / h).toInt() / widthAlignment * widthAlignment
            val height = y / heightAlignment * heightAlignment
            if (width == 0 || height == 0) break
            val size = VideoSize(width, height, rate)
            if (previous != size && supported(width, height, rate)) return@mapNotNull size
            previous = size
        }
        null
    }.sortedWith(compareByDescending<VideoSize> { it.width.toLong() * it.height }.thenByDescending { it.fps })
}

// Cancellation and publication compete for the same pending row. Once the
// writer owns the commit, the UI cannot mistakenly report a cancelled save.
internal class VideoTask {
    private val pending = AtomicBoolean(true)
    fun cancel() = pending.compareAndSet(true, false)
    fun checkRunning() {
        if (!pending.get()) throw CancellationException()
    }
    fun <T> completePending(write: () -> T, publish: () -> Unit, discard: () -> Unit): T {
        var saved = false
        try {
            checkRunning()
            val result = write()
            if (!pending.compareAndSet(true, false)) throw CancellationException()
            publish()
            saved = true
            return result
        } finally {
            if (!saved) discard()
        }
    }
}
