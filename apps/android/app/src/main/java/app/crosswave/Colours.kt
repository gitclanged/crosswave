package app.crosswave

import kotlin.math.abs
import kotlin.math.roundToInt

/** All three run from 0 to 1. Unlike the code of a colour, this still knows the hue of a grey and of black. */
internal data class Hsv(val hue: Float, val saturation: Float, val value: Float) {
    val rgb: Int
        get() {
            fun channel(offset: Float): Int {
                val k = (offset + hue * 6) % 6
                return ((value - value * saturation * minOf(k, 4 - k).coerceIn(0f, 1f)) * 255).roundToInt()
            }
            return channel(5f) shl 16 or (channel(3f) shl 8) or channel(1f)
        }

    /** The place of another colour. What that one does not say stays as it was. */
    fun at(rgb: Int): Hsv {
        val (r, g, b) = channels(rgb).map { it / 255f }
        val high = maxOf(r, g, b)
        val range = high - minOf(r, g, b)
        if (high == 0f) return copy(value = 0f)
        if (range == 0f) return Hsv(hue, 0f, high)
        val sixth = when (high) {
            r -> ((g - b) / range).mod(6f)
            g -> (b - r) / range + 2
            else -> (r - g) / range + 4
        }
        return Hsv(sixth / 6, range / high, high)
    }
}

internal fun channels(rgb: Int) = listOf(rgb shr 16 and 255, rgb shr 8 and 255, rgb and 255)

/** As the settings write it. */
internal fun code(rgb: Int) = "#%06x".format(java.util.Locale.ROOT, rgb and 0xffffff)

/** Reads `#rrggbb`, `rrggbb` or the short form with three digits. */
internal fun parseColour(text: String): Int? {
    val digits = text.trim().removePrefix("#")
    if (digits.any { it !in '0'..'9' && it.lowercaseChar() !in 'a'..'f' }) return null
    return when (digits.length) {
        6 -> digits
        3 -> digits.map { "$it$it" }.joinToString("")
        else -> return null
    }.toInt(16)
}

/** For those who listen to the screen. */
internal fun spoken(rgb: Int) = channels(rgb).let { (r, g, b) -> "Red $r, green $g, blue $b" }

/** Whether anybody would see the difference. Each change makes Android choose new colours for the whole phone. */
internal fun differs(before: Int, after: Int) =
    channels(before).zip(channels(after)).any { (a, b) -> abs(a - b) > 8 }

/** Android's hints for what lies on top of a background with these colours: 1 for dark text, 2 for a dark theme. */
internal fun hints(top: Int, bottom: Int): Int {
    fun lightness(rgb: Int) = channels(rgb).let { (it.max() + it.min()) / 510f }
    return when {
        minOf(lightness(top), lightness(bottom)) > 0.7f -> 1
        (lightness(top) + lightness(bottom)) / 2 < 0.3f -> 2
        else -> 0
    }
}
