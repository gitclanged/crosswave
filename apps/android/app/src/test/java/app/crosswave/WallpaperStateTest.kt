package app.crosswave

import android.app.WallpaperManager.FLAG_LOCK
import android.app.WallpaperManager.FLAG_SYSTEM
import app.crosswave.WallpaperState.Request.*
import org.junit.Assert.*
import org.junit.Test

class WallpaperStateTest {
    @Test fun hiddenWakePrimesOnlyTheNextDestination() {
        val state = WallpaperState()
        assertTrue(state.retarget(FLAG_LOCK))
        assertFalse(state.retarget(FLAG_LOCK))
        assertEquals(POST_FRAME, state.command("android.wallpaper.wakingup"))
        assertEquals(IGNORE, state.command("android.wallpaper.keyguardgoingaway"))
        assertTrue(state.retarget(FLAG_SYSTEM))
        assertEquals(IGNORE, state.command("android.wallpaper.wakingup"))
        assertEquals(POST_FRAME, state.command("android.wallpaper.keyguardgoingaway"))
        assertFalse(state.running)
    }

    @Test fun sleepStopsEarlyEvenWhenVisible() {
        val state = WallpaperState()
        state.visibility(true)
        assertTrue(state.running)
        assertEquals(STOP, state.command("android.wallpaper.goingtosleep"))
        assertFalse(state.running)
        assertEquals(IGNORE, state.command("other"))
        assertFalse(state.running)
        assertEquals(POST_FRAME, state.command("android.wallpaper.wakingup"))
        assertTrue(state.running)
        state.visibility(false)
        assertFalse(state.running)
    }

    @Test fun worksWithoutFlagsOrMatchingWakeCommand() {
        val state = WallpaperState()
        for (flags in listOf(0, FLAG_LOCK or FLAG_SYSTEM)) {
            state.retarget(flags)
            state.visibility(false)
            assertEquals(POST_FRAME, state.command("android.wallpaper.wakingup"))
            assertEquals(POST_FRAME, state.command("android.wallpaper.keyguardgoingaway"))
            assertFalse(state.running)
            state.command("android.wallpaper.goingtosleep")
            state.visibility(true)
            assertTrue(state.running)
        }
    }
}
