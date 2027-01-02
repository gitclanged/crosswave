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
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.activity.viewModels
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay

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
                    Home(setup, choose = { picker.launch(arrayOf("*/*")) }, react = {
                        if (checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED) setup.react()
                        else permission.launch(RECORD_AUDIO)
                    }, open = ::open)
                    if (refused) Refused(close = { refused = false }, open = { open(appInfo(packageName)) })
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        setup.resume()
    }

    /** Beside another app, such as Android's settings, this one goes on all the time and never resumes. */
    override fun onTopResumedActivityChanged(isTopResumedActivity: Boolean) {
        if (isTopResumedActivity) setup.resume()
    }

    private fun open(intent: Intent) {
        setup.problem = null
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

private fun website(address: String) = Intent(Intent.ACTION_VIEW, Uri.parse(address))

@Composable
private fun Ask(title: String, text: String, yes: String, no: String, close: () -> Unit, done: () -> Unit) {
    AlertDialog(onDismissRequest = close, title = { Text(title) }, text = { Text(text) },
        confirmButton = { TextButton({ close(); done() }) { Text(yes) } }, dismissButton = { TextButton(close) { Text(no) } })
}

@Composable
private fun Refused(close: () -> Unit, open: () -> Unit) = Ask("Crosswave can’t follow the music",
    "Android only lets apps follow the phone’s sound with the microphone permission. Crosswave never uses the " +
        "microphone. To change your mind, open App info > Permissions. Everything else works without it.",
    "Open app info", "Not now", close, open)

@Composable
private fun Home(setup: Setup, choose: () -> Unit, react: () -> Unit, open: (Intent) -> Unit) {
    val model = setup.controls
    val phoneTips = remember { showPhoneTips(Build.MANUFACTURER) }
    if (setup.ready && model != null) Studio(setup, model, phoneTips, choose, react, open)
    else Column(
        Modifier.safeDrawingPadding().fillMaxSize().wrapContentWidth().widthIn(max = 480.dp)
            .verticalScroll(rememberScrollState()).padding(28.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp, Alignment.CenterVertically),
    ) {
        Image(painterResource(R.drawable.wave), null,
            Modifier.size(82.dp).clip(RoundedCornerShape(24.dp)).background(Color(SKY)))
        Text("Crosswave", style = MaterialTheme.typography.displaySmall)
        if (model != null) {
            Text("Download PS3UPDAT.PUP from the PS3 system software page on playstation.com. " +
                "Choose your copy below so Crosswave can prepare the wave privately on this phone.")
            OutlinedButton(onClick = {
                open(website("https://www.playstation.com/en-us/support/hardware/ps3/system-software/"))
            }) { Text("Open PlayStation page") }
            Button(onClick = choose) { Text("Choose file") }
        } else if (setup.problem == null) CircularProgressIndicator()
        setup.problem?.let { Problem(it) }
        if (setup.unreadable) {
            Button(setup::load) { Text("Try again") }
            TextButton(setup::startAfresh) { Text("Use the default settings") }
        }
        if (phoneTips) PhoneTips(open)
    }
    setup.progress?.let { Progress(it, setup.video != null, setup::cancel) }
    setup.saved?.let { Saved(it, phoneTips, open) { setup.saved = null } }
}

/** Lies above the page, which so keeps its place. */
@Composable
private fun Progress(percent: Int, video: Boolean, cancel: () -> Unit) {
    AlertDialog(onDismissRequest = {}, title = {
        Text(if (video) "Saving your video" else "Preparing the wave")
    }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(when {
                video -> "$percent%"
                percent == 0 -> "Reading the update file…"
                percent <= 78 -> "Checking the PS3 update…"
                else -> "Almost ready…"
            })
            if (percent == 0) LinearProgressIndicator(Modifier.fillMaxWidth())
            else LinearProgressIndicator({ percent / 100f }, Modifier.fillMaxWidth())
        }
    }, confirmButton = { TextButton(cancel) { Text("Cancel") } })
}

@Composable
private fun Saved(video: SavedVideo, phoneTips: Boolean, open: (Intent) -> Unit, close: () -> Unit) {
    val (uri, size) = video
    AlertDialog(onDismissRequest = close, title = { Text("Video saved") }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("Your five-second loop is in Movies/Crosswave. It’s a recording and won’t change with your settings, the " +
                "clock or music.")
            Text("${size.width} × ${size.height} · ${size.fps} fps")
            Text("Open it and look in the menu for a way to set it as wallpaper.")
            Text(if (phoneTips) "Or open Settings and look for Flux Themes, under Home screen, Lock screen & style or " +
                "Wallpapers & style. Choose a theme and replace its picture with your video."
            else "Or look for videos in your phone’s wallpaper settings. Not every phone offers them.")
        }
    }, confirmButton = { TextButton(onClick = {
        close()
        open(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "video/mp4").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
    }) { Text("Open video") } }, dismissButton = { TextButton(close) { Text("Done") } })
}

/** The preview and everything that changes it. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Studio(
    setup: Setup, model: Controls, phoneTips: Boolean, choose: () -> Unit, react: () -> Unit, open: (Intent) -> Unit,
) {
    var page by rememberSaveable { mutableIntStateOf(0) }
    var picked by rememberSaveable { mutableStateOf<String?>(null) }
    var whole by rememberSaveable { mutableStateOf(false) }
    val spot = rememberSaveable(stateSaver = spotSaver) { mutableStateOf(Spot(1f, 1f)) }
    val context = LocalContext.current
    val view = LocalView.current
    val window = LocalConfiguration.current
    val wide = window.screenWidthDp >= 600
    // The wave's size and place depend on the proportions, so the preview has those of the wallpaper. The home screen of a
    // phone stays upright when somebody turns the phone. That of a tablet turns too.
    val shape = remember(window) {
        val size = android.graphics.Point()
        val mode = view.display?.mode
        if (window.smallestScreenWidthDp < 600 && mode != null) size.set(mode.physicalWidth, mode.physicalHeight)
        else {
            @Suppress("DEPRECATION") view.display?.getRealSize(size)
        }
        if (size.y > 0) size.x / size.y.toFloat() else 0.5f
    }
    // Saving a video needs the graphics memory. An update file changes what there is to draw.
    val player = if (setup.progress != null) null else rememberPlayer(model.preview(picked))
    val small = @Composable { aside: CustomAccessibilityAction? ->
        if (player != null && !whole) Preview(player, "Show the preview on the whole screen", aside) { whole = true }
    }
    val picture = @Composable { modifier: Modifier -> Box(modifier) { small(null) } }
    // On an upright phone the preview floats over the settings. The end of a page can be scrolled out from under it.
    val mini = miniature(shape, window.screenWidthDp, window.screenHeightDp)
    val covered = if (wide) 0.dp else mini.height + MARGIN * 2
    val trouble = player?.trouble?.collectAsState()?.value
    val title = @Composable { modifier: Modifier ->
        Text("Crosswave", modifier, style = MaterialTheme.typography.titleLarge)
    }
    val wear = @Composable {
        Button(onClick = {
            open(Intent(WallpaperManager.ACTION_CHANGE_LIVE_WALLPAPER).putExtra(
                WallpaperManager.EXTRA_LIVE_WALLPAPER_COMPONENT, ComponentName(context, WaveService::class.java)
            ))
        }) { Text("Set as wallpaper") }
    }
    val unworn = @Composable {
        if (!setup.worn) Text("Your phone shows another wallpaper now. Changes only appear in this preview.",
            style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
    }
    val record = {
        val mode = view.display?.mode
        if (mode != null) setup.record(mode.physicalWidth, mode.physicalHeight)
        else setup.problem = "Couldn’t read the display size. Try again."
    }
    val beside = @Composable { modifier: Modifier ->
        Row(modifier, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            picture(Modifier.widthIn(max = 200.dp).aspectRatio(shape, matchHeightConstraintsFirst = true))
            Column(Modifier.weight(1f).fillMaxHeight().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)) {
                title(Modifier)
                wear()
                unworn()
            }
        }
    }
    val settings = @Composable { modifier: Modifier ->
        Column(modifier) {
            listOfNotNull(setup.problem, trouble).forEach { Problem(it, Modifier.padding(horizontal = 20.dp, vertical = 8.dp)) }
            val group = model.groups.getOrElse(page) { model.groups.first() }
            val list = key(group) { rememberLazyListState() }
            val field = model.fields.find { it.key == picked }
            if (field != null) key(field.key) {
                val tints = model.tints(field.key)
                Picker(field, tints, covered, { setup.edit(field.key, it) }, { setup.change { it.reset(tints) } }) { picked = null }
            } else {
                ScrollableTabRow(selectedTabIndex = model.groups.indexOf(group), edgePadding = 4.dp) {
                    model.groups.forEachIndexed { i, name ->
                        Tab(name == group, onClick = { page = i }, text = { Text(name) })
                    }
                }
                LazyColumn(state = list, contentPadding = PaddingValues(20.dp, 12.dp, 20.dp, 12.dp + covered)) {
                    if (model.picksColours(group) && model.musicColours) item { MusicColours { setup.edit(SOURCE, OWN) } }
                    items(model.page(group), key = { it.key }) { Setting(setup, model, it, react, open) { picked = it.key } }
                    item { PageEnd(setup, model, group, phoneTips, choose, record, open) }
                }
            }
        }
    }
    Box(Modifier.fillMaxSize()) {
        // What lies under the large preview must not be read out.
        val page = Modifier.safeDrawingPadding().fillMaxSize().then(if (whole) Modifier.clearAndSetSemantics {} else Modifier)
        if (wide) Row(page) {
            val part = Modifier.weight(2f).fillMaxHeight().padding(16.dp)
            // A phone on its side has no height left for a picture between the title and the buttons.
            if (window.screenHeightDp < 480) beside(part)
            else Column(part, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                title(Modifier)
                picture(Modifier.weight(1f, fill = false).aspectRatio(shape))
                wear()
                unworn()
            }
            settings(Modifier.weight(3f).fillMaxHeight())
        } else {
            Column(page) {
                // However large the text is, more than half of the height stays for the settings.
                Column(Modifier.heightIn(max = (window.screenHeightDp * 0.4f).dp).verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 8.dp), Arrangement.spacedBy(4.dp)) {
                    FlowRow(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                        title(Modifier.align(Alignment.CenterVertically))
                        wear()
                    }
                    unworn()
                }
                settings(Modifier.weight(1f).fillMaxWidth())
            }
            if (player != null && !whole) Floating(spot, mini, Modifier.safeDrawingPadding()) { small(it) }
        }
        if (whole && player != null) {
            BackHandler { whole = false }
            Preview(player, "Close the large preview", null) { whole = false }
        }
    }
}

/** One thread and one picture, whichever view shows it. */
@Composable
private fun rememberPlayer(text: String): Player {
    val context = LocalContext.current
    val player = remember { Player(context, hint = false, inApp = true) }
    DisposableEffect(player) { onDispose { player.close() } }
    LaunchedEffect(text) { player.edit(text) }
    return player
}

@Composable
private fun Preview(player: Player, action: String, aside: CustomAccessibilityAction?, tap: () -> Unit) {
    Box {
        AndroidView(modifier = Modifier.fillMaxSize(), factory = {
            SurfaceView(it).apply {
                holder.setFormat(android.graphics.PixelFormat.RGBA_8888)
                // Compose can give it its size too late for Android to see it in the same frame. Without another one there
                // would be no picture until something else on the screen moves.
                addOnLayoutChangeListener { view, _, _, _, _, _, _, _, _ -> view.postInvalidateOnAnimation() }
                holder.addCallback(object : SurfaceHolder.Callback {
                    override fun surfaceCreated(holder: SurfaceHolder) = Unit
                    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = player.show(holder)
                    override fun surfaceDestroyed(holder: SurfaceHolder) = player.hide(holder)
                })
            }
        })
        Box(Modifier.matchParentSize().clickable(onClickLabel = action, onClick = tap)
            .semantics {
                contentDescription = "Live wallpaper preview"
                customActions = listOfNotNull(aside)
            })
    }
}

@Composable
private fun Setting(setup: Setup, model: Controls, field: Control, react: () -> Unit, open: (Intent) -> Unit, pick: () -> Unit) {
    var asks by rememberSaveable { mutableStateOf(false) }
    Editor(field, { value ->
        when {
            field.key == MUSIC && value == "true" -> react()
            // Brings back what was set up there before one of the user's presets was chosen.
            field.key == MODE && setup.library != null ->
                if (value == MANUAL) setup.preset(Presets.OWN) else setup.preset(Presets.LEAVE, value)
            else -> {
                setup.edit(field.key, value)
                if (field.key == SOURCE && value == COVERS && !setup.covers) asks = true
            }
        }
    }, pick)
    when (field.key) {
        MUSIC -> if (field.value == "true") SoundNotice(react)
        MODE -> PresetTools(setup, model)
        SOURCE -> if (field.value == COVERS && !setup.covers) CoverNotice(open) { asks = true }
    }
    HorizontalDivider()
    if (asks) Ask("Colors from album art", "Android shares album art only with apps that have notification access. " +
        "Crosswave uses this access to get album art for the current song. It never reads your notifications and cannot use the Internet.",
        "Open settings", "Not now", { asks = false }) { open(coverSettings(setup.access)) }
}

/** The screen for this app, or on older versions the list of all apps. */
private fun coverSettings(name: ComponentName) = if (Build.VERSION.SDK_INT < 30) Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)
    else Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
        .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, name.flattenToString())

@Composable
private fun CoverNotice(open: (Intent) -> Unit, give: () -> Unit) {
    val context = LocalContext.current
    Column(Modifier.padding(bottom = 14.dp)) {
        Text("Crosswave can’t access album art yet, so the music sets the colors.",
            style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
        TextButton(give) { Text("Give access") }
        // Android distrusts apps that did not come from a shop.
        if (Build.VERSION.SDK_INT >= 33) {
            Text("Is the switch grayed out? Try it once, then open App info, tap the three dots and choose Allow restricted " +
                "settings. Then try again.", style = MaterialTheme.typography.bodyMedium)
            TextButton({ open(appInfo(context.packageName)) }) { Text("Open app info") }
        }
    }
}

@Composable
private fun MusicColours(keep: () -> Unit) {
    Column {
        Text("While music plays, it changes the colors of the wallpaper.",
            style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
        TextButton(keep) { Text("Always keep my own colors") }
    }
}

@Composable
private fun PageEnd(
    setup: Setup, model: Controls, group: String, phoneTips: Boolean, choose: () -> Unit, record: () -> Unit,
    open: (Intent) -> Unit,
) {
    val context = LocalContext.current
    var resets by rememberSaveable { mutableStateOf<String?>(null) }
    val version = remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName }
    Column(Modifier.padding(vertical = 8.dp)) {
        Text("Double-tap a number to set it back.", style = MaterialTheme.typography.bodyMedium)
        TextButton(onClick = { resets = group }) { Text("Reset this page") }
        TextButton(onClick = { resets = "" }) { Text("Reset all settings") }
        TextButton(onClick = choose) { Text("Choose another update file") }
        TextButton(onClick = record) { Text("Save a 5-second video of this look") }
        if (phoneTips) PhoneTips(open)
        Spacer(Modifier.height(16.dp))
        Text("Crosswave $version", style = MaterialTheme.typography.titleMedium)
        Text("The PS3 menu background, made from your own PS3 update file. Free software under the MIT License. " +
            "Not affiliated with Sony.", style = MaterialTheme.typography.bodyMedium)
        TextButton({ open(website("https://github.com/gitclanged/crosswave")) }) { Text("Source and licenses") }
    }
    val close = { resets = null }
    when (resets) {
        null -> Unit
        "" -> Ask("Reset all settings?", "Everything goes back to the original look. Only your saved presets stay. You cannot " +
            "undo this.", "Reset", "Cancel", close) { setup.change { it.reset(null) } }
        else -> Ask("Reset ${group.lowercase()}?", "All settings on this page go back to the original look." +
            if (model.fields.any { it.group == group && it.key == MODE }) " Your saved presets stay." else "",
            "Reset", "Cancel", close) { setup.change { it.reset(group) } }
    }
}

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
        Hearing.Status.TAKEN -> "Another app, such as an equalizer, uses Android’s sound analyzer now. Crosswave goes on when it’s free."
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
    val known by produceState<Presets?>(null, library, model.text) {
        // A finger on a slider changes the text all the time.
        if (value != null) delay(150)
        value = setup.presets()
    }
    val presets = known ?: return
    val current = presets.current
    var question by rememberSaveable { mutableStateOf<Question?>(null) }
    Column(Modifier.padding(bottom = 14.dp)) {
        if (presets.names.isNotEmpty()) Choice("Your presets", current.ifEmpty { "Your presets" }, current,
            presets.names.map { it to it }) { setup.preset(Presets.CHOOSE, it) }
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
        Question.DELETE -> Ask("Delete “$current”?", "The wallpaper keeps its look, but the preset leaves the list. You cannot " +
            "undo this.", "Delete", "Cancel", close) { setup.preset(Presets.DELETE, current) }
        Question.SAVE -> Name("Save as a preset", "", presets, close) { setup.preset(Presets.SAVE, it) }
        Question.RENAME -> Name("Rename the preset", current, presets, close) { setup.preset(Presets.RENAME, current, it) }
    }
}

/** Asks for a name. [old] is empty for a new preset. */
@Composable
private fun Name(title: String, old: String, presets: Presets, close: () -> Unit, done: (String) -> Unit) {
    var typed by rememberSaveable { mutableStateOf(old) }
    val name = remember(typed) { Native.clean(typed).orEmpty() }
    val taken = presets.taken(name) && !Presets.same(old, name)
    AlertDialog(onDismissRequest = close, title = { Text(title) }, text = {
        OutlinedTextField(typed, { typed = Presets.shorten(it) }, label = { Text("Name") }, singleLine = true,
            supportingText = {
                if (taken) Text(if (old.isEmpty()) "This replaces your preset with the same name."
                else "Another of your presets has this name.")
            })
    }, confirmButton = {
        TextButton(onClick = { done(name); close() }, enabled = name.isNotEmpty() && (old.isEmpty() || !taken)) {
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
            Tip("How do I get it on the lock screen and the always-on display?", "Save a video and choose it for a Flux theme. " +
                "Use the live wallpaper for the home screen. A lock screen theme covers a live wallpaper, and its video keeps " +
                "the colors that it was saved with. After a change, save a new one.")
            Tip("Does the wave stop?", "Look under Battery usage for Unrestricted or Allow background activity. This can use " +
                "more battery.", "Open app info") { open(appInfo(context.packageName)) }
            Tip("Is it gone after a restart?", "Look for Auto-launch in Apps and allow Crosswave.", "Open app settings") {
                open(Intent(Settings.ACTION_APPLICATION_SETTINGS))
            }
            Tip("Does the lock screen change back?", "Search Settings for Lock Screen Magazine and turn it off if available.",
                "Open settings") { open(Intent(Settings.ACTION_SETTINGS)) }
        }
    }
}

@Composable
private fun Tip(question: String, answer: String, button: String = "", open: () -> Unit = {}) {
    Spacer(Modifier.height(12.dp))
    Text(question, style = MaterialTheme.typography.titleSmall)
    Text(answer, style = MaterialTheme.typography.bodyMedium)
    if (button.isNotEmpty()) TextButton(open) { Text(button) }
}

@Composable
private fun Problem(message: String, modifier: Modifier = Modifier) {
    Text(message, modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = MaterialTheme.colorScheme.error)
}
