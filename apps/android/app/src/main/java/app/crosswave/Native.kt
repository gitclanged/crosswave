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

/** The most that the native side takes as one text. */
internal const val LONGEST_TEXT = 65_536L

internal fun File.readSettings(): String {
    val file = resolve(CONFIG)
    return if (file.isFile && file.length() <= LONGEST_TEXT) file.readText() else ""
}

internal object Native {
    val available = try {
        System.loadLibrary("crosswave_android")
        true
    } catch (_: UnsatisfiedLinkError) {
        false
    }

    external fun describe(text: String): String
    external fun canonical(text: String): String
    external fun presets(file: String, text: String, action: Int, name: String, new: String): String?

    // Exactly one import per application. Poll on the UI thread while convert owns the file.
    const val BEGIN = 1
    const val CANCEL = 2
    external fun progress(action: Int): Int
    external fun convert(fd: Int, dir: String, cache: String, free: Long): String?

    // Per-render-thread state. Never share handles across engines or retain Java objects.
    external fun attach(surface: Surface, pack: String): Int
    external fun configure(text: String, saver: Boolean, hz: Float, width: Int, height: Int): Int
    external fun listens(): Boolean
    external fun frame(nanos: Long, date: Int, second: Int, sample: Boolean): Long
    external fun colours(): Long
    external fun present(): Boolean
    external fun detach(finish: Boolean)

    // For all render threads of the process. Any thread may call it.
    external fun hear(snapshot: ByteArray, size: Int, rate: Int, nanos: Long, volume: Float)

    // These calls and the codec's EGL timestamps all run on one worker thread.
    external fun beginVideo(surface: Surface, pack: String, settings: String, width: Int, height: Int,
                            fps: Int, date: Int, second: Int): Int
    external fun drawVideo(): Long
    external fun endVideo()
}
