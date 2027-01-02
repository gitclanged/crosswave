package app.crosswave

/**
 * "Change this preset" raises the strength of the whole show by that of the preset. Every other preset would then be that
 * strong too, and a second time even stronger. This puts the strength from before back, like the window on the desktop.
 */
internal class Raised {
    private var change: Pair<String, String>? = null

    fun adopted(before: Controls, after: Controls) {
        val (old, new) = (before[STRENGTH] ?: return) to (after[STRENGTH] ?: return)
        if (old != new) change = old to new
    }

    /** [now]: the settings with Auto or a built-in preset. A strength that the user has chosen in the meantime stays. */
    fun left(now: Controls): Controls {
        val (old, new) = change ?: return now
        change = null
        return if (now[STRENGTH] == new) now.edit(STRENGTH, old) else now
    }
}

/** The user's own presets beside the present settings. The native side does everything with them, as on the desktop. */
internal class Presets(
    val file: String,
    val settings: String,
    /** The preset that looks exactly like the present settings, or empty. */
    val current: String,
    /** Whether settings without a name are there to go back to. */
    val hasOwn: Boolean,
    /** Whether one of Crosswave's presets is on. */
    val builtIn: Boolean,
    val names: List<String>,
) {
    /** Ask about the name that the native side will keep, not about what somebody has typed. */
    fun taken(name: String) = names.any { same(it, name) }

    companion object {
        const val LOOK = 0
        const val SAVE = 1
        const val CHOOSE = 2
        const val RENAME = 3
        const val DELETE = 4
        const val OWN = 5
        const val ADOPT = 6
        /** Auto or a built-in preset. */
        const val LEAVE = 7

        /** In characters as people count them, like in the core. Some take two places in a text. */
        private const val LONGEST_NAME = 40

        fun shorten(name: String) = if (name.codePointCount(0, name.length) <= LONGEST_NAME) name
            else name.substring(0, name.offsetByCodePoints(0, LONGEST_NAME))

        fun same(a: String, b: String) = a.lowercase() == b.lowercase()

        fun parse(answer: String): Presets {
            val lines = answer.removeSuffix("\n").split('\n').map(::decode)
            return Presets(lines[0], lines[1], lines[2], lines[3].toBoolean(), lines[4].toBoolean(), lines.drop(5))
        }
    }
}
