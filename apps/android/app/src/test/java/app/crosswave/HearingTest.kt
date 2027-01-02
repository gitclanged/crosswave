package app.crosswave

import app.crosswave.Hearing.Act.*
import app.crosswave.Hearing.Heard
import app.crosswave.Hearing.Status
import org.junit.Assert.*
import org.junit.Test

class HearingTest {
    private val hearing = Hearing()
    private var now = 1_000L
    private var opens = 0
    private var reads = 0

    /** Plays the phone for some time. Returns how often it was asked for a snapshot. */
    private fun run(millis: Long, opensWell: Boolean = true, answer: (Long) -> Heard): Int {
        val before = reads
        val end = now + millis
        while (true) {
            val next = hearing.next(now) ?: break
            if (next.at > end) break
            now = maxOf(now, next.at)
            // The plan may have changed its mind while it waited.
            if (hearing.next(now)?.act != next.act) continue
            when (next.act) {
                OPEN -> {
                    opens++
                    if (opensWell) hearing.opened(21, now) else hearing.failed(now)
                }
                CLOSE -> hearing.closed()
                READ -> {
                    reads++
                    hearing.heard(answer(now), now)
                }
            }
        }
        now = end
        return reads - before
    }

    @Test fun nothingPlaysAndNothingHappens() {
        assertNull(hearing.next(now))
        assertEquals(Status.QUIET, hearing.status(now))
        assertEquals(0, run(100_000) { Heard.SOUND })
        assertEquals(0, opens)
    }

    @Test fun musicIsReadOftenEnoughForSnapshotsToOverlapAndLetGoAfterIt() {
        hearing.players(true, now)
        val count = run(10_000) { Heard.SOUND }
        assertTrue("$count", count in 800..850)
        assertEquals(1, opens)
        assertEquals(Status.HEARS, hearing.status(now))
        // The gap between two songs does not count.
        hearing.players(false, now)
        run(2_000) { Heard.SILENCE }
        hearing.players(true, now)
        run(1_000) { Heard.SOUND }
        assertEquals(1, opens)
        hearing.players(false, now)
        run(Hearing.LINGER + 200) { Heard.SILENCE }
        assertNull(hearing.next(now))
    }

    @Test fun theSoundAfterTheLastPlayerMayBeACall() {
        hearing.players(true, now)
        run(1_000) { Heard.SOUND }
        assertTrue(hearing.listens(now))
        hearing.players(false, now)
        // Whoever listens now must go on asking whether somebody calls.
        val last = now + Hearing.LINGER - 1
        assertTrue(hearing.listens(last) && hearing.watches(false, last))
        assertFalse(hearing.listens(last + 1) || hearing.watches(false, last + 1))
        hearing.hush()
        assertFalse(hearing.listens(now))
        // The call itself plays, and somebody has to notice when it ends. Without it, this may sleep.
        assertTrue(hearing.watches(true, now) && !hearing.watches(false, now))
    }

    @Test fun aLateThreadDoesNotCatchUp() {
        hearing.players(true, now)
        hearing.opened(21, now)
        hearing.heard(Heard.SOUND, now)
        assertEquals(now + 12, hearing.next(now)!!.at)
        now += 500
        hearing.heard(Heard.SOUND, now)
        assertEquals(now + 12, hearing.next(now)!!.at)
    }

    @Test fun anotherAppMayTakeTheVisualizerAndGivesItBack() {
        hearing.players(true, now)
        run(1_000) { Heard.SOUND }
        val count = run(60_000) { Heard.TAKEN }
        assertTrue("$count", count <= 62)
        assertEquals("never fights for it", 1, opens)
        assertEquals(Status.TAKEN, hearing.status(now))
        run(3_000) { Heard.SOUND }
        assertEquals(Status.HEARS, hearing.status(now))
    }

    @Test fun silenceCostsLittleAndTriesAnotherOutputNowAndThen() {
        hearing.players(true, now)
        run(1_000) { Heard.SOUND }
        run(Hearing.STILL) { Heard.SILENCE }
        val count = run(60_000) { Heard.SILENCE }
        assertTrue("$count", count in 500..620)
        assertEquals(Status.SILENT, hearing.status(now))
        assertTrue("$opens", opens in 4..6)
        run(200) { Heard.SOUND }
        assertEquals(Status.HEARS, hearing.status(now))
    }

    @Test fun failuresAreRetriedMoreAndMoreRarely() {
        hearing.players(true, now)
        run(120_000, opensWell = false) { Heard.LOST }
        assertTrue("$opens", opens in 5..9)
        assertEquals(Status.BROKEN, hearing.status(now))
        run(40_000) { Heard.SOUND }
        assertEquals(Status.HEARS, hearing.status(now))
        // A new start of Android's sound service is no reason to wait long.
        val before = opens
        var lost = false
        run(2_000) { if (lost) Heard.SOUND else Heard.LOST.also { lost = true } }
        assertEquals(before + 1, opens)
        assertEquals(Status.HEARS, hearing.status(now))
    }

    @Test fun aNewDeviceNeedsANewVisualizer() {
        hearing.players(true, now)
        run(1_000) { Heard.SOUND }
        hearing.renew(now)
        run(2_000) { Heard.SOUND }
        assertEquals(2, opens)
    }

    @Test fun withoutPermissionNothingIsOpened() {
        hearing.players(true, now)
        run(1_000) { Heard.SOUND }
        hearing.permit(false)
        assertEquals(CLOSE, hearing.next(now)!!.act)
        assertEquals(0, run(60_000) { Heard.SOUND })
        assertNull(hearing.next(now))
        assertEquals(Status.FORBIDDEN, hearing.status(now))
        hearing.permit(true)
        run(1_000) { Heard.SOUND }
        assertEquals(Status.HEARS, hearing.status(now))
    }
}
