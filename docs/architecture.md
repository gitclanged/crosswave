# Architecture

Crosswave has one portable core and thin front ends: a native Windows program, a web page for Wallpaper Engine, an
Android live wallpaper and an iOS app.

```mermaid
flowchart TD
    PUP[PS3UPDAT.PUP, the user's file] --> firmware[crosswave-firmware]
    firmware --> assets[crosswave-assets<br>wave.cwpack]
    subgraph pc [On the user's PC, during setup]
        firmware
        assets
    end
    assets --> scene[crosswave-scene]
    rsx[crosswave-rsx<br>shader translator] --> scene
    core[crosswave-core<br>settings and simulation] --> scene
    scene -->|programs, textures, passes| app[apps/wallpaper<br>Direct3D 11]
    scene -->|the same, through crosswave-web| we[wallpaper-engine<br>WebGL 2]
    app -->|crosswave-export, with the user's look| we
    scene -->|the same| gles[crosswave-gles<br>OpenGL ES 3]
    gles -->|through crosswave-android| phone[apps/android]
    gles -->|through crosswave-ios| ios[apps/ios]
```

## Parts

| Path | Task | May depend on |
|---|---|---|
| `crates/crosswave-core` | Settings table, clock and color schedule, cloth, wave surface, sparkles, music analyzer | nothing |
| `crates/crosswave-firmware` | Opens a PUP and its formats. Treats every byte as hostile. | small crypto and zlib crates |
| `crates/crosswave-assets` | The asset pack: what the wallpaper needs from the firmware, in one file | `firmware` |
| `crates/crosswave-rsx` | Translates the console's shader microcode to HLSL or GLSL | nothing |
| `crates/crosswave-scene` | Turns pack and settings into programs, textures and a list of passes per image. Makes the pack from an update file (`import`) | the four above |
| `crates/crosswave-web` | The scene as WebAssembly with a plain C interface | `scene` |
| `crates/crosswave-export` | Puts the wallpaper into Wallpaper Engine: finds it, writes the folder, locks the pack. Carries the finished page in release builds | `core`, `assets` |
| `crates/crosswave-gles` | What the phone apps share: OpenGL ES renderer, import, playback, settings as text, video loop | `scene`, `assets` |
| `crates/crosswave-android` | The scene as a native library for Android: JNI, EGL, music, video export | `scene`, `gles` |
| `crates/crosswave-ios` | The scene as a static library for iOS with a plain C interface | `scene`, `gles` |
| `crates/crosswave-ui` | Windows 11 controls, menus and the color picker, drawn with Direct2D | nothing |
| `apps/wallpaper` | Direct3D 11 renderer, desktop window, tray icon, settings window | `scene`, `ui`, `export` |
| `apps/setup` | Two programs with one wizard: the installer and uninstaller with both builds of the wallpaper, and the installer for Wallpaper Engine | `assets`, `scene`, `ui`, `export` |
| `apps/android` | The Android app and wallpaper service in Kotlin | `crosswave-android` |
| `apps/ios` | The iOS app in SwiftUI: import and preview | `crosswave-ios` |
| `wallpaper-engine` | The page: WebGL 2 renderer and the link to Wallpaper Engine's settings | `web` |
| `xtask` | Build commands | everything |
| `tools/re` | Scripts that check our understanding against the user's own firmware | not part of the product |

`crosswave-core` makes no platform calls, so it compiles to WebAssembly and its tests run anywhere.

## One image

1. The front end calls `Scene::advance(seconds, local time)`. The cloth and the sparkles move in fixed steps of 1/60 s,
   however often images are drawn.
2. `Scene::frame(view)` returns data to upload and passes to draw for one display. The view holds the display's size, its
   settings and the number of its textures. The passes, in order:

   | Pass | Target | How often |
   |---|---|---|
   | background | 64 × 32, with music colors 256 × 128 | every 26 ms |
   | wave | upright picture, fewer rows with portrait fill, × resolution setting, two channels | every image |
   | glare, spread_x, spread_y, glow | up to 256 × 64 | every 26 ms |
   | picture: background + wave, tone curve, glow | screen | every image |
   | sparkles, sparkles_glare | screen | every image |

3. The front end replays the list. It has no knowledge of the wave, so all front ends show the same picture.

Displays with the same music settings share one simulation. Each has its own textures for the passes, except that
displays of the same size with equal picture and music settings share them, even at different frame rates.
Only the last two steps know about rotation: the picture pass reads the upright picture
at turned coordinates, and the sparkles are drawn in their turned places.

The console's own shaders for the background, the wave and the sparkles run inside small wrappers in
`crates/crosswave-scene/src/glue`. The wrappers, and our own shaders for the tone curve, the glare and the final picture,
are written once, in a subset that both shader languages accept. A build script leaves their comments out of the programs. The app keeps compiled shaders in `shaders.bin`, so only the first start
compiles them.

### Tall screens

The frame depends on the upright shape of the whole picture, before cropping it for individual displays.
`camera::Framing` leaves 16:9 and wider views alone. On narrower displays the slider recovers most of the missing
length, leaving the ends of the wave out of sight. Android also eases out of its square portrait crop. The simulation
keeps running when the shape changes.

Three weighted averages across the cloth give its slope and bow. The wave shader emphasizes these broad curves by
moving all the folds at a given horizontal position together, before tilt. The sound shapes get more vertical room
as the extra swing fades out. Sparkle centers follow the same curves, with separate scaling for the corners to keep
them round. The background uses the center of the month's picture, including for Android's color hints. The gradient
and music colors still cover the screen. The light and the music colors follow the new wave positions.

Twist turns each strand around a moving axis after the sound shapes the cloth. The vertex shader turns both tangents
with it, including the change of angle and height along the strand, so the same lighting picks out the edges. Each
extra ribbon has its own turn before it blends back into the wave. The clock counts the cloth's steps and the fraction
in between. Delayed displays keep that time with the control net. Sparkles start at the turned points and then fly
freely. As the loops open, they take over from the broad swing. The camera gives them more height on tall displays
while the background crop and Android's color hints stay the same.

To keep the cost of drawing the larger wave down, the wave texture retains its width and uses fewer rows in portrait.
At full fill it is square before the resolution setting. The final picture and the sparkles still use every screen pixel.

## Music

`crosswave_core::music::Analyser` turns sound, or Wallpaper Engine's spectrum, into five levels from 0 to 1: bass, middle,
treble, loudness and beat. A short queue and time-based smoothing let every image follow the sound, however the packets
arrive. Each image, a front end calls `Analyser::follow` and hands the result to `Scene::set_sound`.

**Loudness.** The levels compare the parts of the sound with each other, and then all of them are multiplied by how loud
the music is. That is measured against the middle between two references: the loudness of most music today, and a memory
of the loudest moment that fades within minutes. The first keeps a quiet song calm, and the second gets used to a player
whose own volume is low. Silence does not wear out the memory, whether it arrives as zeros or as nothing, and neither does
a pause in drawing: `Analyser::pause` only forgets the sound of the moment.

**Beats and riffs.** `music/onset.rs` measures nine narrow bands of the bass over the last 40 ms and compares each rise with what
was usual just before, so a loud passage does not hide its beats. Kicks count first. `music/accents.rs` looks for the
pulse of the middle and high notes and speaks only while there is no bass, for passages that keep their pace without a
drum. `Levels::beat_high` tells the two apart: what listens to the bass hears only kicks, and only a kick after a pause is a
drop. `music/riff.rs` follows each pluck and the pitch of the leading melody. Wallpaper Engine's bands go through the same code with
less detail.

**Shape.** `trace` makes the shape that the wave turns into. It works in steps of 1/60 s. Each step adds a line of 128
points to a sheet of 16 lines, which the scene uploads as a small texture. Its four channels are for the wave or the bass,
the sparkles, the middle and the high notes. The vertex shader lifts the cloth by it: the newest line lies along the front
edge and the older ones behind it.

- *Waveform*: bass, middle and high notes have a window of their own, so that all of them have folds of a visible size. A
  trigger like that of an oscilloscope finds the piece of sound that fits the last line best, so the shape glides instead
  of jumping. Wallpaper Engine gives no samples, only 128 bands. There the same shape is put together from a few tones.
- *Spectrum*: a Fourier transform of both speakers, or Wallpaper Engine's bands, spread over the whole wave whatever part
  of the music it shows. Each pitch is measured against its own loudest moments.
- *Three voices*: a waveform for each of three parts of the cloth, which move apart.
- At 0 the scene makes exactly the passes of the normal wave. In between it flattens the cloth's own folds and uses a
  finer mesh, but only as far as the sound moves the wave. Changes of shape melt into each other, and a change of what
  the wave or the sparkles listen to takes a second.

**Auto for what listens.** `cast` measures how much goes on in bass, middle and high notes over some seconds and weighs
that with what suits the wave, the sparkles and the light. It fills in the settings on *Auto* before anything reads them.
A part stays for eight seconds unless it falls silent or the wave takes it.

**Auto and presets.** A look in `looks` is a set of choices for the settings. Each preset in `built_in` is a look that
names every setting of the visualizer. For Auto, `director` has ten acts, which are looks with the moods that they suit.
The mood follows the density of beats, the high notes and the loudness. A new act starts on a beat, and its strengths
follow the mood. The result is a copy of the settings, so the rest of the program does not know who made the choice.

**Music colors.** With samples, `crosswave_core::harmony` places the chord on the circle of fifths. Neighboring chords
give neighboring hues. `crosswave_scene::colors` keeps the last clear chord and adds a slow drift, a third of a turn on
a drop and a little warmth or cold from the bass and treble. These also work with Wallpaper Engine's bands alone.
It keeps 24 hues an eighth of a second apart, counting whole turns so the spline can cross the end of the circle.

The monthly picture and the custom gradient each have a second shader for music. Both read the spline by the distance to
a part of the wave, or for *Bands* in the ripple direction. Before that they bend the picture like ink in water, and
*Swirl* twists it around the middle. Then five soft clouds push the ink away or draw it in, and turn its hue a little.
Two of them swell with the bass, two with the middle and one with the high notes, and each wanders faster the more it
hears. No step is strong enough to fold the picture, because a fold looks like a whirl with an edge. The console's 64 ×
32 pixels are too few for such shapes, so music colors have a texture of their own. `Colours::build` decides how much
of each there is. It compares the last second with the last eight: while a song builds up, the picture shows up to two
seconds of the spline, so that colors sweep across. At other times it shows half of that and the hue moves more slowly,
which leaves no visible edge. Another part of the wave takes over on a beat and over two seconds. The same place decides
how dark the picture gets. The darkness starts between the clouds and far from that part of the wave. They match the
lightness of the colors on screen and limit peaks that would add glare before undoing the tone curve. The glow and the
afterglow can then use the same background as usual. The wave and sparkles take a faint opposite tint. In silence the
history holds still while the mix fades away over the settling time. At zero the scene uses the original shaders and
uniforms. A player that says it is playing keeps the colors through a silence, as bright as the song usually was. That
ends after four times as long as there was music before, and after 90 seconds at the latest: the player may be muted.

**Players and album art.** On Windows, a visible display with music colors starts one shared reader. It runs in its
own WinRT apartment and listens for changes to the media sessions, playback and media properties. It prefers a playing
session, then the current one. It reports playback and reads the thumbnail only if a display uses album art.
It retries twice in case the image arrives late. WIC reads at most 8 MiB and scales images of up to
4096 pixels on each side to 64 × 64. Only the latest palette reaches the drawing thread. The reader closes when the last
display that needs it pauses or disappears. In debug builds, `CROSSWAVE_COVER_FILE` supplies a picture instead,
including for `--screenshot`.

Wallpaper Engine sends thumbnail and playback events to the page. A small canvas supplies the same RGBA pixels to
`crosswave_core::cover`. It weighs the center more than the edges, ignores transparent pixels and groups similar colors
in OKLab. Up to five colors share the chord circle, and each passes into the next over a wide stretch. This keeps
two-color album art from creating an edge across the screen. The background, wave, sparkles, afterglow and shimmer
sample that circle. The colors from the album art replace the user's own colors, because orange light on a cyan wave
would be gray. Hues as far apart as red and blue fade through neutral. A switch to new album art or back to music
colors takes 1.5 seconds, starting from the colors on screen even if another change is still under way.

**Show.** `crosswave_scene::show` holds what lasts longer than a sound: the afterglow's movement, the spin, extra ribbons,
the ripples that beats and the notes of a riff send along the wave, and what happens to the sparkles in the air. It notices when a song with
beats holds them back for some seconds, and answers the next one with more. An extra ribbon at the end of its life, or after
the music, bends into the wave: the vertex shader computes each point of the ribbon and of the wave and moves from one to
the other, with the start of the ribbon first. When their shapes agree, its light fades. If the music comes back before
that, it turns back. While music plays there are more passes:

| Pass | Target | How often |
|---|---|---|
| wave, once more for each extra ribbon | like the wave | every image |
| afterglow: the last one moved on, and the present wave | 960 × 540 or 540 × 960, two textures in turn | every 13 ms, because each pass blurs it a little |
| picture_afterglow instead of picture | screen | every image |

Sparkles that beats throw off are in a second pool with up to 2048 places, which only exists while it has any.

The vertex shader bends the wave, so the cloth in memory is not the one in the picture. While music moves the wave,
`births.rs` computes the same for the few points where sparkles begin, so that they come from the wave that one sees. They
still fly off as the cloth itself moves. Without music they begin as on the console.

With music, only the speed of the sparkles and the places where they begin change in the simulation. Everything else applies to what is
drawn. Some seconds after the music the scene makes the original passes again. Another 20 seconds later nothing is left of
the afterglow, and the native app frees its textures.

On Windows the sound comes from one WASAPI loopback on the default output. A short-lived thread opens it, because that
takes about 0.2 s. Windows tells the app when the default output changes, because asking for it stalls a whole image on
fast displays. Once per drawing round the drawing thread passes each packet to the analyzer of every visible show
that uses music. When the last such display is covered, hidden or disconnected, the app closes the device.

## The native app

One thread handles messages and drawing. It sleeps until the display can take another image, a setting changes or the
next check is due. The settings window, the icon's menu and the window for the update file run on their own threads and
only while they are open, so that dragging a window does not stop the wave. Their controls come from `crosswave-ui`,
see [decision 0008](adr/0008-own-controls-drawn-with-direct2d.md).

The app stops drawing while a window covers the desktop, the screen is off or the session is locked. Each display is
covered and paced separately, by a steady clock of its own. The clock counts the refreshes that have passed since the last
image (`pacing.rs`). When Windows leaves some out, the next image shows the wave where it belongs by then, instead of
falling behind and catching up. The fastest one sets the pace of the movement: the others may
move the shows on to their own moments, but not past its next image. Without music, displays with 240 Hz or more get only
as many images as the slow movement needs, see [decision 0009](adr/0009-fewer-images-without-music.md). Every display
gets one image even when it is covered at the start, so that no black desktop can appear later.

While a game is open, the app drops everything that it has on the graphics card, its windows and the sound, and only looks
every two seconds whether the game is still there. `gaming.rs` decides what a game is. It asks Windows
for the path of each program that has a window, and for Windows' own list of games. It never reads or changes the memory
of a game, which programs that guard against cheating would dislike.

`apps/wallpaper/src/shows.rs` groups displays by all their effective `music_` settings. Each group has one `Scene`
and, while listening, one `Analyser`. It simulates enough sparkles for the most demanding display in the group and
pauses when all its displays are covered. All active shows always advance together, by the same time.

When settings or displays change, unchanged groups keep their shows first. A display with new settings keeps its
previous show if free, so dragging a slider updates it in place. Splitting a group copies the running scene and
analyzer, keeping the wave in step. Joining an existing group releases the unused show. Direct3D shares programs,
fixed textures, samplers, grids and blend states. Each show uploads its own wave, sound trace and sparkles. The
afterglow belongs to a view and moves with its textures when displays change groups.

### One picture across displays

With the Windows option on, `display.rs` reads the panel dimensions in the connected device's EDID. The portable
`crosswave_core::desk` module fits the active rectangles in millimeters, accounting for rotation and different pixel
densities. It adds the saved corrections to each estimate. The bounding rectangle includes gaps. Hidden displays
leave the layout, while covered ones keep their places. See [decision 0011](adr/0011-one-picture-across-displays.md).

The scene sees the whole rectangle as one view per distinct delay. The shared wave texture takes at most the smallest
screen's pixel budget at normal resolution. The picture vertex shader maps each screen into the desk before undoing
rotation. The sparkle placement applies the inverse mapping. This crops every effect together without a desktop-sized
back buffer. The swap chains, waits and final draws still belong to individual monitors.

Only a non-zero delay allocates a `crosswave_scene::timing::Timeline`. After a step it keeps the control net, current
sparkle pools, fraction of a step, color transitions and music state. Pools are shared until the next write. The
renderer borrows the closest sample for a frame and restores the running state straight away. Switching moments
invalidates the net, sound trace and sparkle uploads together. Each delay has its own glow and afterglow textures.

`align.rs` keeps a draft on the controller thread. Temporary full-screen windows take the place of the desktop
children during alignment. Direct2D draws millimeter guides or a timed bar on each swap chain and reuses a bitmap of
the settings controls between edits. Done merges just the calibration by display id through the usual file writer.
Canceling, losing the device or changing the display layout drops the draft.

For headless checks, a debug Windows build accepts `CROSSWAVE_DESK` with `--screenshot`. Each display is
`widthxheight,left_mm,top_mm,ppi,delay_ms`. Separate displays with a semicolon. For example,
`1280x720,0,0,127,0;1280x720,256,0,127,0` puts two touching screens in a `--size 2560x720` composite. Each tile is
drawn at native size before readback. Choose a composite size with the desk's aspect ratio. With music, the last
second is also drawn to build up the afterglow. Set `CROSSWAVE_DESK_PROOF` to `guides` or `timing` for the overlay,
or `whole` to compare against the uninterrupted picture at the same intermediate resolution.

## The export to Wallpaper Engine

`cargo xtask dist` first builds the page: `index.html`, `crosswave.js` and the WebAssembly module, compressed into one
file. The environment variable `CROSSWAVE_PAGE` hands it to the build script of `crosswave-export`. On the user's PC,
an export writes five files into a folder of their own in Wallpaper Engine's `projects\myprojects`:

| File | Content |
|---|---|
| `index.html`, `crosswave.js` | The page. A mark in its head says that the folder is ours. |
| `data.js` | The module, the saved presets and the locked asset pack, as text, because a page from the drive cannot load other files |
| `project.json` | The settings for Wallpaper Engine's panel, with the present look as defaults |
| `preview.png` | The Crosswave icon on a gradient, drawn during the export |

`crosswave_assets::lock` encrypts the pack for the address of that folder. The page hands `location.href` to the module,
which brings it into the same form and opens the pack, or shows a text if it cannot. Windows and the browser write the
same folder in different ways, so the module and the exporter share the code for that. See
[decision 0012](adr/0012-personal-copies-for-wallpaper-engine.md) for what this is good for and what not.

A saved preset is the choice `saved:<name>` of `music_mode`. The module lays it over the settings of the panel and takes
it off again when another choice is made.

The app and setup take the same Windows mutex before looking for a project. They keep the parent directories open
while writing or removing files. A project with a Workshop ID or URL stays untouched even if its page has our mark.
If Crosswave cannot check the project file, it stops.

The first export to Wallpaper Engine writes all five files in a temporary folder and renames the whole folder in one
step. An update stages the files inside the project and keeps backups until every rename succeeds. It copies the old
page before replacing it in one step, so even an interrupted update leaves the mark that identifies the wallpaper.
Under the mutex, export and removal clean up the five files and their backups in staging folders left by interrupted
exports. Removal checks the folder shown at confirmation again under the mutex.

## Settings

`crates/crosswave-core/src/settings.rs` declares each setting once: key, type, default, range, text, and whether it
belongs to the app, to Wallpaper Engine or to both. The settings file, the settings window and Wallpaper Engine's
`project.json` all come from that table.

`displays.rs` keeps what differs on single displays. `PER_DISPLAY` includes the picture controls, every music setting
and the Windows alignment values. Calibration only appears in display sections. In the file, each such display has
a section `[Display <id>]` with its changes only. The id comes from the
connected monitor, so it stays the same after a restart.

## Files on the user's PC

| File | Content |
|---|---|
| `%LOCALAPPDATA%\Programs\Crosswave\` | `crosswave.exe`, `uninstall.exe`, `wave.cwpack`, if setup was used |
| `%LOCALAPPDATA%\Crosswave\wave.cwpack` | Wave data that the app made itself. It is used before the one of setup. |
| `%LOCALAPPDATA%\Crosswave\settings.ini` | Settings, with explanations. Changes apply within a second. |
| `%LOCALAPPDATA%\Crosswave\presets.ini` | The presets that the user has saved |
| `%LOCALAPPDATA%\Crosswave\shaders.bin` | Compiled shaders. Can be deleted. |
| `%LOCALAPPDATA%\Crosswave\crosswave.log` | What happened since the last start |
| `wallpaper_engine\projects\myprojects\crosswave-export\` | The wallpaper for Wallpaper Engine, in the Steam library, if it was exported |

Nothing is sent over the network, and there is no update check.
