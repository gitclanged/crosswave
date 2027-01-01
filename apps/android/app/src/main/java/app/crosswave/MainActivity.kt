package app.crosswave

import android.Manifest.permission.RECORD_AUDIO
import android.app.WallpaperManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.activity.viewModels
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import kotlin.math.roundToInt

class MainActivity : ComponentActivity() {
    private val setup by viewModels<Setup>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            val dark = isSystemInDarkTheme()
            val scheme = when {
                Build.VERSION.SDK_INT >= 31 && dark -> dynamicDarkColorScheme(this)
                Build.VERSION.SDK_INT >= 31 -> dynamicLightColorScheme(this)
                dark -> darkColorScheme(primary = Color(0xff9bdcff))
                else -> lightColorScheme(primary = Color(0xff185582))
            }
            val picker = rememberLauncherForActivityResult(OpenDocument()) { it?.let(setup::choose) }
            var refused by rememberSaveable { mutableStateOf(false) }
            val permission = rememberLauncherForActivityResult(RequestPermission()) { allowed ->
                if (allowed) setup.react() else refused = true
            }
            MaterialTheme(colorScheme = scheme) {
                Surface(Modifier.fillMaxSize()) {
                    Column(Modifier.safeDrawingPadding().fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
                        Home(setup, choose = { picker.launch(arrayOf("*/*")) }, react = {
                            if (checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED) setup.react()
                            else permission.launch(RECORD_AUDIO)
                        }, open = ::open)
                    }
                    if (refused) Refused(close = { refused = false }, open = { open(appInfo(packageName)) })
                }
            }
        }
    }

    private fun open(intent: Intent) {
        try {
            startActivity(intent)
        } catch (_: android.content.ActivityNotFoundException) {
            setup.problem = "No app can open this screen on your device."
        } catch (_: SecurityException) {
            setup.problem = "Open Settings on your phone to change this option."
        }
    }
}

private fun appInfo(name: String) =
    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", name, null))

@Composable
private fun Refused(close: () -> Unit, open: () -> Unit) {
    AlertDialog(onDismissRequest = close, title = { Text("Crosswave can’t follow the music") }, text = {
        Text("Android only lets apps follow the phone’s sound with the microphone permission. Crosswave never uses the " +
            "microphone. To change your mind, open App info > Permissions. Everything else works without it.")
    }, confirmButton = { TextButton(onClick = { close(); open() }) { Text("Open app info") } },
        dismissButton = { TextButton(close) { Text("Not now") } })
}

@Composable
private fun Home(setup: Setup, choose: () -> Unit, react: () -> Unit, open: (Intent) -> Unit) {
    val model = setup.controls
    val progress = setup.progress
    val problem = setup.problem
    val context = LocalContext.current
    val view = LocalView.current
    val phoneTips = remember { showPhoneTips(Build.MANUFACTURER) }
    if (progress != null || !setup.ready || model == null) {
        Column(
            Modifier.widthIn(max = 480.dp).fillMaxSize().verticalScroll(rememberScrollState()).padding(28.dp),
            verticalArrangement = Arrangement.spacedBy(18.dp, Alignment.CenterVertically),
        ) {
            Image(painterResource(R.drawable.wave), null,
                Modifier.size(82.dp).clip(RoundedCornerShape(24.dp)).background(Color(SKY)))
            Text("Crosswave", style = MaterialTheme.typography.displaySmall)
            if (progress != null) {
                Text(when {
                    setup.video != null -> "Saving a five-second video loop… $progress%"
                    progress == 0 -> "Reading the update file…"
                    progress <= 78 -> "Checking the PS3 update…"
                    else -> "Preparing the wave…"
                })
                if (progress == 0) LinearProgressIndicator(Modifier.fillMaxWidth())
                else LinearProgressIndicator({ progress / 100f }, Modifier.fillMaxWidth())
                OutlinedButton(onClick = setup::cancel) { Text("Cancel") }
            } else if (model != null) {
                Text("Download PS3UPDAT.PUP from the PS3 system software page on playstation.com. " +
                    "Choose your copy below so Crosswave can prepare the wave privately on this phone.")
                OutlinedButton(onClick = {
                    open(Intent(Intent.ACTION_VIEW, Uri.parse("https://www.playstation.com/en-us/support/hardware/ps3/system-software/")))
                }) { Text("Open PlayStation page") }
                Button(onClick = choose) { Text("Choose file") }
            } else if (problem == null) CircularProgressIndicator()
            if (problem != null) Problem(problem)
            if (phoneTips && progress == null) PhoneTips(open)
        }
        return
    }

    var page by rememberSaveable { mutableIntStateOf(0) }
    val group = model.groups.getOrElse(page) { model.groups.first() }
    val height = LocalConfiguration.current.screenHeightDp
    Column(Modifier.widthIn(max = 680.dp).fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            Text("Crosswave", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
            Button(onClick = {
                open(Intent(WallpaperManager.ACTION_CHANGE_LIVE_WALLPAPER).putExtra(
                    WallpaperManager.EXTRA_LIVE_WALLPAPER_COMPONENT, ComponentName(context, WaveService::class.java)
                ))
            }) { Text("Set as wallpaper") }
        }
        Preview(model.text, Modifier.fillMaxWidth().height((height / 5).coerceIn(64, 240).dp))
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            Text("5-second silent loop", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
            TextButton(onClick = {
                val mode = view.display?.mode
                if (mode != null) setup.record(mode.physicalWidth, mode.physicalHeight)
                else setup.problem = "Couldn’t read the display size. Try again."
            }) { Text("Save as video") }
        }
        ScrollableTabRow(selectedTabIndex = model.groups.indexOf(group), edgePadding = 4.dp) {
            model.groups.forEachIndexed { i, name ->
                Tab(name == group, onClick = { page = i }, text = { Text(name) })
            }
        }
        key(group) {
            LazyColumn(contentPadding = PaddingValues(horizontal = 20.dp, vertical = 12.dp)) {
                if (problem != null) item { Problem(problem) }
                items(model.page(group), key = { it.key }) { field ->
                    Editor(field) { value ->
                        when {
                            field.key == MUSIC && value == "true" -> react()
                            // Brings back what was set up there before one of the user's presets was chosen.
                            field.key == MODE && value == MANUAL && setup.library != null -> setup.preset(Presets.OWN)
                            else -> setup.apply(model.edit(field.key, value))
                        }
                    }
                    if (field.key == MUSIC && field.value == "true") SoundNotice(react)
                    if (field.key == MODE) PresetTools(setup, model)
                    HorizontalDivider()
                }
                item {
                    Column(Modifier.padding(vertical = 8.dp)) {
                        TextButton(onClick = { setup.apply(model.reset(group)) }) { Text("Reset page") }
                        TextButton(onClick = { setup.apply(model.reset(null)) }) { Text("Reset everything") }
                        TextButton(onClick = choose) { Text("Choose another update file") }
                        if (phoneTips) PhoneTips(open)
                    }
                }
            }
        }
    }
    setup.saved?.let { (uri, size) ->
        val dismiss = { setup.saved = null }
        AlertDialog(onDismissRequest = dismiss, title = { Text("Video saved") }, text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Your five-second loop is in Movies/Crosswave. It’s a recording and won’t change with the clock or music.")
                Text("${size.width} × ${size.height} · ${size.fps} fps")
                Text("Open it and look in the menu for a way to set it as wallpaper.")
                Text(if (phoneTips) "Or open Settings and look for Flux Themes, under Home screen, Lock screen & style or " +
                    "Wallpapers & style. Choose a theme and replace its picture with your video."
                else "Or look for videos in your phone’s wallpaper settings. Not every phone offers them.")
            }
        }, confirmButton = { TextButton(onClick = {
            dismiss()
            open(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "video/mp4").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        }) { Text("Open video") } },
            dismissButton = { TextButton(dismiss) { Text("Done") } })
    }
}

private const val MODE = "music_mode"
private const val MANUAL = "manual"

/** Says what the preview hears, because nothing else tells a missing permission from a quiet song. */
@Composable
private fun SoundNotice(allow: () -> Unit) {
    val status by Ears.status.collectAsState()
    val context = LocalContext.current
    val saving = status == Hearing.Status.OFF && context.getSystemService(PowerManager::class.java).isPowerSaveMode
    val text = when (status) {
        Hearing.Status.OFF -> if (saving) "Battery saver is on, so the wave stays calm." else return
        Hearing.Status.FORBIDDEN -> "Android no longer gives Crosswave the microphone permission that this needs."
        Hearing.Status.QUIET -> "Play some music and watch the preview."
        Hearing.Status.HEARS -> "The preview follows the sound."
        Hearing.Status.SILENT -> "Something is playing, but no sound arrives. Turn up the volume or try another app or other headphones."
        Hearing.Status.TAKEN -> "Another app, such as an equaliser, uses Android’s sound analyser now. Crosswave goes on when it’s free."
        Hearing.Status.BROKEN -> "This phone doesn’t give Crosswave its sound right now. Crosswave keeps trying."
    }
    Column(Modifier.padding(bottom = 14.dp)) {
        Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
        if (status == Hearing.Status.FORBIDDEN) TextButton(allow) { Text("Allow") }
    }
}

private enum class Question { SAVE, RENAME, DELETE }

/** What can be done with the chosen look, as on the desktop. */
@Composable
private fun PresetTools(setup: Setup, model: Controls) {
    val library = setup.library
    if (library == null) {
        Text("Your presets can’t be read, so they stay as they are.", Modifier.padding(bottom = 14.dp),
            color = MaterialTheme.colorScheme.error)
        return
    }
    val presets = remember(library, model.text) { setup.presets() } ?: return
    val current = presets.current
    var expanded by rememberSaveable { mutableStateOf(false) }
    var question by rememberSaveable { mutableStateOf<Question?>(null) }
    Column(Modifier.padding(bottom = 14.dp)) {
        if (presets.names.isNotEmpty()) Box {
            OutlinedButton({ expanded = true }) { Text(current.ifEmpty { "Your presets" }) }
            DropdownMenu(expanded, { expanded = false }) {
                presets.names.forEach { name ->
                    DropdownMenuItem(text = { Text(name) }, onClick = { setup.preset(Presets.CHOOSE, name); expanded = false })
                }
            }
        }
        if (presets.builtIn) {
            TextButton(onClick = { setup.preset(Presets.ADOPT) }) { Text("Change this preset") }
            Text("Copies it to your own settings, in place of what you had there.",
                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else if (current.isNotEmpty()) Row {
            TextButton(onClick = { question = Question.RENAME }) { Text("Rename") }
            TextButton(onClick = { question = Question.DELETE }) { Text("Delete") }
        } else if (model[MODE] == MANUAL) {
            TextButton(onClick = { question = Question.SAVE }) { Text("Save as a preset") }
        }
    }
    val close = { question = null }
    when (question) {
        null -> Unit
        Question.DELETE -> AlertDialog(onDismissRequest = close, title = { Text("Delete “$current”?") }, text = {
            Text("The wallpaper keeps its look, but the preset leaves the list. You cannot undo this.")
        }, confirmButton = { TextButton(onClick = { setup.preset(Presets.DELETE, current); close() }) { Text("Delete") } },
            dismissButton = { TextButton(close) { Text("Cancel") } })
        Question.SAVE -> Name("Save as a preset", "", presets, close) { setup.preset(Presets.SAVE, it) }
        Question.RENAME -> Name("Rename the preset", current, presets, close) { setup.preset(Presets.RENAME, current, it) }
    }
}

/** Asks for a name. [old] is empty for a new preset. */
@Composable
private fun Name(title: String, old: String, presets: Presets, close: () -> Unit, done: (String) -> Unit) {
    var name by rememberSaveable { mutableStateOf(old) }
    val taken = presets.taken(name) && !old.equals(name.trim(), ignoreCase = true)
    AlertDialog(onDismissRequest = close, title = { Text(title) }, text = {
        OutlinedTextField(name, { name = it.take(Presets.LONGEST_NAME) }, label = { Text("Name") }, singleLine = true,
            supportingText = {
                if (taken) Text(if (old.isEmpty()) "This replaces your preset with the same name."
                else "Another of your presets has this name.")
            })
    }, confirmButton = {
        TextButton(onClick = { done(name); close() }, enabled = name.isNotBlank() && (old.isEmpty() || !taken)) {
            Text(if (old.isEmpty()) { if (taken) "Replace" else "Save" } else "Rename")
        }
    }, dismissButton = { TextButton(close) { Text("Cancel") } })
}

@Composable
private fun PhoneTips(open: (Intent) -> Unit) {
    val context = LocalContext.current
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp)) {
            Text("Tips for this phone", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(12.dp))
            Text("For the lock screen and always-on display, save a video and choose it for a Flux theme. Use the live " +
                "wallpaper for the home screen. A lock screen theme covers a live wallpaper.")
            Spacer(Modifier.height(12.dp))
            Text("If the wave stops, look under Battery usage for Unrestricted or Allow background activity. This can use more battery.")
            TextButton(onClick = {
                open(appInfo(context.packageName))
            }) { Text("Open app info") }
            Text("If Crosswave doesn’t return after a restart, look for Auto-launch in Apps and allow Crosswave.")
            TextButton(onClick = { open(Intent(Settings.ACTION_APPLICATION_SETTINGS)) }) { Text("Open app settings") }
            Text("If the lock screen changes back, search Settings for Lock Screen Magazine and turn it off if available.")
            TextButton(onClick = { open(Intent(Settings.ACTION_SETTINGS)) }) { Text("Open settings") }
        }
    }
}

@Composable
private fun Problem(message: String) {
    Text(message, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = MaterialTheme.colorScheme.error)
}

@Composable
private fun Preview(text: String, modifier: Modifier) {
    val context = LocalContext.current
    val player = remember(context) { Player(context, true) }
    DisposableEffect(player) { onDispose { player.close() } }
    LaunchedEffect(text) { player.edit(text) }
    AndroidView(modifier = modifier.semantics { contentDescription = "Live wallpaper preview" }, factory = {
        SurfaceView(it).apply {
            holder.setFormat(android.graphics.PixelFormat.RGBA_8888)
            holder.addCallback(object : SurfaceHolder.Callback {
                override fun surfaceCreated(holder: SurfaceHolder) = Unit
                override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = player.show(holder)
                override fun surfaceDestroyed(holder: SurfaceHolder) = player.hide(wait = true)
            })
        }
    })
}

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

private fun Modifier.sliderActions(label: String, value: String, initial: String, reset: () -> Unit) = semantics {
    contentDescription = label
    stateDescription = value
    customActions = listOf(CustomAccessibilityAction("Reset to $initial") { reset(); true })
}

@Composable
private fun Editor(field: Control, change: (String) -> Unit) {
    val label = field.label
    val value = field.value
    var expanded by rememberSaveable { mutableStateOf(false) }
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
            if (field.kind == "slider") {
                SliderValue(label, value, field.initial) { change(field.initial) }
            }
        }
        when (field.kind) {
            "slider" -> {
                val (low, high) = field.args.map(String::toFloat)
                Slider(value.toFloat(), { change(field.snap(it)) },
                    Modifier.sliderActions(label, value, field.initial) { change(field.initial) },
                    // Material draws a dot for each step, and some settings have a thousand. The value snaps without them.
                    valueRange = low..high)
            }
            "choice" -> {
                val options = field.args.chunked(2)
                Box {
                    OutlinedButton({ expanded = true }, Modifier.semantics { contentDescription = label }) {
                        Text(options.first { it[0] == value }[1])
                    }
                    DropdownMenu(expanded, { expanded = false }) {
                        options.forEach { (id, name) ->
                            DropdownMenuItem(text = { Text(name) }, onClick = { change(id); expanded = false })
                        }
                    }
                }
            }
            "colour" -> {
                OutlinedButton({ expanded = true }, Modifier.semantics { contentDescription = label }) {
                    Box(Modifier.size(24.dp).background(Color(android.graphics.Color.parseColor(value))))
                    Spacer(Modifier.width(12.dp))
                    Text(value)
                }
                if (expanded) Picker(label, value, field.initial, change) { expanded = false }
            }
        }
    }
}

@Composable
private fun Picker(label: String, value: String, initial: String, change: (String) -> Unit, close: () -> Unit) {
    val before = rememberSaveable { value }
    val cancel = { change(before); close() }
    AlertDialog(onDismissRequest = cancel, title = { Text(label) }, text = {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Box(Modifier.fillMaxWidth().height(48.dp).background(Color(android.graphics.Color.parseColor(value))))
            Text(value)
            listOf("Red", "Green", "Blue").forEachIndexed { i, name ->
                val start = 1 + 2 * i
                val component = value.substring(start, start + 2).toInt(16)
                val original = initial.substring(start, start + 2)
                val default = original.toInt(16).toString()
                val reset = { change(value.replaceRange(start, start + 2, original)) }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(name, Modifier.weight(1f))
                    SliderValue(name, component.toString(), default, reset)
                }
                Slider(component.toFloat(), {
                    change(value.replaceRange(start, start + 2, it.roundToInt().toString(16).padStart(2, '0')))
                }, Modifier.sliderActions(name, component.toString(), default, reset), valueRange = 0f..255f)
            }
        }
    }, confirmButton = { TextButton(close) { Text("Done") } },
        dismissButton = { TextButton(cancel) { Text("Cancel") } })
}
