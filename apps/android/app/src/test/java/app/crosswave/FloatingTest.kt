package app.crosswave

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class FloatingTest {
    private val corner = Spot(1f, 1f)

    @Test
    fun followsTheFingerAndStaysInTheRoom() {
        val spot = corner.moved(-100f, -300f, 400f, 1000f)
        assertEquals(0.75f, spot.x, 1e-4f)
        assertEquals(0.7f, spot.y, 1e-4f)
        assertEquals(Spot(0f, 1f), spot.moved(-5000f, 5000f, 400f, 1000f))
    }

    @Test
    fun restsAtTheNearerSide() {
        assertEquals(Spot(0f, 0.3f), Spot(0.4f, 0.3f).thrown(0f, 0f, 400f, 1000f))
        assertEquals(Spot(1f, 0.3f), Spot(0.6f, 0.3f).thrown(0f, 0f, 400f, 1000f))
    }

    @Test
    fun aShortFlickReachesTheOtherSide() {
        assertEquals(0f, corner.moved(-40f, 0f, 400f, 1000f).thrown(-2000f, 0f, 400f, 1000f).x, 0f)
        // Hardly any speed does not.
        assertEquals(1f, corner.moved(-40f, 0f, 400f, 1000f).thrown(-200f, 0f, 400f, 1000f).x, 0f)
    }

    @Test
    fun keepsItsPlaceWithoutFreeRoom() {
        assertEquals(Spot(1f, 0.5f), Spot(1f, 0.5f).moved(30f, 30f, 0f, 0f))
    }

    @Test
    fun miniatureHasTheShapeOfTheScreen() {
        val phone = miniature(1272f / 2772f, 411, 850)
        assertEquals(1272f / 2772f, phone.width.value / phone.height.value, 1e-3f)
        assertEquals(148f, phone.width.value, 0.1f)
        // Beside another app the window is low, and most of it must stay free.
        val low = miniature(1272f / 2772f, 411, 400)
        assertEquals(168f, low.height.value, 0.1f)
        assertTrue(low.width.value < phone.width.value)
    }
}
