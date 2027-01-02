package app.crosswave

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp

@Composable
private fun SliderValue(label: String, value: String, initial: String, restore: () -> Unit) {
    // Keep the latest model while a double tap spans a recomposition.
    val reset by rememberUpdatedState(restore)
    Box(Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)
        .pointerInput(label) { detectTapGestures(onDoubleTap = { reset() }) }
        .semantics { onClick("Reset $label to $initial") { reset(); true } },
        contentAlignment = Alignment.CenterEnd) {
        Text(value, style = MaterialTheme.typography.titleMedium)
    }
}

/** A button that opens a list. Each entry is what [choose] gets and what people read. */
@Composable
internal fun Choice(label: String, shown: String, current: String?, entries: List<Pair<String, String>>, choose: (String) -> Unit) {
    var expanded by rememberSaveable { mutableStateOf(false) }
    Box {
        OutlinedButton({ expanded = true }, Modifier.semantics {
            contentDescription = label
            stateDescription = shown
        }) { Text(shown) }
        DropdownMenu(expanded, { expanded = false }) {
            entries.forEach { (id, name) ->
                DropdownMenuItem(text = { Text(name) }, onClick = { choose(id); expanded = false },
                    modifier = Modifier.semantics { selected = id == current },
                    trailingIcon = { if (id == current) Text("✓", Modifier.clearAndSetSemantics {}) })
            }
        }
    }
}

@Composable
internal fun Editor(field: Control, change: (String) -> Unit, pick: () -> Unit) {
    val label = field.label
    val value = field.value
    val toggle = field.kind == "toggle"
    val control = if (toggle) Modifier.toggleable(value.toBoolean(), role = Role.Switch) { change(it.toString()) }
        else Modifier
    Column(control.padding(vertical = 14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(end = 8.dp)) {
                Text(label, style = MaterialTheme.typography.titleMedium)
                Text(field.help, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (toggle) Switch(value.toBoolean(), onCheckedChange = null)
            if (field.kind == "slider") SliderValue(label, value, field.initial) { change(field.initial) }
        }
        when (field.kind) {
            "slider" -> {
                val (low, high) = field.args.map(String::toFloat)
                Slider(value.toFloat(), { change(field.snap(it)) }, Modifier.semantics {
                    contentDescription = label
                    stateDescription = value
                    customActions = listOf(CustomAccessibilityAction("Reset to ${field.initial}") { change(field.initial); true })
                },
                    // Material draws a dot for each step, and some settings have a thousand. The value snaps without them.
                    valueRange = low..high)
            }
            "choice" -> {
                val entries = field.args.chunked(2) { it[0] to it[1] }
                Choice(label, entries.first { it.first == value }.second, value, entries, change)
            }
            "colour" -> {
                val rgb = parseColour(value) ?: 0
                OutlinedButton(pick, Modifier.semantics {
                    contentDescription = label
                    stateDescription = spoken(rgb)
                }) {
                    Box(Modifier.size(24.dp).clip(RoundedCornerShape(6.dp)).background(paint(rgb)))
                    Spacer(Modifier.width(12.dp))
                    Text(value)
                }
            }
        }
    }
}
