package app.crosswave

import org.junit.Assert.*
import org.junit.Test

class CoversTest {
    private class Player(val name: String, val plays: Boolean, val isHere: Boolean = true)

    private fun choose(vararg players: Player) = prefer(players.toList(), { it.plays }, { it.isHere })?.name

    @Test fun thePlayerThatPlaysHereComesFirst() {
        assertNull(choose())
        assertEquals("paused", choose(Player("paused", false), Player("other", false)))
        assertEquals("plays", choose(Player("paused", false), Player("plays", true)))
        assertEquals("here", choose(Player("television", true, isHere = false), Player("here", true)))
        assertEquals("television", choose(Player("paused", false), Player("television", true, isHere = false)))
    }

    @Test fun coversKeepTheirShapeAndFit() {
        assertEquals(64 to 64, fitted(128, 128))
        assertEquals(64 to 36, fitted(128, 72))
        assertEquals(1 to 64, fitted(1, 120))
        assertEquals(20 to 30, fitted(20, 30))
    }

    @Test fun theBytesComeAsRedGreenBlueAndAlpha() {
        val bytes = rgba(intArrayOf(0xff0b3d91.toInt(), 0x80ffffff.toInt())).map { it.toInt() and 0xff }
        assertEquals(listOf(0x0b, 0x3d, 0x91, 0xff, 0xff, 0xff, 0xff, 0x80), bytes)
    }
}
