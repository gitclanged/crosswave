package app.crosswave

import android.app.Application
import android.net.Uri
import android.os.CancellationSignal
import android.os.StatFs
import android.system.Os
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File
import java.io.FileOutputStream

// A cancelled provider may still be returning a descriptor after the activity
// closes. Do not let a newly opened settings window reset its cancellation.
private val imports = Mutex()

internal const val MUSIC = "music_enabled"

internal class Setup(private val app: Application) : AndroidViewModel(app) {
    var controls by mutableStateOf<Controls?>(null)
        private set
    var ready by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null)
    var progress by mutableStateOf<Int?>(null)
        private set
    var video by mutableStateOf<VideoTask?>(null)
        private set
    var saved by mutableStateOf<SavedVideo?>(null)

    /** The text of the file with the user's own presets. Null if it cannot be read. Then it has to stay as it is. */
    var library by mutableStateOf<String?>(null)
        private set
    private var signal: CancellationSignal? = null
    private val saves = Channel<String>(Channel.CONFLATED)
    private val keeps = Channel<String>(Channel.CONFLATED)

    init {
        viewModelScope.launch {
            if (!Native.available) {
                problem = "This build is missing the Android renderer. Install the complete Crosswave APK."
                return@launch
            }
            val dir = withContext(Dispatchers.IO) { app.store }
            val (installed, loaded) = withContext(Dispatchers.IO) {
                dir.resolve(PACK).isFile to Controls.parse(Native.describe(runCatching { dir.readSettings() }.getOrDefault("")))
            }
            library = withContext(Dispatchers.IO) { runCatching { readPresets(dir.resolve(PRESETS)) }.getOrNull() }
            ready = installed
            controls = loaded
        }
        keep(saves, CONFIG, "Couldn’t save settings. Check free space.", Native::canonical)
        keep(keeps, PRESETS, "Couldn’t save your presets. Check free space.") { it }
    }

    private fun readPresets(file: File): String? {
        if (file.length() > LONGEST_TEXT) return null
        val text = if (file.exists()) file.readText() else ""
        return Native.presets(text, "", Presets.LOOK, "", "")?.let(Presets::parse)?.file
    }

    /** Writes the most recent text even if the user immediately leaves settings. */
    private fun keep(texts: Channel<String>, name: String, failure: String, prepare: (String) -> String) {
        CoroutineScope(Dispatchers.IO).launch {
            for (text in texts) {
                try {
                    val dir = app.store
                    val temp = dir.resolve("$name.tmp")
                    FileOutputStream(temp).use {
                        it.write(prepare(text).toByteArray())
                        it.fd.sync()
                    }
                    Os.rename(temp.path, dir.resolve(name).path)
                } catch (_: Exception) {
                    withContext(Dispatchers.Main) { problem = failure }
                }
                delay(100)
            }
        }
    }

    fun apply(next: Controls) {
        if (controls?.text == next.text) return
        controls = next
        saves.trySend(next.text)
    }

    /** Turns on what needs the permission that has just been given. */
    fun react() {
        controls?.let { apply(it.edit(MUSIC, "true")) }
        Ears.look()
    }

    /** What is there, for the present settings. */
    fun presets() = ask(Presets.LOOK, "", "")

    fun preset(action: Int, name: String = "", new: String = "") {
        val next = ask(action, name, new) ?: return
        if (next.file != library) {
            if (next.file.length > Presets.ROOM) {
                problem = "There’s no room for another preset. Delete one first."
                return
            }
            library = next.file
            keeps.trySend(next.file)
        }
        apply(Controls.parse(Native.describe(next.settings)))
    }

    private fun ask(action: Int, name: String, new: String): Presets? {
        val file = library ?: return null
        val text = controls?.text ?: return null
        return Native.presets(file, text, action, name, new)?.let(Presets::parse)
    }

    fun choose(uri: Uri) {
        if (progress != null) return
        problem = null
        progress = 0
        val cancellation = CancellationSignal()
        signal = cancellation
        viewModelScope.launch {
            val message = imports.withLock {
                if (cancellation.isCanceled) return@withLock null
                Native.progress(Native.BEGIN)
                val monitor = launch {
                    while (isActive) {
                        progress = Native.progress(0).coerceIn(0, 100)
                        delay(100)
                    }
                }
                val result = withContext(Dispatchers.IO) { convert(uri, cancellation) }
                monitor.cancel()
                result
            }
            signal = null
            progress = null
            if (message == "") ready = true
            problem = message?.takeUnless { it.isEmpty() || cancellation.isCanceled }
        }
    }

    private fun convert(uri: Uri, cancellation: CancellationSignal): String = try {
        app.contentResolver.openFileDescriptor(uri, "r", cancellation)?.use {
            val cache = app.cacheDir.path
            Native.convert(it.fd, app.store.path, cache, StatFs(cache).availableBytes)
        } ?: "The update couldn’t be read. Try a local copy."
    } catch (_: SecurityException) {
        "Access was denied. Copy the file to Downloads and try again."
    } catch (_: java.io.FileNotFoundException) {
        "The file is missing. Choose PS3UPDAT.PUP again."
    } catch (_: Exception) {
        "The update couldn’t be read. Try a local copy."
    }

    fun record(width: Int, height: Int) {
        if (progress != null || !ready) return
        val text = controls?.text ?: return
        val task = VideoTask()
        video = task
        problem = null
        progress = 0
        viewModelScope.launch {
            try {
                saved = withContext(Dispatchers.IO) {
                    var last = 0
                    saveVideo(app, width, height, text, task) { percent ->
                        if (percent != last) {
                            last = percent
                            launch(Dispatchers.Main) { progress = percent }
                        }
                    }
                }
            } catch (_: CancellationException) {
                // The writer has removed its pending MediaStore row.
            } catch (_: UnsupportedOperationException) {
                problem = "This phone couldn’t start a video encoder at 30 or 60 frames per second."
            } catch (_: Exception) {
                problem = "Couldn’t save the video. Check free space and try again."
            } finally {
                progress = null
                video = null
            }
        }
    }

    fun cancel() {
        video?.cancel()
        val pending = signal ?: return
        Native.progress(Native.CANCEL)
        pending.cancel()
    }

    override fun onCleared() {
        cancel()
        saves.close()
        keeps.close()
    }
}
