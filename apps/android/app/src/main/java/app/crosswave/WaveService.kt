package app.crosswave

import android.app.WallpaperColors
import android.graphics.Color
import android.graphics.PixelFormat
import android.os.Build
import android.os.Bundle
import android.os.FileObserver
import android.os.Handler
import android.os.Looper
import android.service.wallpaper.WallpaperService
import android.view.SurfaceHolder

class WaveService : WallpaperService() {
    // FileObserver uses one inotify watch per directory in the process. A
    // second independent watch could displace the home engine during preview.
    private val main = Handler(Looper.getMainLooper())
    private val visible = mutableSetOf<Player>()
    private val files by lazy {
        object : FileObserver(store, MOVED_TO or CLOSE_WRITE) {
            override fun onEvent(event: Int, path: String?) {
                if (path == PACK || path == CONFIG) {
                    main.post { visible.forEach { it.reload(path == PACK) } }
                }
            }
        }
    }

    private fun watch(player: Player, enabled: Boolean) {
        if (enabled) {
            if (visible.add(player) && visible.size == 1) files.startWatching()
        } else if (visible.remove(player) && visible.isEmpty()) files.stopWatching()
    }

    override fun onCreateEngine(): Engine = Wave()

    private inner class Wave : Engine() {
        private lateinit var player: Player
        private var colours = WallpaperColors(Color.valueOf(SKY), Color.valueOf(SEA), null)
        private var surface: SurfaceHolder? = null
        private val state = WallpaperState()

        override fun onCreate(holder: SurfaceHolder) {
            super.onCreate(holder)
            holder.setFormat(PixelFormat.RGBA_8888)
            setOffsetNotificationsEnabled(false)
            if (Build.VERSION.SDK_INT >= 34) state.retarget(wallpaperFlags)
            val context = if (Build.VERSION.SDK_INT >= 30) displayContext ?: this@WaveService else this@WaveService
            player = Player(context, isPreview) { upper, lower ->
                val next = WallpaperColors(Color.valueOf(upper), Color.valueOf(lower), null)
                if (colours != next) {
                    colours = next
                    notifyColorsChanged()
                }
            }
        }

        override fun onComputeColors(): WallpaperColors = colours

        override fun onVisibilityChanged(visible: Boolean) {
            state.visibility(visible)
            watch(player, visible && surface != null)
            if (visible) surface?.let(player::show) else player.hide()
        }

        override fun onWallpaperFlagsChanged(which: Int) {
            if (Build.VERSION.SDK_INT >= 34 && state.retarget(which)) {
                notifyColorsChanged()
                if (state.running) refresh()
            }
        }

        override fun onCommand(action: String?, x: Int, y: Int, z: Int, extras: Bundle?, resultRequested: Boolean): Bundle? {
            when (state.command(action)) {
                WallpaperState.Request.STOP -> {
                    watch(player, false)
                    player.hide()
                }
                WallpaperState.Request.POST_FRAME -> refresh()
                WallpaperState.Request.IGNORE -> Unit
            }
            return super.onCommand(action, x, y, z, extras, resultRequested)
        }

        private fun refresh() {
            val holder = surface ?: return
            watch(player, state.running)
            player.show(holder, animate = state.running, redraw = true)
        }

        override fun onSurfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
            surface = holder
            watch(player, state.running)
            if (state.running) player.show(holder)
        }

        override fun onSurfaceRedrawNeeded(holder: SurfaceHolder) {
            surface = holder
            watch(player, state.running)
            player.show(holder, animate = state.running, redraw = true, wait = true)
        }

        override fun onSurfaceDestroyed(holder: SurfaceHolder) {
            surface = null
            watch(player, false)
            player.hide(wait = true)
        }

        // The launcher already transforms the surface. A second zoom would crop the ribbon.
        override fun onZoomChanged(zoom: Float) = Unit

        override fun onDestroy() {
            watch(player, false)
            player.close()
            super.onDestroy()
        }
    }
}
