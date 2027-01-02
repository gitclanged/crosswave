# Crosswave for Android

> **A preview.** It runs on one OnePlus phone. Other phones have not been tried, and most of the list under
> [Checks](#checks) is still to do.

Crosswave needs Android 10 or later on a 64-bit Arm phone, a live wallpaper picker and OpenGL ES 3.0. Each person supplies
their own update file. The APK contains no firmware or extracted artwork.

## Install

1. On the phone, download `crosswave-<version>-android.apk` from the [latest release](../../../releases/latest).
2. Open the file. Android asks whether your browser or file manager may install apps, and may warn that it does not
   know this one. [SECURITY.md](../SECURITY.md#releases) says how to check the download.
3. Open Crosswave and go on with [Set the wallpaper](#set-the-wallpaper).

Google is introducing a rule that apps must come from developers who have registered with their identity. It began in
Brazil, Indonesia, Singapore and Thailand in September 2026, and other countries follow. Crosswave is not registered.
Where the rule applies, a phone only installs it after the longer way that Android offers for such apps, or through
`adb install`.

In many countries, Google Play Protect also blocks apps from a browser, messenger or file manager if they can ask for
notification access. Crosswave can, because Android offers album art in no other way. It never reads notifications. If your
phone blocks the file, try `adb install` from a PC.

An update installs over the earlier version and keeps your settings. That only works between apps that are signed with
the same key: uninstall a copy that you have built yourself before you install one from a release, and the other way
around. Uninstalling removes your settings, your presets and the imported wave data.

## Build

From a checkout with Rust, JDK 21, the Android SDK (platform 35 and Build Tools 35.0.0) and an Android NDK, run

```powershell
$env:JAVA_HOME = "C:\path\to\jdk-21"
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
cargo xtask android
adb install -r dist\crosswave-<version>-android.apk
```

Use an installed NDK under `ANDROID_HOME/ndk`, or set `ANDROID_NDK_HOME` to its root. The Rust target
`aarch64-linux-android` is required. An installed `x86_64-linux-android` target adds an emulator build to the same APK.
The build uses the NDK Clang driver at API 29 with 16 KB ELF segment alignment. Gradle packages the libraries uncompressed.
Use `zipalign -c -P 16 4 dist/crosswave-<version>-android.apk` and check the LOAD segments of each library with the NDK's
`llvm-readelf -lW` before distributing it.

The command stages the libraries under `apps/android/app/src/main/jniLibs`, runs the Gradle 8.11.1 wrapper with
`--offline --no-daemon :app:packageRelease` and copies the signed APK. Have the wrapper distribution, dependencies
in `apps/android/gradle/libs.versions.toml` and Cargo dependencies cached first. Release builds shrink code and
resources. Packaging alone does not run lint.

For distribution, set `CROSSWAVE_KEYSTORE` to the full path of an existing keystore and supply
`CROSSWAVE_STORE_PASSWORD`, `CROSSWAVE_KEY_ALIAS` and `CROSSWAVE_KEY_PASSWORD` through the environment.
Keep all four out of the repository. With any missing, Gradle warns and uses the existing Android debug key for local
testing. Keep using the same signing key for updates. Everybody can read the name in the certificate of an app, so do not
put your own there unless you want it to be public.

## Set the wallpaper

1. Open Crosswave. Tap **Open PlayStation page** to visit the
   [PS3 system software page](https://www.playstation.com/en-us/support/hardware/ps3/system-software/) in your browser.
   Save the update as `PS3UPDAT.PUP`. A copy you already have works too.
2. Tap **Choose file** and select the update. You can rotate the phone or cancel while Crosswave checks it.
   If a cloud provider cannot supply the file, save a local copy in Downloads and choose that copy.
3. Tap **Set as wallpaper**. Choose where to use it in the system preview. The available choices depend on your phone.
4. Open Crosswave again to adjust the picture. Changes appear in the preview and on the wallpaper. The preview has the
   proportions of your screen, so the wave has the same size and place in both. On an upright phone it floats over the
   settings: drag or flick it out of the way, and it goes to the nearer side. On wide screens it stands beside them. On a
   phone the picture stays upright when you turn the phone, as the home screen does. Tap it to see it on the whole screen.
   Double-tap a slider's number to restore its default, or choose **Reset to** and the default from the slider's TalkBack
   actions. **Reset this page** also resets controls hidden by the current mode. **Reset all settings** keeps your
   presets and the imported wave data.

A color that you pick counts at once and stays, however you leave the picker. **Undo** brings back the one from before.
While the picker is open, the preview leaves the music out and shows the night for a color of the night. The two colors of
the night are only listed while **Time of day** follows the clock, because they never show otherwise. If **Hue shift**,
**Color cycle**, **Saturation** or **Background brightness** change what you pick, the picker says so.

The app has no Internet or broad file permission. It reads the selected descriptor in a background job held by the
settings screen's ViewModel. Rust checks the update and reads the required archive through the same streaming reader
used on Windows. A seekable file stays in place. A pipe needs a temporary copy in the private cache. Crosswave unlinks
the temporary file as soon as it opens it, checks the available space with a 20 MiB reserve and stops at 512 MiB.
The temporary copy disappears when the descriptor closes, including on process death.

Rust reloads the generated pack and constructs a GLSL scene before syncing a temporary file and renaming it over
`wave.cwpack`. A canceled or failed import leaves the last working pack intact. The pack, `settings.ini` and
`presets.ini` live in the app's private no-backup directory. Clearing app storage or uninstalling removes them. Keep
your own update file for later use. Do not share the pack.

One writer in the app stores the settings and the presets in the order of their changes, each through a temporary file of
its own. If a file is there but cannot be read, the app says so and changes nothing until you decide.

That directory is in Android's device-protected storage, and the wallpaper service is marked as able to run before the
first unlock after a restart. Otherwise Android shows a still picture of its own until then. Nothing in the directory is
personal. The settings screen, the import and the update file wait for the unlock as usual.

## Follow the music

1. Open **Music** in Crosswave and turn on **React to music**.
2. Android asks for the microphone permission. Allow it. Android has no smaller permission for apps that follow the
   phone's own sound. Crosswave never opens the microphone, keeps about a third of a second of sound in memory and
   saves none of it. It has no Internet permission.
3. Play something. The line below the switch says what the preview hears.

*Auto* picks looks that suit the song. The presets keep one look each. With **My own settings**, every part can be
changed, and **Save as a preset** keeps the result under a name. Without the permission everything else works as before,
and the wave stays calm.

What to expect:

- The wave follows whatever the phone plays as media or as a game. It rests during calls, also during calls in apps.
- The phone's volume hardly matters. Only at zero there is nothing to follow.
- Some players can send their music to the headphones past Android's mixer, as hi-res, direct or offloaded playback. Then
  the wave may hear nothing. Changing the player's output or quality setting can help.
- Only one app at a time can use this part of Android. While an equalizer or another visualizer has it, the wave rests.
  Crosswave waits and does not take it back.
- Music that plays on another device, such as a speaker with Spotify Connect or Cast, never passes through the phone.
- In battery saver the wave stays calm, even if it goes on moving.

### Colors from album art

Under **Colors come from**, choose **The music**, **Album art** or **My own colors**. The last one keeps what you have
set under **Colors**, whatever plays.

Android shares album art only with apps that have notification access, so Crosswave asks for it when you choose
**Album art**. Crosswave has an empty service for it, because Android offers the access to nothing smaller. The manifest
asks Android not to start that service and not to give it any notification, and the app never reads one. If you deny
access or the song has no album art, the music sets the colors.

Android 13 and newer do not let apps from an APK file have this access at first. Try the switch once, open **App info**, tap
the three dots and choose **Allow restricted settings**. Then try again.

With the access, `Covers.kt` also knows when a player is paused. Otherwise a paused player that keeps its output open looks
like a quiet passage, and the wave keeps the colors of the song for a while. Crosswave reads album art only when the player
reports a change while the wave is visible. It scales the image down to 64 pixels for `crosswave-core/src/cover.rs` and
then discards it. Crosswave cannot use album art if the player only gives a web address.

### How it listens

Crosswave attaches Android's [`Visualizer`](https://developer.android.com/reference/android/media/audiofx/Visualizer) to
session 0, the sum of everything that plays. It gives up to 1024 samples at a time, in one channel and 8 bits. Android's
own callback delivers them at most 20 times a second, which leaves gaps of more than half the sound. Crosswave asks for
them about every 12 ms instead. Each snapshot then shares a part with the one before. Both parts are equal to the last
bit, so `crosswave-android/src/sound.rs` can join them into sound without gaps for the analyzer that the desktop uses.

A simulation with three songs and 24 made pieces compared the beats with those from the full stereo sound (1 is equal):

| What the analyzer gets | Agreement of beats | False beats per minute |
|---|---|---|
| One channel in full quality | 0.99 | 7 |
| **Joined snapshots** | **0.95** | **6** |
| Joined snapshots, each stretched to full scale by Android | 0.80 | 18 |
| 20 snapshots a second, as sound | 0.47 | 45 |
| 60 snapshots a second, as spectra | 0.45 | 33 |

Crosswave therefore reads the samples as they are played and undoes the volume itself. Below about -42 dB, 8 bits are
too few, and it switches to Android's stretched samples. All of this is a model on a PC. A phone's driver can differ.

The other ways were worse. Capturing playback with `MediaProjection` asks for consent every time, shows a permanent
notification, and players can refuse it. The microphone hears the room and lights the privacy indicator. Access to media
sessions tells only what plays, not how it sounds.

Some Bluetooth headphones change their own volume. Android then reports another volume, although the samples stay as they
were. Undoing it would make the sound far too loud or too quiet, so for a few seconds after each change of the volume
Crosswave forgets what it took for the loudest sound and learns it again.

One listener serves all engines of a process. It exists while a picture that wants music is visible, and opens the
Visualizer only while an app plays. It sleeps without any polling the rest of the time. When the last picture hides,
the Visualizer is released at once. The permission is checked each time, so it can be taken away at any moment.

## OnePlus and ColorOS 17

For a wave that follows the time of day, use **Set as wallpaper**. Android decides which screens the picker offers.
On Android 14 and newer, Crosswave reads whether an engine serves home, lock or both, and follows changes to that
assignment. It also supports separate displays. All engines use the same saved settings.

A good combination is a saved video for the lock screen and the always-on display, and the live wallpaper for the home
screen. A Flux theme on the lock screen covers a live wallpaper there. Only the live wallpaper follows the clock and the
music.

The phone controls its clock, always-on display and unlock animation. An ordinary wallpaper app cannot install
itself as a ColorOS theme or take over those transitions through the Android wallpaper APIs. Ambient wallpaper
requires a system signature permission. Crosswave leaves it off. The app uses public Android settings screens
and never changes phone policy itself.

On OnePlus, OPPO and realme phones, **Tips for this phone** opens the closest public settings pages. Names and
availability can vary with the software version and region. Try these only if needed.

- If the wallpaper stops, open **App info** and look for unrestricted battery use or permission to run in the
  background. Allowing this can cost battery life.
- If it does not return after restarting, look for **Auto-launch** in Apps.
- If the lock screen keeps changing back, search Settings for **Lock Screen Magazine** and turn it off if present.

### Save a video for the theme picker

At the end of any settings page, tap **Save a 5-second video of this look** to record a silent five-second MP4 loop with
the current settings. You can rotate the phone or cancel while it saves. The finished video appears in
**Movies/Crosswave**. Like other videos in Movies, it is visible to gallery apps and can remain after uninstalling
Crosswave. No update file or asset pack is exported.

When it is saved, **Open video** shows it in your gallery, which may offer to set it as wallpaper. The other way is in
the phone's settings. Guides for OxygenOS 16 describe **Settings > Home screen, Lock screen & style > All Flux
Themes**, then a theme, its wallpaper button and **Choose from album**. Other versions call the page **Wallpapers &
style**. ColorOS controls how it plays and which clock, always-on display or transition options are available. The
recording repeats the colors at export time. It cannot follow the clock, music or later edits. The picker and its
behavior need checking on a phone with that version.

The encoder receives the shared scene directly through an off-screen EGL surface. Crosswave asks Android's H.264
and HEVC encoders for the largest supported portrait size within the current display mode, rounded down for block
alignment. At that size it prefers 60 fps and falls back to 30 fps. The live wallpaper's frame cap, battery pause
and optional opening animation do not affect the recording.

The loop lasts exactly 5 seconds. The guides recommend cutting videos to 5 or 6 seconds, and a loop that the picker cuts
loses its seam. An empty last sample tells Android's muxer how long the final frame stays, as its
[documentation](https://developer.android.com/reference/android/media/MediaMuxer) describes.

The loop contains 300 or 150 frames. Each frame advances the simulation by one or two 60 Hz steps regardless of how
long encoding takes. A second copy of the scene starts five seconds ahead. Over the first 1.5 seconds, a full-screen
GPU pass fades from that copy to the main scene in the finished picture's color space. The next step after the
final frame then matches the start. Crosswave releases the extra scene and texture after the overlap. MediaStore
keeps the file pending until the muxer has finished and all frames are accounted for. Cancellation or an error
discards the pending entry. No storage permission is needed.

## Picture and battery

A separate wallpaper process lets Android reclaim the settings UI and Compose while the wallpaper runs. Each visible
engine and the settings preview have their own render thread and EGL context. The shared scene drives the same passes
and shaders as Wallpaper Engine. Half-float render targets retain the full glow range. Drivers without renderable
half floats use 8-bit targets, which can clip bright effects. Before import, the system preview shows a quiet gradient
and a setup hint.

By default, landscape uses the desktop camera. In portrait the wave and sparkles fit a square as wide as the display.
This shows the central 9/16 of the original width. To give them more room, open **Wave** and raise **Fill tall screens**
just below **Size**. Try 0.5 for a wider sweep or 1 to see nearly the whole length of the wave. The wave stays
horizontal and keeps moving as you turn or unfold the phone. The effect fades away as the screen approaches 16:9.
**Size** zooms the result and **Vertical position** moves the wave relative to the whole screen.

For slow loops that leave room for the clock, try **Fill tall screens** and **Twist** at 1. The wave turns along
its length, folding to a bright edge and opening out again. Lower **Twist** for gentler folds or raise it for
tighter turns. At 0 you get the original wave. **Speed** controls how fast the loops move.

The phone clock drives the calendar and lighting. Android gets the background's colors at the top and at the bottom, for the
colors of its own menus. Crosswave calculates them from the settings and the month, so nothing has to wait for the graphics
chip. It tells Android only about changes that one can see, and never about those of the music. The system decides how to use
them.

- While music moves the wave, the wallpaper asks for the highest refresh rate at the current resolution on Android 11 and
  newer. Otherwise **Save power without music** asks for 60. If the system keeps a higher rate, Crosswave leaves out as many
  refreshes as it can without going below 60. This is on by default. The same holds in battery saver, also while music
  plays. Motion always uses the shared 60 Hz simulation and interpolation.
- With **Limit the frame rate**, each image stays for a whole number of refreshes, so that the steps are even. A limit and a
  lower **Resolution** save power. The wave target takes two bytes per pixel at normal
  resolution. Doubling resolution costs four times as much memory for that target.
- **Pause in battery saver** is off by default. Turn it on to hold one frame while battery saver is active.
- If the system sends sleep and wake commands, Crosswave stops early on sleep and prepares a frame for the next
  screen on wake or unlock. Visibility changes work independently of these optional hints. When Android requests
  a surface redraw, the engine waits for a frame to be submitted before returning, even before it becomes visible.
  A one-off image on a hidden surface starts no ongoing animation.
- A hidden engine removes its frame callbacks and power listener, releases the window and screen-sized texture, and
  retains the scene and compiled programs for a quick return. After a change in the app, it draws one new image, because
  Android shows the last one first on the way back. No wake locks or background polling are needed.
- After a longer time in hiding, the picture starts with the present time of day and without what music left behind. If
  music still plays, it keeps its colors.
- While music plays, the wave needs more graphics time, most of all with extra ribbons and a strong afterglow. If that
  makes the phone warm, use fewer **Extra ribbons**, **Limit the frame rate** or a lower **Resolution**. The listener
  wakes about 80 times a second while something plays and the wave is visible. Without music, nothing of this runs.

## Checks

Run `cargo xtask check`. For a real-data check, set `CROSSWAVE_PUP` and `CROSSWAVE_PACK` to private files outside
the checkout. Tests consume the files in memory. From `apps/android`, run

```powershell
.\gradlew.bat --offline assembleDebug assembleRelease testDebugUnitTest lintDebug
```

Gradle alone can compile the Kotlin UI and run JVM tests without the NDK. Such an APK cannot render or import.
Use the xtask build for device testing.

On a phone, test the system preview before import, file and pipe providers, cancellation, rotation, replacement after
a bad download, color changes, TalkBack and simultaneous preview, home and lock engines. Drag, flick and tap the
floating preview and come back from the large one, with the color picker and the keyboard open too. Change a color in the app, leave
with the back gesture, and look for the old color on the way to the home screen. Compare landscape at the
same month and hour with the desktop picture. Test folded and unfolded, power saver, sleep, wake and EGL recovery.
Check frame timing at the panel's highest rate and with a cap. With Android's display of the refresh rate, check that it goes
down without music and up with it, and that scrolling on the home screen stays smooth. Use a system trace and
`adb shell dumpsys meminfo app.crosswave:wallpaper` to check for hidden work and retained GPU memory.

For the music, check these with the line below the switch in view:

- Refuse the permission, allow it later in App info, and take it away while the home screen is visible.
- Play from two players through the speaker, Bluetooth and USB headphones, at high, low and zero volume. Note whether
  sound arrives, and the delay with Bluetooth. Try the player's hi-res and offload settings.
- Look for a microphone indicator. Android's published sources show none for this, but a phone maker can change that.
- Pause, change songs, take a call, also within three seconds after a song, and start an equalizer before and after
  Crosswave.
- Turn the volume of Bluetooth headphones down and up again during a song. The wave must be as lively as before within a few
  seconds.
- Grant, deny and revoke access to album art while the home screen is visible. Try songs with and without album art, two
  players, and a paused one. `adb shell dumpsys notification` must list the service as enabled, but not as bound.
- Turn the screen off while music plays. `adb shell dumpsys media.audio_flinger` must then list no Visualizer of Crosswave.
- Record a system trace at the highest refresh rate with *Supernova* and without music, and compare the frame times.

Restart the phone with a screen lock. The wave must be there before the first unlock and still be set afterward.
If Android shows its own picture instead, check `adb shell dumpsys wallpaper` and the log for a crash.

On a OnePlus phone, check home and lock assignments separately and together. Watch for a blank frame during a cold
unlock, quick wake, unlock without a lock screen and repeated sleep. Check the three settings shortcuts. Test a
video in the gallery and in the theme picker, including portrait orientation, color, frame count, duration and
several repeats across the seam. Cancel early and near the end and check that no partial item remains. Test a full
volume and an encoder limited to 30 fps. SDK compilation alone cannot confirm these behaviors.
