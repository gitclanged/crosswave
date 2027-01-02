package app.crosswave

import android.Manifest.permission.RECORD_AUDIO
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.media.AudioPlaybackConfiguration
import android.media.audiofx.Visualizer
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Process
import android.os.SystemClock
import app.crosswave.Hearing.Act
import app.crosswave.Hearing.Heard
import app.crosswave.Hearing.Status
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlin.math.pow

/**
 * The one listener of this process. It exists only while a visible picture wants to follow the music, and holds Android's
 * visualizer only while an app plays something.
 */
internal object Ears {
    /** Each with whether it wants the colours of the song's cover. */
    private val pictures = mutableMapOf<Any, Boolean>()
    /** Nothing that another one says counts. After it has been stopped, one may still have a word on its tongue. */
    private var listener: Listener? = null
    private val latest = MutableStateFlow(Status.OFF)
    val status: StateFlow<Status> = latest

    /** Whether an app plays, as the listener has told the native side. Null until it has. */
    private var plays: Boolean? = null

    /** Called on every change of a picture, which is also the moment to notice a new permission. */
    @Synchronized fun listen(picture: Any, context: Context, covers: Boolean) {
        pictures[picture] = covers
        if (listener == null) listener = Listener(context.applicationContext, ::tell, ::tell).also(Listener::start)
        look()
    }

    @Synchronized fun leave(picture: Any) {
        if (pictures.remove(picture) == null || pictures.isNotEmpty()) return
        listener?.stop()
        listener = null
        plays = null
        latest.value = Status.OFF
    }

    /** A permission may have arrived. */
    @Synchronized fun look() {
        listener?.look(pictures.values.any { it })
    }

    /**
     * The picture of this render thread returns after [hidden] seconds. Nobody may tell anything new between the question
     * whether something plays and the use of the answer, so both happen in here.
     */
    @Synchronized fun wake(context: Context, hidden: Float, listens: Boolean) =
        Native.wake(hidden, listens && (plays ?: playsNow(context)))

    /** Also if nobody has listened until now. As in the listener, a paused player with an open output does not count. */
    private fun playsNow(context: Context) = try {
        val audio = context.getSystemService(AudioManager::class.java)
        audio.mode == AudioManager.MODE_NORMAL && audio.activePlaybackConfigurations.any(::isMusic) &&
            Covers.playsNow(context) != false
    } catch (_: RuntimeException) {
        false
    }

    @Synchronized private fun tell(from: Listener, status: Status) {
        if (from === listener) latest.value = status
    }

    @Synchronized private fun tell(from: Listener, playing: Boolean) {
        if (from !== listener || playing == plays) return
        plays = playing
        Native.player(playing)
    }
}

/** Not clicks, ringtones, notifications or calls. */
private fun isMusic(player: AudioPlaybackConfiguration) = when (player.audioAttributes.usage) {
    AudioAttributes.USAGE_UNKNOWN, AudioAttributes.USAGE_MEDIA, AudioAttributes.USAGE_GAME -> true
    else -> false
}

/** [start], [look] and [stop] may be called from anywhere. All the rest runs on a thread of its own. */
private class Listener(
    private val context: Context,
    private val tell: (Listener, Status) -> Unit,
    private val tellPlays: (Listener, Boolean) -> Unit,
) {
    private val thread = HandlerThread("Crosswave sound", Process.THREAD_PRIORITY_AUDIO).apply { start() }
    private val worker = Handler(thread.looper)
    private val again = Runnable { step() }
    private val audio = context.getSystemService(AudioManager::class.java)
    private val hearing = Hearing()
    private val snapshot = ByteArray(SNAPSHOT)
    private val covers = Covers(context, worker) { plays ->
        session = plays
        tellPlayer()
    }

    private var visualizer: Visualizer? = null
    private var rate = 0
    private var volume = 1f
    private var stretched = false
    /** Another app has the visualizer, or had it until now. */
    private var lent = false
    private var playing = false
    /** What the players say about that themselves, if they may be asked. */
    private var session: Boolean? = null
    private var surveyAt = 0L
    private var told = Status.OFF

    private val players = object : AudioManager.AudioPlaybackCallback() {
        override fun onPlaybackConfigChanged(configs: List<AudioPlaybackConfiguration>) = players(configs)
    }
    private val devices = object : AudioDeviceCallback() {
        private var known = false
        override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) {
            // The first call only says what is there already.
            if (known) changed()
            known = true
        }
        override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) = changed()
        private fun changed() {
            hearing.renew(SystemClock.uptimeMillis())
            surveyAt = 0
            step()
        }
    }

    fun start() {
        worker.post {
            audio.registerAudioPlaybackCallback(players, worker)
            audio.registerAudioDeviceCallback(devices, worker)
            hearing.permit(permitted())
            players(audio.activePlaybackConfigurations)
        }
    }

    fun look(wantsCovers: Boolean) {
        worker.post {
            covers.look(wantsCovers)
            hearing.permit(permitted())
            surveyAt = 0
            step()
        }
    }

    fun stop() {
        // Nothing that still waits may delay giving the visualizer back.
        worker.postAtFrontOfQueue {
            worker.removeCallbacksAndMessages(null)
            audio.unregisterAudioPlaybackCallback(players)
            audio.unregisterAudioDeviceCallback(devices)
            covers.close()
            close()
            thread.quit()
        }
    }

    private fun permitted() = context.checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED

    private fun players(configs: List<AudioPlaybackConfiguration>) {
        playing = configs.any(::isMusic)
        if (!playing) hearing.players(false, SystemClock.uptimeMillis())
        tellPlayer()
        surveyAt = 0
        step()
    }

    /** A paused player may leave its output open. To this listener that looks like a quiet passage, but its session knows. */
    private fun tellPlayer() = tellPlays(this, playing && session != false)

    private fun step() {
        worker.removeCallbacks(again)
        while (true) {
            val now = SystemClock.uptimeMillis()
            if (hearing.watches(playing, now) && now >= surveyAt) survey(now)
            val next = hearing.next(now)
            val status = hearing.status(now)
            // Without permission, or while nothing plays, this thread sleeps until somebody calls.
            val survey = surveyAt.takeIf { hearing.watches(playing, now) && status != Status.FORBIDDEN }
            val at = listOfNotNull(next?.at, survey).minOrNull()
            if (at == null || at > now) {
                // Only now, because a visualizer that is closed for a new one is nothing to report.
                if (status != told) {
                    told = status
                    tell(this, status)
                }
                if (at != null) worker.postAtTime(again, at)
                return
            }
            when (next?.act) {
                Act.OPEN -> open(now)
                Act.READ -> read()
                Act.CLOSE -> {
                    close()
                    hearing.closed()
                }
                null -> Unit
            }
        }
    }

    /** What changes now and then while an app plays. */
    private fun survey(now: Long) {
        if (audio.mode != AudioManager.MODE_NORMAL) {
            // Internet calls run through the same output. What people say there is none of our business.
            hearing.hush()
            surveyAt = now + 2_000
            return
        }
        if (playing) hearing.players(true, now)
        surveyAt = now + 500
        val device = output()
        val decibels = if (device == null) 0f else try {
            audio.getStreamVolumeDb(AudioManager.STREAM_MUSIC, audio.getStreamVolume(AudioManager.STREAM_MUSIC), device)
        } catch (_: IllegalArgumentException) {
            0f
        }
        volume = 10f.pow(decibels / 20)
        // Most Bluetooth devices set their volume themselves and leave the samples as they are.
        val faint = device !in WIRELESS && decibels < if (stretched) FAINT + 3 else FAINT
        if (faint != stretched) {
            stretched = faint
            visualizer?.let { runCatching { it.setScalingMode(scaling()) } }
        }
    }

    private fun output(): Int? {
        if (Build.VERSION.SDK_INT >= 33) {
            val music = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build()
            return runCatching { audio.getAudioDevicesForAttributes(music).firstOrNull()?.type }.getOrNull()
        }
        // Older versions do not say. They prefer what was plugged in or connected over their own speaker.
        val types = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS).map { it.type }
        return OUTPUTS.firstOrNull { it in types }
    }

    /** Eight bits are too coarse for a very low volume. Android can stretch them, but that flattens the beats. */
    private fun scaling() = if (stretched) Visualizer.SCALING_MODE_NORMALIZED else Visualizer.SCALING_MODE_AS_PLAYED

    private fun open(now: Long) {
        if (!permitted()) return hearing.permit(false)
        // Session 0 is the sum of everything that plays.
        val opened = try {
            Visualizer(0)
        } catch (_: RuntimeException) {
            return hearing.failed(now)
        }
        visualizer = opened
        if (prepare(opened)) {
            hearing.opened(SNAPSHOT * 1000L / rate, now)
        } else {
            close()
            hearing.failed(now)
        }
    }

    private fun prepare(visualizer: Visualizer): Boolean = try {
        rate = visualizer.samplingRate / 1000
        // The size can only change while it is off.
        rate > 0 && visualizer.setEnabled(false) == Visualizer.SUCCESS &&
            visualizer.setCaptureSize(SNAPSHOT) == Visualizer.SUCCESS &&
            visualizer.setScalingMode(scaling()) == Visualizer.SUCCESS &&
            visualizer.setEnabled(true) == Visualizer.SUCCESS
    } catch (_: RuntimeException) {
        false
    }

    private fun read() {
        val source = visualizer
        val code = try {
            source?.getWaveForm(snapshot) ?: Visualizer.ERROR_NO_INIT
        } catch (_: IllegalStateException) {
            Visualizer.ERROR_DEAD_OBJECT
        }
        val time = System.nanoTime()
        val heard = when {
            code == Visualizer.ERROR_INVALID_OPERATION -> Heard.TAKEN
            source == null || code != Visualizer.SUCCESS -> Heard.LOST
            // The other app may have left its own choices behind.
            lent -> if (prepare(source)) Heard.SILENCE else Heard.LOST
            else -> {
                Native.hear(snapshot, snapshot.size, rate, time, if (stretched) 1f else volume)
                if (snapshot.all { it == SILENCE }) Heard.SILENCE else Heard.SOUND
            }
        }
        lent = heard == Heard.TAKEN
        if (heard == Heard.LOST) close()
        hearing.heard(heard, SystemClock.uptimeMillis())
    }

    private fun close() {
        lent = false
        visualizer?.let { runCatching(it::release) }
        visualizer = null
    }

    @SuppressLint("InlinedApi") // Older versions never report the two newer types.
    private companion object {
        /** The most that Android gives at once. */
        const val SNAPSHOT = 1024
        const val SILENCE: Byte = -128

        /** In decibels. Below it, stretched samples gave better beats in a simulation with real music. */
        const val FAINT = -42f

        val WIRELESS = listOf(
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_BLE_SPEAKER,
            AudioDeviceInfo.TYPE_HEARING_AID,
        )
        val OUTPUTS = WIRELESS + listOf(
            AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_DEVICE,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES, AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_BUILTIN_SPEAKER,
        )
    }
}
