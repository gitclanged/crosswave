package app.crosswave

import android.content.ContentValues
import android.content.Context
import android.media.MediaCodec
import android.media.MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface
import android.media.MediaCodecList
import android.media.MediaFormat
import android.media.MediaMuxer
import android.net.Uri
import android.opengl.EGL14
import android.opengl.EGLExt
import android.os.Environment
import android.provider.MediaStore
import android.view.Surface
import java.io.FileDescriptor
import java.nio.ByteBuffer
import java.time.LocalDateTime

private data class Plan(
    val name: String,
    val mime: String,
    val hardware: Boolean,
    val size: VideoSize,
    val bitrate: Int,
) {
    fun format() = MediaFormat.createVideoFormat(mime, size.width, size.height).apply {
        setInteger(MediaFormat.KEY_COLOR_FORMAT, COLOR_FormatSurface)
        setInteger(MediaFormat.KEY_FRAME_RATE, size.fps)
        setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
        setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
        // Keep samples in presentation order, including the seam.
        setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
        setInteger(MediaFormat.KEY_COLOR_STANDARD, MediaFormat.COLOR_STANDARD_BT709)
        setInteger(MediaFormat.KEY_COLOR_RANGE, MediaFormat.COLOR_RANGE_LIMITED)
        setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)
    }
}

private fun plans(w: Int, h: Int): List<Plan> {
    val plans = mutableListOf<Plan>()
    for (codec in MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos) {
        if (!codec.isEncoder) continue
        for (mime in codec.supportedTypes) {
            if (mime != MediaFormat.MIMETYPE_VIDEO_AVC && mime != MediaFormat.MIMETYPE_VIDEO_HEVC) continue
            val caps = runCatching { codec.getCapabilitiesForType(mime) }.getOrNull() ?: continue
            if (COLOR_FormatSurface !in caps.colorFormats) continue
            val video = caps.videoCapabilities ?: continue
            val sizes = videoSizes(w, h, video.widthAlignment, video.heightAlignment,
                video.supportedWidths.upper, video.supportedHeights.upper) { width, height, fps ->
                video.areSizeAndRateSupported(width, height, fps.toDouble())
            }
            for (size in sizes) {
                val desired = size.width.toLong() * size.height * size.fps / 8
                val bitrate = video.bitrateRange.clamp(desired.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
                plans.add(Plan(codec.name, mime, codec.isHardwareAccelerated, size, bitrate))
            }
        }
    }
    return plans.sortedWith(compareByDescending<Plan> { it.size.width.toLong() * it.size.height }
        .thenByDescending { it.size.fps }.thenByDescending { it.hardware }
        .thenByDescending { it.mime == MediaFormat.MIMETYPE_VIDEO_AVC })
}

private class Encoder(val codec: MediaCodec, val input: Surface, val size: VideoSize) : AutoCloseable {
    override fun close() {
        try {
            input.release()
            codec.stop()
        } finally {
            codec.release()
        }
    }
}

private fun encoder(w: Int, h: Int, task: VideoTask): Encoder {
    for (plan in plans(w, h)) {
        task.checkRunning()
        val codec = runCatching { MediaCodec.createByCodecName(plan.name) }.getOrNull() ?: continue
        var surface: Surface? = null
        try {
            codec.configure(plan.format(), null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            surface = codec.createInputSurface()
            codec.start()
            return Encoder(codec, surface, plan.size)
        } catch (_: Exception) {
            // A driver's reported limits can exceed what configure accepts.
            surface?.release()
            codec.release()
        }
    }
    throw UnsupportedOperationException("No compatible surface encoder")
}

private class Output(
    private val codec: MediaCodec,
    private val muxer: MediaMuxer,
    private val task: VideoTask,
    private val fps: Int,
) {
    private val info = MediaCodec.BufferInfo()
    private var track = -1
    private var samples = 0

    fun drain(end: Boolean) {
        var lastOutput = System.nanoTime()
        while (true) {
            task.checkRunning()
            val index = codec.dequeueOutputBuffer(info, if (end) 10_000L else 0L)
            when {
                index == MediaCodec.INFO_TRY_AGAIN_LATER -> {
                    if (!end) return
                    check(System.nanoTime() - lastOutput < 10_000_000_000L) { "Encoder stalled" }
                }
                index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    check(track == -1)
                    track = muxer.addTrack(codec.outputFormat)
                    muxer.start()
                }
                index >= 0 -> {
                    lastOutput = System.nanoTime()
                    val eos = info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0
                    try {
                        if (info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                            check(track >= 0)
                            val bytes = checkNotNull(codec.getOutputBuffer(index))
                            bytes.position(info.offset)
                            bytes.limit(info.offset + info.size)
                            // Some codecs add a constant timestamp offset. With B-frames
                            // disabled we can mux the original rational frame times.
                            info.presentationTimeUs = samples * 1_000_000L / fps
                            info.flags = info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM.inv()
                            muxer.writeSampleData(track, bytes, info)
                            samples++
                        }
                    } finally {
                        codec.releaseOutputBuffer(index, false)
                    }
                    if (eos) {
                        check(end)
                        return
                    }
                }
            }
        }
    }

    fun finish(count: Int) {
        codec.signalEndOfInputStream()
        drain(true)
        check(samples == count) { "Encoder dropped a frame" }
        // Mark the exact end of the last sample without encoding a repeated frame.
        info.set(0, 0, count * 1_000_000L / fps, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
        muxer.writeSampleData(track, ByteBuffer.allocateDirect(1), info)
        muxer.stop()
    }
}

// Never suspend between beginVideo and endVideo. EGL and the Rust export
// state are both thread-local. No CPU copy of the rendered frame is needed.
private fun Encoder.write(
    fd: FileDescriptor, pack: String, settings: String, task: VideoTask, report: (Int) -> Unit,
) {
    val now = LocalDateTime.now()
    val date = now.year * 10000 + now.monthValue * 100 + now.dayOfMonth
    val muxer = MediaMuxer(fd, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
    try {
        val count = Native.beginVideo(input, pack, settings, size.width, size.height, size.fps,
            date, now.toLocalTime().toSecondOfDay())
        check(count > 0)
        val display = EGL14.eglGetCurrentDisplay()
        val target = EGL14.eglGetCurrentSurface(EGL14.EGL_DRAW)
        val output = Output(codec, muxer, task, size.fps)
        repeat(count) { i ->
            output.drain(false)
            val nanos = Native.drawVideo()
            check(nanos >= 0)
            task.checkRunning()
            check(EGLExt.eglPresentationTimeANDROID(display, target, nanos))
            check(EGL14.eglSwapBuffers(display, target))
            report((i + 1) * 99 / count)
        }
        output.finish(count)
    } finally {
        Native.endVideo()
        muxer.release()
    }
}

internal data class SavedVideo(val uri: Uri, val size: VideoSize)

internal fun saveVideo(
    context: Context, w: Int, h: Int, settings: String, task: VideoTask, report: (Int) -> Unit,
): SavedVideo {
    val resolver = context.contentResolver
    val media = MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    val values = ContentValues().apply {
        put(MediaStore.Video.Media.DISPLAY_NAME, "Crosswave-${System.currentTimeMillis()}.mp4")
        put(MediaStore.Video.Media.MIME_TYPE, "video/mp4")
        put(MediaStore.Video.Media.RELATIVE_PATH, "${Environment.DIRECTORY_MOVIES}/Crosswave/")
        put(MediaStore.Video.Media.IS_PENDING, 1)
    }
    task.checkRunning()
    val uri = checkNotNull(resolver.insert(media, values))
    return task.completePending(
        write = {
            encoder(w, h, task).use { encoder ->
                checkNotNull(resolver.openFileDescriptor(uri, "rw")).use { file ->
                    encoder.write(file.fileDescriptor, context.store.resolve(PACK).path, settings, task, report)
                }
                SavedVideo(uri, encoder.size)
            }
        },
        publish = {
            val ready = ContentValues().apply { put(MediaStore.Video.Media.IS_PENDING, 0) }
            check(resolver.update(uri, ready, null, null) == 1)
        },
        discard = { resolver.delete(uri, null, null) },
    )
}
