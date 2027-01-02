package app.crosswave

import java.math.BigDecimal
import java.math.RoundingMode

internal data class Control(
    val key: String,
    val group: String,
    val label: String,
    val help: String,
    val parent: String,
    val expected: String,
    val initial: String,
    val value: String,
    val kind: String,
    val args: List<String>,
) {
    fun snap(position: Float): String {
        val (min, max, step) = args.map(::BigDecimal)
        val tick = (BigDecimal(position.toString()) - min).divide(step, 0, RoundingMode.HALF_UP)
        return (min + tick * step).coerceIn(min, max).stripTrailingZeros().toPlainString()
    }
}

/** Undoes what the native side does to keep a text in one field of one line. */
internal fun decode(field: String) = field.replace("%09", "\t")
    .replace("%0D", "\r").replace("%0A", "\n").replace("%25", "%")

// Settings that the app does more with than show them. A test in `preferences.rs` knows these names too.
internal const val MUSIC = "music_enabled"
internal const val MODE = "music_mode"
internal const val MANUAL = "manual"
internal const val STRENGTH = "music_strength"
private const val MUSIC_COLOURS = "music_colors"
internal const val SOURCE = "music_color_source"
internal const val COVERS = "cover"
internal const val OWN = "own"
private const val LIMIT = "limit_frame_rate"
private const val RATE = "frame_rate"
private const val TIME = "time_of_day"
private const val TOP = "color_top"
private const val BOTTOM = "color_bottom"
private const val NIGHT = "color_night"
private const val NIGHT_TOP = "color_night_top"
private const val NIGHT_BOTTOM = "color_night_bottom"
/** These change the background's colours after they have been picked. */
private val TINTS = listOf("hue_shift", "hue_cycle", "saturation", "brightness")
/** Displays have few rates, and most of them are multiples of these. */
private val RATES = listOf("30", "60", "90", "120")

internal class Controls(val fields: List<Control>) {
    val groups = fields.map { it.group }.distinct()
    val text = fields.joinToString("\n") { "${it.key} = ${it.value}" }

    fun page(group: String) = fields.filter { it.group == group && it.key != RATE && matters(it) && shows(it) }
        .map { if (it.key == LIMIT) limit(it) else it }

    /** The colours of the night belong to the clock. At a fixed time, whoever picks one would never see it. */
    private fun shows(field: Control) = field.key !in listOf(NIGHT_TOP, NIGHT_BOTTOM) || this[TIME] == "auto"

    /** One choice instead of a switch and a scale with a thousand steps, which is too much for a finger. */
    private fun limit(toggle: Control): Control {
        val now = if (toggle.value == "true") this[RATE] ?: "0" else "0"
        val rates = (RATES + now - "0").distinct().sortedBy(String::toFloat).flatMap { listOf(it, "$it per second") }
        return toggle.copy(kind = "choice", value = now, initial = "0",
            args = listOf("0", "As often as the display") + rates)
    }

    /**
     * What the preview shows. While somebody picks the colour with the key [picked], it leaves out the music, whose colours
     * would cover it, and shows a colour of the day by day and one of the night at night.
     */
    fun preview(picked: String?): String {
        if (picked == null) return text
        val changes = mutableListOf("$MUSIC = false")
        when (picked) {
            TOP, BOTTOM -> if (this[NIGHT] == "true" && this[TIME] == "auto") changes += "$TIME = day"
            // A fixed time has no colours for the night, so these take the place of the others.
            NIGHT_TOP, NIGHT_BOTTOM ->
                changes += listOf("$TIME = night", "$TOP = ${this[NIGHT_TOP]}", "$BOTTOM = ${this[NIGHT_BOTTOM]}")
        }
        return "$text\n${changes.joinToString("\n")}"
    }

    /** What makes the background look different from the colour that somebody picks for it. */
    fun tints(picked: String) =
        if (picked.startsWith("color_")) fields.filter { it.key in TINTS && it.value != it.initial } else emptyList()

    fun picksColours(group: String) = fields.any { it.group == group && it.key == TOP }

    /** Whether the song may replace the colours that somebody has set up. Each preset has music colours of its own. */
    val musicColours get() = this[MUSIC] == "true" && this[SOURCE] != OWN && !isZero(STRENGTH) &&
        !(this[MODE] == MANUAL && isZero(MUSIC_COLOURS))

    private fun isZero(key: String) = this[key]?.toFloatOrNull() == 0f

    /** What only matters for one value of another setting also needs that one to matter. */
    private fun matters(field: Control): Boolean = field.parent.isEmpty() || fields.any {
        it.key == field.parent && it.value in field.expected.split('|') && matters(it)
    }

    operator fun get(key: String) = fields.find { it.key == key }?.value

    fun edit(key: String, value: String): Controls {
        val changes = when {
            key != LIMIT -> mapOf(key to value)
            value == "0" -> mapOf(LIMIT to "false")
            else -> mapOf(LIMIT to "true", RATE to value)
        }
        return Controls(fields.map { field -> changes[field.key]?.let { field.copy(value = it) } ?: field })
    }

    fun reset(keys: List<Control>) = keys.fold(this) { all, field -> all.edit(field.key, field.initial) }

    // Reset conditional fields too, including colours that the current mode hides.
    fun reset(group: String?) = Controls(fields.map {
        if (group == null || it.group == group) it.copy(value = it.initial) else it
    })

    companion object {
        fun parse(records: String) = Controls(records.lineSequence().filter(String::isNotEmpty).map {
            val f = it.split('\t').map(::decode)
            Control(f[0], f[1], f[2], f[3], f[4], f[5], f[6], f[7], f[8], f.drop(9))
        }.toList())
    }
}

internal fun showPhoneTips(manufacturer: String) =
    manufacturer.trim().lowercase() in setOf("oneplus", "oppo", "realme")
