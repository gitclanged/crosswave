package app.crosswave

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.draggable2D
import androidx.compose.foundation.gestures.rememberDraggable2DState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

/** How long a thrown window goes on, in seconds, if nothing stops it. */
private const val GLIDE = 0.15f
internal val MARGIN = 12.dp
internal val CORNER = 20.dp

/** A place in the room that a window leaves free, each way from 0 to 1. So it stays where it is when the room changes. */
internal data class Spot(val x: Float, val y: Float) {
    /** After a finger moved it by [dx] and [dy]. All lengths are in pixels, and [width] and [height] are the free room. */
    fun moved(dx: Float, dy: Float, width: Float, height: Float) = Spot(share(x, dx, width), share(y, dy, height))

    /** Where it comes to rest when let go at this speed, in pixels per second: always at one of the sides. */
    fun thrown(vx: Float, vy: Float, width: Float, height: Float) =
        moved(vx * GLIDE, vy * GLIDE, width, height).let { Spot(if (it.x < 0.5f) 0f else 1f, it.y) }

    private fun share(at: Float, by: Float, room: Float) = if (room > 0f) (at + by / room).coerceIn(0f, 1f) else at
}

internal val spotSaver = listSaver<Spot, Float>({ listOf(it.x, it.y) }, { Spot(it[0], it[1]) })

/** The size of a small picture of the screen. [shape] is its width divided by its height, and the other two are in dp. */
internal fun miniature(shape: Float, width: Int, height: Int): DpSize {
    val tall = minOf(width * 0.36f / shape, height * 0.42f)
    return DpSize((tall * shape).dp, tall.dp)
}

/**
 * A small window over the page, like a video that goes on in a corner. Only the window itself takes touches. The content gets
 * the way to move it without a drag.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun Floating(
    place: MutableState<Spot>, size: DpSize, modifier: Modifier, content: @Composable (CustomAccessibilityAction) -> Unit,
) {
    var spot by place
    var held by remember { mutableStateOf(false) }
    val way = if (held) snap<Float>() else spring(stiffness = Spring.StiffnessMediumLow)
    val x by animateFloatAsState(spot.x, way, label = "x")
    val y by animateFloatAsState(spot.y, way, label = "y")
    val gliding by remember { derivedStateOf { !held && (x != spot.x || y != spot.y) } }
    val aside = CustomAccessibilityAction("Move to the other side") {
        spot = spot.copy(x = 1f - spot.x)
        true
    }
    // Fingers know no reading direction, so left is left here.
    BoxWithConstraints(modifier.fillMaxSize().padding(MARGIN), AbsoluteAlignment.TopLeft) {
        // Above a keyboard there may be less room than the window takes. Then its lower end goes behind the keyboard, because
        // another size would mean another surface.
        val (width, height) = with(LocalDensity.current) {
            (maxWidth - size.width).toPx().coerceAtLeast(0f) to (maxHeight - size.height).toPx().coerceAtLeast(0f)
        }
        val corner = RoundedCornerShape(CORNER)
        Box(Modifier.absoluteOffset { IntOffset((x * width).roundToInt(), (y * height).roundToInt()) }
            .wrapContentSize(AbsoluteAlignment.TopLeft, unbounded = true).size(size).shadow(8.dp, corner).clip(corner)
            // Seen until the first image is there.
            .background(MaterialTheme.colorScheme.surfaceContainerHighest)
            .border(1.dp, MaterialTheme.colorScheme.outlineVariant, corner)
            // At the edge of the screen, Android would take a drag for the back gesture.
            .systemGestureExclusion()
            .draggable2D(rememberDraggable2DState { spot = spot.moved(it.x, it.y, width, height) },
                // A finger can catch it on its way.
                startDragImmediately = gliding,
                onDragStarted = {
                    spot = Spot(x, y)
                    held = true
                },
                onDragStopped = {
                    held = false
                    spot = spot.thrown(it.x, it.y, width, height)
                })) { content(aside) }
    }
}
