package app.crosswave

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CancellationException

class VideoPlanTest {
    @Test fun dimensionsStayPortraitAndRoundEachSideDown() {
        val sizes = videoSizes(2772, 1272, 16, 8, 4096, 4096) { _, _, _ -> true }
        assertEquals(listOf(VideoSize(1264, 2768, 60), VideoSize(1264, 2768, 30)), sizes)
    }

    @Test fun fullResolutionAtThirtyBeatsDownscalingToSixty() {
        val sizes = videoSizes(1200, 2400, 2, 2, 4096, 4096) { w, h, fps ->
            fps == 30 || w <= 1080 && h <= 2160
        }
        assertEquals(VideoSize(1200, 2400, 30), sizes.first())
        assertEquals(VideoSize(1080, 2160, 60), sizes.last())
    }

    @Test fun honoursHeightAndWidthLimitsAndRejectsUnsupportedRates() {
        val sizes = videoSizes(1080, 2400, 4, 8, 720, 2000) { _, _, fps -> fps == 30 }
        assertEquals(listOf(VideoSize(720, 1600, 30)), sizes)
        assertTrue(videoSizes(1080, 2400, 2, 2, 4096, 4096) { _, _, _ -> false }.isEmpty())
    }

    @Test fun cancellingAnExportCannotAlsoPublishIt() {
        val cancelled = VideoTask()
        assertTrue(cancelled.cancel())
        assertThrows(CancellationException::class.java) { cancelled.checkRunning() }
        var removed = 0
        for (task in listOf(cancelled, VideoTask())) {
            assertThrows(CancellationException::class.java) {
                task.completePending({ task.cancel() }, { fail("published a cancellation") }, { removed++ })
            }
        }
        assertEquals(2, removed)
    }

    @Test fun writeOrPublicationFailureDiscardsTheRow() {
        var removed = 0
        for (failEarly in listOf(true, false)) {
            assertThrows(IllegalStateException::class.java) {
                VideoTask().completePending({ check(!failEarly) }, { error("failed to publish") }, { removed++ })
            }
        }
        assertEquals(2, removed)
    }

    @Test fun completedRecordingIsKeptEvenIfCancelArrivesDuringPublication() {
        val task = VideoTask()
        val result = task.completePending({ 360 }, { assertFalse(task.cancel()) }, { fail("removed a saved loop") })
        assertEquals(360, result)
    }
}
