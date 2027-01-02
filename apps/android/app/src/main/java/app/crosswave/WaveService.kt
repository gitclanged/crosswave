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
    private val engines = mutableSetOf<Wave>()
    private val files by lazy {
        object : FileObserver(store, MOVED_TO or CLOSE_WRITE) {
            override fun onEvent(event: Int, path: String?) {
                if (path == PACK || path == CONFIG) {
                    main.post { engines.forEach { it.changed(path == PACK) } }
                }
            }
        }
    }

    override fun onCreateEngine(): Engine = Wave()

    private inner class Wave : Engine() {
        private lateinit var player: Player
        /** Nothing until it is known. Android keeps the colours that come first for a while, even if better ones follow. */
        private var colours: WallpaperColors? = null
        private var surface: SurfaceHolder? = null
        private val state = WallpaperState()
        private val renew = Runnable { if (!state.running) refresh() }

        override fun onCreate(holder: SurfaceHolder) {
            super.onCreate(holder)
            holder.setFormat(PixelFormat.RGBA_8888)
            setOffsetNotificationsEnabled(false)
            if (Build.VERSION.SDK_INT >= 34) state.retarget(wallpaperFlags)
            val context = if (Build.VERSION.SDK_INT >= 30) displayContext ?: this@WaveService else this@WaveService
            player = Player(context, hint = isPreview, inApp = false) { upper, lower ->
                val old = colours
                if (old == null || differs(old.primaryColor.toArgb(), upper) ||
                    differs((old.secondaryColor ?: old.primaryColor).toArgb(), lower)) {
                    val (top, bottom) = Color.valueOf(upper) to Color.valueOf(lower)
                    colours = if (Build.VERSION.SDK_INT >= 31) WallpaperColors(top, bottom, null, hints(upper, lower))
                        else WallpaperColors(top, bottom, null)
                    notifyColorsChanged()
                }
            }
            // While nothing changes, this costs nothing.
            if (engines.add(this) && engines.size == 1) files.startWatching()
        }

        override fun onComputeColors(): WallpaperColors? = colours

        fun changed(pack: Boolean) {
            if (state.running) return player.reload(pack)
            // On the way back to the home screen, Android first shows the last picture. That should not be the one from before.
            // Draw it once after the last of several changes.
            if (pack) player.hide()
            main.removeCallbacks(renew)
            main.postDelayed(renew, 300)
        }

        override fun onVisibilityChanged(visible: Boolean) {
            state.visibility(visible)
            main.removeCallbacks(renew)
            if (visible) surface?.let(player::show) else player.hide()
        }

        override fun onWallpaperFlagsChanged(which: Int) {
            if (Build.VERSION.SDK_INT >= 34 && state.retarget(which)) {
                if (colours != null) notifyColorsChanged()
                if (state.running) refresh()
            }
        }

        override fun onCommand(action: String?, x: Int, y: Int, z: Int, extras: Bundle?, resultRequested: Boolean): Bundle? {
            when (state.command(action)) {
                WallpaperState.Request.STOP -> player.hide()
                WallpaperState.Request.POST_FRAME -> refresh()
                WallpaperState.Request.IGNORE -> Unit
            }
            return super.onCommand(action, x, y, z, extras, resultRequested)
        }

        private fun refresh() {
            val holder = surface ?: return
            player.show(holder, animate = state.running, redraw = true)
        }

        override fun onSurfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
            surface = holder
            if (state.running) player.show(holder)
        }

        override fun onSurfaceRedrawNeeded(holder: SurfaceHolder) {
            surface = holder
            player.show(holder, animate = state.running, redraw = true, wait = true)
        }

        override fun onSurfaceDestroyed(holder: SurfaceHolder) {
            surface = null
            main.removeCallbacks(renew)
            player.hide(wait = true)
        }

        // The launcher already transforms the surface. A second zoom would crop the ribbon.
        override fun onZoomChanged(zoom: Float) = Unit

        override fun onDestroy() {
            main.removeCallbacks(renew)
            if (engines.remove(this) && engines.isEmpty()) files.stopWatching()
            player.close()
            super.onDestroy()
        }
    }
}
