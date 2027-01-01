package app.crosswave

import android.app.WallpaperManager.FLAG_LOCK
import android.app.WallpaperManager.FLAG_SYSTEM

/** Commands are optional hints. Visibility alone must work on every launcher. */
internal class WallpaperState {
    enum class Request { IGNORE, STOP, POST_FRAME }

    private var visible = false
    private var asleep = false
    private var destinations = 0
    val running get() = visible && !asleep

    fun visibility(show: Boolean) {
        visible = show
        if (show) asleep = false
    }

    fun retarget(flags: Int): Boolean {
        val old = destinations
        destinations = flags and (FLAG_SYSTEM or FLAG_LOCK)
        return destinations != old
    }

    fun command(action: String?): Request {
        val next = when (action) {
            "android.wallpaper.goingtosleep" -> {
                asleep = true
                return Request.STOP
            }
            "android.wallpaper.wakingup" -> FLAG_LOCK
            "android.wallpaper.keyguardgoingaway" -> FLAG_SYSTEM
            else -> return Request.IGNORE
        }
        asleep = false
        // With no destination information the engine may serve both screens.
        return if (visible || destinations == 0 || destinations and next != 0) Request.POST_FRAME
        else Request.IGNORE
    }
}
