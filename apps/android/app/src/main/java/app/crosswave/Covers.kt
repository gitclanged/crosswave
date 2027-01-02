package app.crosswave

import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.graphics.Bitmap
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSession
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Handler
import android.service.notification.NotificationListenerService
import java.nio.ByteBuffer
import kotlin.math.roundToInt

/**
 * Only its entry in the manifest matters. Android shows album covers to apps that may read notifications and has no smaller
 * permission for them. This never reads one, and the manifest asks Android not to start it at all.
 */
class CoverAccess : NotificationListenerService() {
    /** For versions of Android that start it anyway. */
    override fun onListenerConnected() = requestUnbind()
}

internal val Context.coverAccess get() = ComponentName(this, CoverAccess::class.java)

internal fun Context.mayReadCovers() = try {
    getSystemService(NotificationManager::class.java).isNotificationListenerAccessGranted(coverAccess)
} catch (_: RuntimeException) {
    // Before the phone is unlocked for the first time, hardly anything is certain.
    false
}

/**
 * Follows the players of other apps: whether they play, and the cover of the song. Everything here runs on the thread of
 * [worker] and only when a player changes something. [tell] gets whether any of them plays, or null if nobody knows.
 */
internal class Covers(
    private val context: Context,
    private val worker: Handler,
    private val tell: (Boolean?) -> Unit,
) {
    private val sessions = context.getSystemService(MediaSessionManager::class.java)
    private val list = MediaSessionManager.OnActiveSessionsChangedListener {
        // When somebody takes the permission away, Android drops this listener with a last empty list. Only a closed one
        // starts again.
        if (context.mayReadCovers()) follow(it.orEmpty()) else look(true)
    }
    private val none = Runnable { Native.cover(null, 0, 0) }
    private var players = listOf<Follower>()
    private var open = false
    private var shown: MediaSession.Token? = null

    /** The permission can come and go at any time. */
    fun look(wanted: Boolean) {
        val allowed = wanted && context.mayReadCovers()
        if (wanted && !allowed) none.run()
        if (allowed == open) return
        if (!allowed) return close()
        try {
            sessions.addOnActiveSessionsChangedListener(list, context.coverAccess, worker)
            open = true
            follow(sessions.getActiveSessions(context.coverAccess))
        } catch (_: RuntimeException) {
            close()
        }
    }

    /** The last cover stays known. A picture that returns during the same song has it at once. */
    fun close() {
        worker.removeCallbacks(none)
        runCatching { sessions.removeOnActiveSessionsChangedListener(list) }
        open = false
        players.forEach(Follower::leave)
        players = emptyList()
        shown = null
        tell(null)
    }

    private fun follow(controllers: List<MediaController>) {
        if (!open) return
        val known = players.associateBy { it.controller.sessionToken }
        players = controllers.map { known[it.sessionToken] ?: Follower(it) }
        (known.values - players.toSet()).forEach(Follower::leave)
        choose()
    }

    private fun choose() {
        tell(if (players.isEmpty()) null else players.any { it.plays })
        // Android puts the most important one first.
        val next = prefer(players, { it.plays }, { it.isHere })
        if (next != null && next.controller.sessionToken == shown) return
        shown = next?.controller?.sessionToken
        show(next?.controller?.metadata)
    }

    private fun show(metadata: MediaMetadata?) {
        worker.removeCallbacks(none)
        val cover = try {
            ART.firstNotNullOfOrNull { metadata?.getBitmap(it) }?.let(::thumbnail)
        } catch (_: RuntimeException) {
            null
        } catch (_: OutOfMemoryError) {
            // Android shrinks most of them, but not every phone has to. The wave matters more than its colors.
            null
        }
        // Many players send the title first and the cover a moment later.
        if (cover == null) worker.postDelayed(none, 500)
        else Native.cover(cover.rgba, cover.width, cover.height)
    }

    private inner class Follower(val controller: MediaController) : MediaController.Callback() {
        var plays: Boolean
        val isHere get() = controller.playbackInfo?.playbackType == MediaController.PlaybackInfo.PLAYBACK_TYPE_LOCAL

        init {
            // In this order, so that no change gets lost in between.
            controller.registerCallback(this, worker)
            plays = controller.playbackState?.state in PLAYS
        }

        fun leave() = controller.unregisterCallback(this)

        override fun onPlaybackStateChanged(state: PlaybackState?) {
            // Players also report each new position here.
            val now = state?.state in PLAYS
            if (now == plays) return
            plays = now
            choose()
        }

        // Android's own comparison of metadata ignores pictures, so every call counts.
        override fun onMetadataChanged(metadata: MediaMetadata?) {
            if (controller.sessionToken == shown) show(metadata)
        }
    }

    companion object {
        private val ART = listOf(
            MediaMetadata.METADATA_KEY_ALBUM_ART, MediaMetadata.METADATA_KEY_ART, MediaMetadata.METADATA_KEY_DISPLAY_ICON,
        )
        private val PLAYS = setOf(
            PlaybackState.STATE_PLAYING, PlaybackState.STATE_BUFFERING, PlaybackState.STATE_FAST_FORWARDING,
            PlaybackState.STATE_REWINDING, PlaybackState.STATE_SKIPPING_TO_NEXT, PlaybackState.STATE_SKIPPING_TO_PREVIOUS,
            PlaybackState.STATE_SKIPPING_TO_QUEUE_ITEM,
        )

        /** What the players say right now, or null if nobody knows. For a moment at which nobody follows them. */
        fun playsNow(context: Context): Boolean? = try {
            if (!context.mayReadCovers()) null
            else context.getSystemService(MediaSessionManager::class.java).getActiveSessions(context.coverAccess)
                .takeIf { it.isNotEmpty() }?.any { it.playbackState?.state in PLAYS }
        } catch (_: RuntimeException) {
            null
        }
    }
}

/** Whoever plays comes first, and among those whoever plays on this phone instead of sending the music elsewhere. */
internal fun <T> prefer(players: List<T>, plays: (T) -> Boolean, isHere: (T) -> Boolean) =
    players.firstOrNull { plays(it) && isHere(it) } ?: players.firstOrNull(plays) ?: players.firstOrNull()

/** The longest side of what the native side takes. */
internal const val COVER = 64

internal class Thumbnail(val rgba: ByteArray, val width: Int, val height: Int)

private fun thumbnail(source: Bitmap): Thumbnail? {
    // The pixels of a bitmap in graphics memory cannot be read.
    var small = if (source.config == Bitmap.Config.HARDWARE) source.copy(Bitmap.Config.ARGB_8888, false) else source
    // In steps, because each pixel of the result only looks at four of those before.
    while (small != null && maxOf(small.width, small.height) > 2 * COVER) small = small.scaled(small.width / 2, small.height / 2)
    if (small == null) return null
    val (width, height) = fitted(small.width, small.height)
    val pixels = IntArray(width * height)
    small.scaled(width, height).getPixels(pixels, 0, width, 0, 0, width, height)
    return Thumbnail(rgba(pixels), width, height)
}

private fun Bitmap.scaled(width: Int, height: Int) =
    Bitmap.createScaledBitmap(this, width.coerceAtLeast(1), height.coerceAtLeast(1), true)

internal fun fitted(width: Int, height: Int): Pair<Int, Int> {
    val scale = (COVER / maxOf(width, height).toFloat()).coerceAtMost(1f)
    return (width * scale).roundToInt().coerceAtLeast(1) to (height * scale).roundToInt().coerceAtLeast(1)
}

/** From Android's order of the channels to that of everybody else. */
internal fun rgba(argb: IntArray): ByteArray {
    val bytes = ByteBuffer.allocate(argb.size * 4)
    for (pixel in argb) bytes.putInt(pixel shl 8 or (pixel ushr 24))
    return bytes.array()
}
