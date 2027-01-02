package app.crosswave

import android.content.Context
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.NoSuchFileException
import java.nio.file.StandardCopyOption.ATOMIC_MOVE

/** In bytes. The native side takes no more characters than that as one text. */
internal const val LONGEST_TEXT = 65_536

/** An empty text if there is no such file yet, and null if it cannot be read. Nothing may then replace it unasked. */
internal fun File.readStored(name: String): String? {
    val file = resolve(name).toPath()
    return try {
        if (Files.size(file) > LONGEST_TEXT) null else String(Files.readAllBytes(file))
    } catch (_: NoSuchFileException) {
        ""
    } catch (_: IOException) {
        null
    }
}

/**
 * Writes the settings and the presets. A screen that has just been closed may still have something to write while the next
 * one opens, so the whole process has one of these, and whoever reads gets what was handed over last.
 */
internal class Keeper(private val folder: () -> File, private val prepare: (String, String) -> String) {
    private val known = mutableMapOf<String, String>()
    private val due = linkedMapOf<String, String>()
    private val bell = Channel<Unit>(Channel.CONFLATED)

    /** The names of files that could not be written. */
    val failures = Channel<String>(Channel.CONFLATED)

    init {
        CoroutineScope(Dispatchers.IO).launch {
            for (ring in bell) while (true) {
                val (name, text) = next() ?: break
                if (!store(name, text)) {
                    forget(name, text)
                    failures.trySend(name)
                }
                // A finger on a slider has more to say than a memory chip should have to write.
                delay(100)
            }
        }
    }

    fun write(name: String, text: String) {
        synchronized(due) {
            known[name] = text
            // At the end of the queue, so that the files are written in the order of their last changes.
            due.remove(name)
            due[name] = text
        }
        bell.trySend(Unit)
    }

    fun read(name: String): String? = synchronized(due) { known[name] } ?: folder().readStored(name)

    private fun next() = synchronized(due) {
        due.entries.firstOrNull()?.toPair()?.also { due.remove(it.first) }
    }

    /** The next screen must show what the wallpaper shows, and that only knows the file. */
    private fun forget(name: String, text: String) {
        synchronized(due) { if (name !in due && known[name] == text) known.remove(name) }
        // Half a text would take up the space that is missing.
        runCatching { folder().resolve("$name.tmp").delete() }
    }

    private fun store(name: String, text: String) = try {
        val temp = folder().resolve("$name.tmp")
        FileOutputStream(temp).use {
            it.write(prepare(name, text).toByteArray())
            it.fd.sync()
        }
        Files.move(temp.toPath(), folder().resolve(name).toPath(), ATOMIC_MOVE)
        true
    } catch (_: Exception) {
        false
    }

    companion object {
        private var shared: Keeper? = null

        @Synchronized fun of(app: Context) = shared ?: Keeper({ app.store }) { name, text ->
            if (name == CONFIG) checkNotNull(Native.canonical(text)) else text
        }.also { shared = it }
    }
}
