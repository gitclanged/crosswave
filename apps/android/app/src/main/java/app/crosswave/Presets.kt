package app.crosswave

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
    fun taken(name: String) = names.any { it.equals(name.trim(), ignoreCase = true) }

    companion object {
        const val LOOK = 0
        const val SAVE = 1
        const val CHOOSE = 2
        const val RENAME = 3
        const val DELETE = 4
        const val OWN = 5
        const val ADOPT = 6

        /** In characters, as in the core. */
        const val LONGEST_NAME = 40

        /** In characters. The native side reads no more than 65,536, and names may need several bytes for each. */
        const val ROOM = 60_000

        fun parse(answer: String): Presets {
            val lines = answer.removeSuffix("\n").split('\n').map(::decode)
            return Presets(lines[0], lines[1], lines[2], lines[3].toBoolean(), lines[4].toBoolean(), lines.drop(5))
        }
    }
}
