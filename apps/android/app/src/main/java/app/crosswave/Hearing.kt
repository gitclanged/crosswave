package app.crosswave

/**
 * Decides when to hold Android's visualizer and when to ask it for a snapshot. All times are in milliseconds and come from
 * outside, so this needs no phone for its tests. It never asks for a wake-up while nothing plays.
 */
internal class Hearing {
    enum class Act { OPEN, READ, CLOSE }

    /** What came of a snapshot. TAKEN: another app uses the visualizer. LOST: it has to be opened again. */
    enum class Heard { SOUND, SILENCE, TAKEN, LOST }

    enum class Status { OFF, FORBIDDEN, QUIET, HEARS, SILENT, TAKEN, BROKEN }

    data class Next(val act: Act, val at: Long)

    private var playing = false
    private var until = Long.MIN_VALUE
    private var forbidden = false
    private var failures = 0
    private var openAt = Long.MIN_VALUE

    private var open = false
    private var openedAt = 0L
    private var renewAt = Long.MAX_VALUE
    private var period = 12L
    private var readAt = 0L
    private var soundAt = 0L
    private var taken = false

    /** Whether any app plays something worth following. */
    fun players(active: Boolean, now: Long) {
        if (playing && !active) until = now + LINGER
        if (!playing && active) soundAt = now
        playing = active
    }

    /** Whether anybody listens now. That goes on for a moment after the last player has stopped. */
    fun listens(now: Long) = playing || now < until

    /**
     * Whether to ask now and then for the volume and for calls. [plays]: whether an app plays, also if that is a call. One may
     * begin right after the music too.
     */
    fun watches(plays: Boolean, now: Long) = plays || listens(now)

    /** During a call, nobody listens from now on. */
    fun hush() {
        playing = false
        until = Long.MIN_VALUE
    }

    /** Without permission there is nothing to try again until somebody asks. */
    fun permit(allowed: Boolean) {
        forbidden = !allowed
    }

    /** [window]: how many milliseconds of sound one snapshot holds. */
    fun opened(window: Long, now: Long) {
        open = true
        openedAt = now
        renewAt = Long.MAX_VALUE
        taken = false
        // Two fifths in common with the last snapshot make up for a thread that wakes late.
        period = (window * 3 / 5).coerceIn(4, 50)
        readAt = now
    }

    fun closed() {
        open = false
    }

    fun failed(now: Long) {
        open = false
        openAt = now + (RETRY shl failures.coerceAtMost(5))
        failures++
    }

    /** The output device has changed. Its rate may differ, and only a new visualizer knows that. */
    fun renew(now: Long) {
        if (open) renewAt = now + SETTLE
    }

    fun heard(what: Heard, now: Long) {
        if (what == Heard.LOST) return failed(now)
        taken = what == Heard.TAKEN
        if (what == Heard.SOUND) {
            failures = 0
            soundAt = now
        }
        val wait = when {
            // Whoever took it gives it back. To take it again would only start a fight between two apps.
            taken -> TAKEN_WAIT
            now - soundAt > STILL -> STILL_WAIT
            else -> period
        }
        // Keep the beat of the clock, but do not catch up after a stall. Every snapshot holds the newest sound.
        readAt = if (readAt + wait > now) readAt + wait else now + wait
    }

    /** What to do next, or null to sleep until something changes. Ask again when the time has come. */
    fun next(now: Long): Next? {
        if (forbidden || !listens(now)) return if (open) Next(Act.CLOSE, now) else null
        if (!open) return Next(Act.OPEN, maxOf(openAt, now))
        // Whoever plays without a sound may have moved to an output that this visualizer does not belong to.
        val deaf = !taken && now - soundAt >= RENEW && now - openedAt >= RENEW
        if (deaf || now >= renewAt) return Next(Act.CLOSE, now)
        return Next(Act.READ, maxOf(readAt, now))
    }

    fun status(now: Long) = when {
        forbidden -> Status.FORBIDDEN
        !playing -> Status.QUIET
        !open -> if (failures > 1) Status.BROKEN else Status.QUIET
        taken -> Status.TAKEN
        now - soundAt > PATIENCE -> Status.SILENT
        else -> Status.HEARS
    }

    companion object {
        /** Long enough for the gap between two songs. */
        const val LINGER = 3_000L
        const val RETRY = 1_000L
        const val SETTLE = 500L
        const val TAKEN_WAIT = 1_000L
        const val STILL = 1_000L
        const val STILL_WAIT = 100L
        const val PATIENCE = 3_000L
        const val RENEW = 15_000L
    }
}
