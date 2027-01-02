package app.crosswave

import android.app.Application
import android.app.WallpaperManager
import android.net.Uri
import android.os.Build
import android.os.CancellationSignal
import android.os.StatFs
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

// A cancelled provider may still be returning a descriptor after the activity
// closes. Do not let a newly opened settings window reset its cancellation.
private val imports = Mutex()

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
    /** Whether the file with the settings is there, but cannot be read. */
    var unreadable by mutableStateOf(false)
        private set

    /** Whether Android shows album covers to Crosswave. */
    var covers by mutableStateOf(false)
        private set
    /** Whether Crosswave is the phone's wallpaper now. */
    var worn by mutableStateOf(true)
        private set
    val access = app.coverAccess
    private var signal: CancellationSignal? = null
    private val raised = Raised()
    private val keeper = Keeper.of(app)

    init {
        viewModelScope.launch {
            for (name in keeper.failures) {
                problem = "Couldn’t save your ${if (name == CONFIG) "settings" else "presets"}. Check free space."
            }
        }
        load()
    }

    fun load() {
        problem = null
        unreadable = false
        if (!Native.available) {
            problem = "This build is missing the Android renderer. Install the complete Crosswave APK."
            return
        }
        viewModelScope.launch {
            val (installed, text) = withContext(Dispatchers.IO) {
                app.store.resolve(PACK).isFile to keeper.read(CONFIG)
            }
            library = readPresets()
            ready = installed
            val known = text?.let(Native::describe)
            if (known != null) controls = Controls.parse(known)
            else {
                // The defaults in its place would look like the user's choice, and the next change would make them that.
                unreadable = true
                problem = "Crosswave can’t read your settings."
            }
        }
    }

    private suspend fun readPresets() = withContext(Dispatchers.IO) {
        keeper.read(PRESETS)?.let { Native.presets(it, "", Presets.LOOK, "", "") }?.let(Presets::parse)?.file
    }

    /** Only if the user says so. */
    fun startAfresh() {
        val initial = Controls.parse(Native.describe("") ?: return)
        problem = null
        unreadable = false
        controls = initial
        // Otherwise the same question would come again the next time.
        keeper.write(CONFIG, initial.text)
    }

    /** People may come back from Android's settings or from its wallpaper picker. */
    fun resume() {
        covers = app.mayReadCovers()
        Ears.look()
        viewModelScope.launch {
            // Perhaps the file could not be read only for a moment. Before there are settings, this is still on its way.
            if (library == null && controls != null) library = readPresets()
            worn = withContext(Dispatchers.IO) {
                // A phone that does not say is no reason to alarm anybody.
                runCatching {
                    val manager = WallpaperManager.getInstance(app)
                    val lock = if (Build.VERSION.SDK_INT >= 34) manager.getWallpaperInfo(WallpaperManager.FLAG_LOCK) else null
                    listOf(manager.wallpaperInfo, lock).any { it?.packageName == app.packageName }
                }.getOrDefault(true)
            }
        }
    }

    fun edit(key: String, value: String) = change { it.edit(key, value) }

    /** [how] gets the settings of this moment. Those that a button was drawn with may be older. */
    fun change(how: (Controls) -> Controls) {
        val now = controls ?: return
        val next = how(now)
        if (next.text == now.text) return
        problem = null
        controls = next
        keeper.write(CONFIG, next.text)
    }

    /** Turns on what needs the permission that has just been given. */
    fun react() {
        edit(MUSIC, "true")
        Ears.look()
    }

    /** What is there, for the present settings. Takes too long for the thread that follows the finger. */
    suspend fun presets(): Presets? {
        val (file, text) = (library ?: return null) to (controls?.text ?: return null)
        return withContext(Dispatchers.Default) { Native.presets(file, text, Presets.LOOK, "", "")?.let(Presets::parse) }
    }

    fun preset(action: Int, name: String = "", new: String = "") {
        val before = controls ?: return
        val next = Native.presets(library ?: return, before.text, action, name, new)?.let(Presets::parse) ?: return
        if (next.file != library) {
            if (next.file.toByteArray().size > LONGEST_TEXT) {
                problem = "There’s no room for another preset. Delete one first."
                return
            }
            problem = null
            library = next.file
            keeper.write(PRESETS, next.file)
        }
        val after = Controls.parse(Native.describe(next.settings) ?: return)
        if (action == Presets.ADOPT) raised.adopted(before, after)
        change { if (action == Presets.LEAVE) raised.left(after) else after }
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

    override fun onCleared() = cancel()
}
