package app.crosswave

import android.content.Context
import android.view.Surface
import java.io.File

internal const val PACK = "wave.cwpack"
internal const val CONFIG = "settings.ini"
internal const val PRESETS = "presets.ini"

/**
 * Where all of these live. It is readable before the first unlock after a restart, so that the wave is there from the
 * start. Nothing in it is personal: a pack made from the console's update, and how the wave should look.
 */
internal val Context.store: File get() = createDeviceProtectedStorageContext().noBackupFilesDir

internal object Native {
    val available = try {
        System.loadLibrary("crosswave_android")
        true
    } catch (_: UnsatisfiedLinkError) {
        false
    }

    /** These answer null if they cannot read the text. */
    external fun describe(text: String): String?
    external fun canonical(text: String): String?
    external fun presets(file: String, text: String, action: Int, name: String, new: String): String?
    /** The name that a preset will get when somebody types [name]. Empty or null, for half an emoji, if it cannot be one. */
    external fun clean(name: String): String?

    // Exactly one import per application. Poll on the UI thread while convert owns the file.
    const val BEGIN = 1
    const val CANCEL = 2
    external fun progress(action: Int): Int
    external fun convert(fd: Int, dir: String, cache: String, free: Long): String?

    // Per-render-thread state. Never share handles across engines or retain Java objects.
    const val READY = 0
    const val NO_PACK = 1
    const val TOO_WEAK = 2
    external fun attach(surface: Surface, pack: String): Int
    external fun configure(text: String, saver: Boolean, app: Boolean, width: Int, height: Int): Boolean
    /** Call it after [configure] and before the first image that follows [hidden] seconds without any. */
    external fun wake(hidden: Float, playing: Boolean)
    external fun listens(): Boolean
    external fun covers(): Boolean
    /** [hz]: how often the display shows a new image at the moment. Returns when to draw the next one. */
    external fun frame(nanos: Long, date: Int, second: Int, hz: Float): Long
    /** How many images per second the picture wants now. May be infinite. */
    external fun rate(): Float
    /** The background at the top and at the bottom while no music changes it, or 0. */
    external fun colours(date: Int, second: Int): Long
    external fun present(): Boolean
    external fun detach(finish: Boolean)

    // For all render threads of the process. Any thread may call it.
    external fun hear(snapshot: ByteArray, size: Int, rate: Int, nanos: Long, volume: Float)
    external fun player(playing: Boolean)
    external fun cover(rgba: ByteArray?, width: Int, height: Int)

    // These calls and the codec's EGL timestamps all run on one worker thread.
    external fun beginVideo(surface: Surface, pack: String, settings: String, width: Int, height: Int,
                            fps: Int, date: Int, second: Int): Int
    external fun drawVideo(): Long
    external fun endVideo()
}
