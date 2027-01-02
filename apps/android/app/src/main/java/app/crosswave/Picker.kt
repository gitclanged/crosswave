package app.crosswave

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

private val saver = listSaver<Hsv, Float>({ listOf(it.hue, it.saturation, it.value) }, { Hsv(it[0], it[1], it[2]) })
private val rainbow = List(7) { paint(Hsv(it / 6f, 1f, 1f).rgb) }

internal fun paint(rgb: Int) = Color(0xff000000.toInt() or rgb)

/**
 * Takes the place of the settings and leaves the preview free, because that is where one sees what a colour does. Everything
 * counts at once, so there is nothing to confirm and nothing to lose. [tints] are the settings that change the colour after it
 * has been picked. [covered] is how much of the lower end the floating preview may hide.
 */
@Composable
internal fun Picker(
    field: Control, tints: List<Control>, covered: Dp, change: (String) -> Unit, untint: () -> Unit, close: () -> Unit,
) {
    val before = rememberSaveable { field.value }
    var colour by rememberSaveable(stateSaver = saver) { mutableStateOf(Hsv(0f, 0f, 0f).at(parseColour(field.value) ?: 0)) }
    var typed by rememberSaveable { mutableStateOf(field.value) }
    val focus = LocalFocusManager.current
    fun pick(next: Hsv) {
        colour = next
        typed = code(next.rgb)
        change(typed)
    }
    fun set(text: String) = parseColour(text)?.let { pick(colour.at(it)) }
    BackHandler(onBack = close)
    Surface(Modifier.fillMaxSize(), RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp), tonalElevation = 3.dp) {
        BoxWithConstraints {
            // What is left beside everything else. On a low screen the whole sheet scrolls.
            val room = (maxHeight - 272.dp - covered).coerceIn(120.dp, 360.dp)
            Column(Modifier.verticalScroll(rememberScrollState()).padding(20.dp, 12.dp, 20.dp, 12.dp + covered),
                verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(field.label, Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
                    Button(close) { Text("Done") }
                }
                if (tints.isNotEmpty()) {
                    val names = tints.joinToString(", ") { it.label }
                    Text("The background looks different from the color you pick, because of: $names.",
                        style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
                    TextButton(untint) { Text("Set to normal") }
                }
                Spectrum(colour, Modifier.fillMaxWidth().height(room), ::pick)
                Slider(colour.value, { pick(colour.copy(value = it)) }, Modifier.semantics {
                    contentDescription = "Brightness"
                    stateDescription = "${(colour.value * 100).roundToInt()} percent"
                })
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Box(Modifier.size(56.dp).clip(RoundedCornerShape(12.dp)).background(paint(colour.rgb))
                        .semantics { contentDescription = spoken(colour.rgb) })
                    OutlinedTextField(typed, { text ->
                        typed = text.take(9)
                        parseColour(typed)?.let {
                            colour = colour.at(it)
                            change(code(it))
                        }
                    }, Modifier.weight(1f), label = { Text("Hex color code") }, singleLine = true,
                        isError = parseColour(typed) == null,
                        keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false,
                            keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions { focus.clearFocus() })
                }
                Row {
                    TextButton({ set(before) }, enabled = field.value != before) { Text("Undo") }
                    TextButton({ set(field.initial) }, enabled = field.value != field.initial) { Text("Reset to default") }
                }
            }
        }
    }
}

/** The hue runs across and the saturation down, as on the desktop. */
@Composable
private fun Spectrum(colour: Hsv, modifier: Modifier, pick: (Hsv) -> Unit) {
    val now by rememberUpdatedState(colour)
    val tell by rememberUpdatedState(pick)
    fun move(hue: Float, saturation: Float) {
        // On black, no choice in the field would have any effect.
        tell(Hsv(hue.coerceIn(0f, 1f), saturation.coerceIn(0f, 1f), if (now.value == 0f) 1f else now.value))
    }
    fun step(name: String, hue: Float, saturation: Float) = CustomAccessibilityAction(name) {
        move((now.hue + hue).mod(1f), now.saturation + saturation)
        true
    }
    Canvas(modifier.clip(RoundedCornerShape(12.dp)).pointerInput(Unit) {
        fun follow(at: Offset) = move(at.x / size.width, 1 - at.y / size.height)
        awaitEachGesture {
            val down = awaitFirstDown()
            // The sheet must not scroll with it.
            down.consume()
            follow(down.position)
            drag(down.id) {
                it.consume()
                follow(it.position)
            }
        }
    }.semantics {
        contentDescription = "Hue and saturation"
        stateDescription = "Hue ${(colour.hue * 360).roundToInt()} degrees, saturation ${(colour.saturation * 100).roundToInt()} percent"
        customActions = listOf(step("Next hue", 1 / 24f, 0f), step("Previous hue", -1 / 24f, 0f),
            step("More saturation", 0f, 0.1f), step("Less saturation", 0f, -0.1f))
    }) {
        drawRect(Brush.horizontalGradient(rainbow))
        drawRect(Brush.verticalGradient(listOf(Color.White.copy(alpha = 0f), Color.White)))
        val mark = Offset(colour.hue * size.width, (1 - colour.saturation) * size.height)
        // Two rings, so that one of them shows on every colour.
        drawCircle(Color.Black, 12.dp.toPx(), mark, style = Stroke(1.5.dp.toPx()))
        drawCircle(Color.White, 10.5.dp.toPx(), mark, style = Stroke(2.5.dp.toPx()))
    }
}
