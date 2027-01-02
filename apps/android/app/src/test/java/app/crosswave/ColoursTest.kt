package app.crosswave

import org.junit.Assert.*
import org.junit.Test

class ColoursTest {
    private val nothing = Hsv(0f, 0f, 0f)

    @Test fun coloursSurviveTheRoundTrip() {
        for (rgb in listOf(0x000000, 0xffffff, 0x0b3d91, 0x5cb4e9, 0xff0000, 0x00ff00, 0x0000ff, 0x808080, 0x123456, 0xfe01a0)) {
            assertEquals(code(rgb), rgb, nothing.at(rgb).rgb)
            assertEquals(rgb, parseColour(code(rgb)))
        }
    }

    @Test fun greysKeepTheHueAndBlackAlsoTheSaturation() {
        val place = Hsv(0.3f, 0.7f, 0.5f)
        assertEquals(Hsv(0.3f, 0.7f, 0f), place.at(0x000000))
        assertEquals(Hsv(0.3f, 0f, 1f), place.at(0xffffff))
        // Down to black and up again, as with the slider for the brightness.
        assertEquals(place, place.copy(value = 0f).copy(value = 0.5f))
    }

    @Test fun codesMayBeShortButNotWrong() {
        assertEquals(0xffffff, parseColour("#fff"))
        assertEquals(0x0b3d91, parseColour(" 0B3d91 "))
        for (bad in listOf("", "#", "#12345", "#12345g", "#+12345", "#1234567", "-12345", "#١٢٣٤٥٦")) assertNull(bad, parseColour(bad))
    }

    @Test fun theSystemOnlyHearsOfChangesThatShow() {
        assertFalse(differs(0x102030, 0x182838))
        assertTrue(differs(0x102030, 0x102039))
        assertFalse(differs(0xff102030.toInt(), 0x102030))
    }

    @Test fun textOnTheWallpaperIsDarkOnlyIfAllOfItIsLight() {
        assertEquals(1, hints(0xffffff, 0xc0e0ff))
        assertEquals(0, hints(0xffffff, 0x404040))
        assertEquals(0, hints(0x5cb4e9, 0x5cb4e9))
        assertEquals(2, hints(0x04060f, 0x1d2b5c))
    }
}
