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

internal class Controls(val fields: List<Control>) {
    val groups = fields.map { it.group }.distinct()
    val text = fields.joinToString("\n") { "${it.key} = ${it.value}" }

    fun page(group: String) = fields.filter { it.group == group && matters(it) }

    /** What only matters for one value of another setting also needs that one to matter. */
    private fun matters(field: Control): Boolean = field.parent.isEmpty() || fields.any {
        it.key == field.parent && it.value in field.expected.split('|') && matters(it)
    }

    operator fun get(key: String) = fields.find { it.key == key }?.value

    fun edit(key: String, value: String) = Controls(fields.map {
        if (it.key == key) it.copy(value = value) else it
    })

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
