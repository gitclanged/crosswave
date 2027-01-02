# User guide

## The update file

Crosswave needs `PS3UPDAT.PUP`, the PS3 system software. Download it from
[PlayStation](https://www.playstation.com/en-us/support/hardware/ps3/system-software/) or use a copy that you already
have. Crosswave finds it by itself in your Downloads folder or beside the program. It was tested with version 4.93. Other
recent versions should work, and Crosswave says so if one does not.

Crosswave reads the file once and keeps about 0.1 MB of it. You may delete the update file afterward.

**With setup**, run `crosswave-<version>-windows-setup.exe` and follow the steps. **Without setup**, put
`crosswave-<version>-windows-portable-x64.exe` (or the one that ends in `arm64.exe` for Arm PCs) where you like and run it.
It asks for the update file when it starts for the first time. To load another file later, open *Settings > General > PS3
update file*.

## Everyday use

Crosswave lives in the notification area. Click its icon to open the settings. Right-click it to pause the wave, choose
whether it starts with Windows, or exit.

It stops by itself while a window covers the desktop, while the screen is off or while the PC is locked. Your normal
wallpaper is untouched and returns when you exit.

### While you play

While a game is open, Crosswave gets out of its way completely: it leaves all displays, and gives back the graphics
card, the memory and the sound. Your other screens show your normal wallpaper meanwhile. A few seconds after you close
the game, the wave comes back. A game that you only minimize still counts as open.

Programs that count as games are those from the folders of Steam, Xbox, Epic Games, GOG, EA, Ubisoft, Riot and Rockstar,
those that Windows knows as games, and those that have a screen to themselves in the way of older games. If Crosswave
misses one, press Win+G while it runs and tick *Remember this is a game* in the settings of the Game Bar. To bring the wave back while
games are open, right-click the icon and choose *Resume*. That holds until you close them.

*Settings > Performance > Suspend while gaming* has two other choices: *Never*, and *Also for other full-screen programs*,
such as films.

## Settings

Changes show at once and are saved by themselves, except in full-screen alignment. Every setting starts at the console's own value. Double-click a slider
or its value to go back to it.

- **Colors.** Follow the month as the PS3 does, keep one month, or choose your own colors. The PS3 follows the clock: it
  is darker at night and warmer at dawn and dusk. Set *Time of day* to keep one of them. With your own colors, switch on
  *Other colors at night* to have two more that fade in around 6 in the evening and leave around 6 in the morning. They
  only show while *Time of day* follows the clock. *Hue shift*, *Color cycle*, *Saturation* and *Background brightness*
  change your own colors too.
- **Wave** and **Sparkles.** For speeds, sizes and amounts, 1 is the original and 2 is twice as much. *Size variety* mixes
  many small sparkles with a few large ones.
- **Fill tall screens** is under **Wave**, just below *Size*. At 0 you see the original view. Try 0.5 to see more of each
  curve or 1 to show nearly the whole wave and let it swing higher and lower. The sparkles spread out too. It has no
  effect on screens as wide as 16:9 or wider. With *One picture across displays*, the shape of the whole desk counts.
- **Twist** turns the wave around its length. The folds narrow to a bright edge and open again. Try 0.5 for a gentle
  turn or 1 for deeper loops. On a vertical display, set *Fill tall screens* to 1 too. *Speed* controls the turns
  along with the wave. Set *Twist* back to 0 for the original shape.
- **Music.** Switch on *React to music* to follow the sound that your PC plays. Crosswave listens to the default sound
  output, never to the microphone, and keeps no audio. See [Music](#music).
- **Limit the frame rate.** Without a limit, the wave is drawn as often as your display shows a new picture, for example
  144 times per second at 144 Hz. More than that would never be visible. The wave moves equally fast at every frame rate.
- **Save power without music.** While no music moves the wave, displays with 240 Hz or more show about 120 images per
  second. The wave moves so slowly then that more would look the same. The first sound brings the full rate back.
- **Displays.** Choose a display, then change what should be different there. Everything else follows the other pages.
  Set a value back to that of the other displays, or double-click a slider, and it follows them again. *Rotation* is for
  displays on their side that Windows does not rotate itself. To stretch the wave over your desk, see
  [One picture across displays](#one-picture-across-displays).
- **Resolution.** At 1 the ribbon is drawn at display resolution, with fewer rows when *Fill tall screens* is on in
  portrait. Higher values draw the ribbon finer and then reduce it. At 2 each image takes about three times as long.
  Values below 1 save power.

The same settings are in `%LOCALAPPDATA%\Crosswave\settings.ini`, with an explanation of each one.

### One picture across displays

In Windows, extend your desktop and arrange the displays as they stand on your desk. Set their orientation there too.
In *Settings > Displays*, switch on *One picture across displays*. Only displays with *Show Crosswave on this display*
take part. They use the shared picture, music and frame limit. Each still follows its own refresh rate. Switch the
option off to get your separate choices back. It starts off and is only available in the Windows app.

Choose **Align**. The wallpaper fills every participating display. Crosswave estimates the size of each screen from
the display itself, falling back to the scale in Windows. Correct it with the guides. This leaves Windows' own scale alone.

1. Leave one display as a reference. Point at another display to select it, or press Tab to cycle through them.
2. Match the size of the grid squares. Each is meant to be 40 mm across. Turn the wheel to scale around the pointer,
   or drag an edge to stretch the picture while the opposite edge stays put. Page Up and Page Down change the scale
   about the center by about 1%. Hold Shift with them for finer changes.
3. Drag the picture until lines and circles continue across the join. The arrow keys move it one pixel, or ten with
   Shift. The numbers show how far the **screen** has moved over the picture, in the opposite direction to the drag.
   Leave space for both bezels. For example, if the lit areas are 20 mm apart and Windows puts the edges together,
   drag the picture on the right display to the left until its across offset reads +20 mm. The missing strip belongs
   behind the bezels. Check the top and bottom of the join as well as the middle.
4. Choose **Done** or press Enter to save. **Cancel** or Esc discards all changes since you opened Align,
   and so does switching to another program. **Reset**
   or R restores the estimated position and size of the selected display. In Timing it resets just that display's delay.

**Timing.** Press T to see a bright horizontal bar sweep down the desk. Press V to turn it for displays above one
another. If the bar leads on one display, select that faster display and press + to hold it back. Use − to reduce the
delay. Each press changes it by 1 ms, or 10 ms with Ctrl, between 0 and 100 ms. Leave the slowest display at zero.
Try filming both sides of a join in slow motion on a phone and comparing several sweeps. Press T to check the wave
again, then choose Done. The delay selects the nearest available moment of the animation. Different refresh rates and
the time each panel takes to show an image can still leave a small step.

The final picture and sparkles use each screen's native pixels. The ribbon itself shares one texture with the pixel
count of the smallest participating display at *Resolution* 1. On a wide desk, raise *Resolution* for finer folds if
your graphics card has room.

### Music

To put one display on bass, open *Settings > Displays*, choose the display and scroll to *Music*. Switch on
*React to music* and choose *Subwoofer*. The other displays keep their own settings. For finer control, choose
*My own settings* and set *Wave listens to* or *Sparkles listen to* to *Bass and drums*.

With *Visualizer* on *Auto*, Crosswave chooses everything to suit the song, from calm to wild, and changes it on a beat.
A preset keeps one look:

| Preset | Look |
|---|---|
| Gentle pulse | The normal wave, which breathes with the music |
| Silk | Three calm threads with colors like mother-of-pearl |
| Northern lights | Curtains of cold light over the wave |
| Stardust | The sparkles play the music, and the wave only rocks |
| Oscilloscope | One sharp line |
| Skyline | The spectrum as a row of towers |
| Embers | Smoke and glowing sparks |
| Choir | Bass, voices and high notes as ribbons with wings of light |
| Echoes | Each beat throws off another ribbon |
| Carousel | The whole ribbon turns |
| Subwoofer | Only the bass counts, and it hits hard |
| Ultraviolet | The normal wave at its strongest, in clouds of violet light |
| Supernova | Everything at once |

Press *Change* below the list to copy a preset to *My own settings* and adapt it. That replaces what you had there. When
you go from a preset that you saved back to *Auto* or to one of those above, your settings from before return.

Two settings are yours in any case, also with a preset that you saved:

- *Strength* of the whole show. At 0 the wave looks as if there were no music.
- Set *Colors come from* to *Album art* to let the music move the colors from the artwork across the picture.
  While music plays they take the place of your own colors, also on the wave, its afterglow and its shimmer, and partly on
  the sparkles. Black-and-white album art gives a nearly colorless picture.
  If the player shares no album art, Crosswave blends back to *The music*, the usual choice. *My own colors* keeps the
  colors you have set under *Colors*, whatever plays.

A preset decides everything else. With *Auto* and *My own settings*, these are yours as well:

- *Loud and quiet*: how much calmer quiet music looks than loud music. At 0 all music counts as equally loud, which suits
  a player whose own volume is very low.
- *Riffs*: how strongly guitar riffs and melodies run through the wave. Each note is a glint on it, and shakes every shape but
  the normal wave. With *Three voices*, the middle thread plays them.
- *Spin speed*: how fast the wave turns when a look makes it spin. Loud and quick music still turns it faster.
- *Beat ripples* and *Ripple direction*: how strongly each beat ripples through the wave, and whether that starts on the
  left, on the right or in the middle.
- *Music colors* lets chords and drops change the whole picture. Related chords give similar colors. The colors
  travel in the *Ripple direction*, with a lighter tint on the wave and sparkles. At 0 this effect is off, and
  only *Auto* still shifts the colors a little. Turn it up to 1 for the full change, then higher for richer colors.
  Wallpaper Engine follows the bass, treble and drops even though it cannot hear chords.
- *Color shape*: how the colors spread. They start at a part of the wave, each time at another one. *Clouds* are soft and
  have no fixed form: the bass makes the large ones swell, melodies and high notes move the others. *From the wave* spreads
  in rounds, *Swirl* winds around the middle, and *Bands* crosses the screen in the *Ripple direction*. *Auto* takes turns
  between *Clouds* and *From the wave*. You usually do not see a new color arrive, except while a song builds up.
- *Dark moments*: how dark the background gets in quiet passages and before a drop. At 0 it stays as bright as usual.
- *Settling time* sets how long the wave and your own colors take to return when the music stops or pauses. In a silent
  part of a song the wave comes to rest, but the colors stay while your player tells Windows that it is playing, for up to
  90 seconds.

Of the song details your player shares with Windows or Wallpaper Engine, Crosswave reads only the album art.
It never saves or logs the picture or the song title and sends nothing over the network.

Choose *My own settings* to decide everything yourself. 0 switches each effect off.

| Setting | Effect |
|---|---|
| Wave shape | What the wave turns into: *Waveform*, *Spectrum* with the bass in the middle and one speaker on each side, *Three voices* for bass, middle and high notes, or a *Normal wave* that only ripples |
| Movement | How the light floats away from the wave. With *Spin* the whole ribbon turns. |
| Wave movement, Wave listens to | How far the sound moves the wave, and which part of it. A spectrum spreads that part over the whole wave. |
| Extra ribbons, Extra ribbon shape | How many ribbons beats may throw off the wave, and whether they are smooth or take the form of the sound. They become part of the wave again. |
| Afterglow, Afterglow colors | The light that the wave leaves behind |
| Light pulse, Light and colors listen to | Brighter on beats, and which part of the music drives the light and the music colors |
| Shimmer | Colors like mother-of-pearl on high notes |
| Sparkle bursts, spawning, size, spread, speed | What beats and loud music do to the sparkles |
| Sparkle dance, Sparkles listen to | How far sparkles bounce with the sound, and which part of it they follow |
| Smoothness | Low for sharp beats, high for gentle swells |

Set what something listens to to *Auto*, and Crosswave chooses for it. The wave gets the part that leads the song, the
sparkles and the light get what is left. The choice changes with the song. If you choose a part yourself, the others on
*Auto* keep away from it where they can.

## Commands

Setup puts `crosswave.exe` into `%LOCALAPPDATA%\Programs\Crosswave`, unless you chose another folder.

| Command | Effect |
|---|---|
| `crosswave.exe --settings` | Open the settings |
| `crosswave.exe --pause`, `--resume`, `--exit` | Control the running wallpaper |
| `crosswave.exe --window 1280x720` | Run in a window instead of on the desktop |
| `crosswave.exe --pup PS3UPDAT.PUP` | Load this update file, then start |
| `crosswave.exe --screenshot wave.png --size 3840x2160 --at 12` | Save one image, 12 seconds after the start |

Add `--set key=value` to a screenshot to change a setting for that image only. For a picture that reacts to music, set the
environment variable `CROSSWAVE_MUSIC_LEVEL` to a number from 0 to 1 and add `--set music_enabled=true`.

## Install without questions

```powershell
.\crosswave-<version>-windows-setup.exe --quiet --pup C:\path\to\PS3UPDAT.PUP | Out-Host
$LASTEXITCODE
```

The pipe makes PowerShell wait until setup has finished. The second line shows its exit code, which is 0 if all went well.
`--dir`, `--no-startup` and `--no-launch` change the defaults. `--help` lists all options and exit codes.

## Update

Run the new setup program. It updates Crosswave in its present folder and keeps your settings. You do not need the update
file again.

## Remove

Use *Installed apps* in Windows. Your settings and presets stay unless you choose to remove
them. The wallpaper in Wallpaper Engine is separate, see [Wallpaper Engine](#wallpaper-engine).

## Problems

| Problem | Solution |
|---|---|
| Windows warns about an unknown publisher | The setup program is not signed. Compare its checksum with `SHA256SUMS`, then choose *More info*. |
| The music does nothing | Check *React to music* and that the sound plays on the default output. Programs that take the output for themselves cannot be heard. |
| Setup rejects the file | The download is probably incomplete. Download it again. The file must be about 200 MB. |
| The wave is gone while a program is open | Crosswave takes the program for a game. Choose *Resume* in the icon's menu, or set *Suspend while gaming* to *Never*. |
| The wave stands still | A window may cover the desktop, *Pause on battery* is on, or Windows is saving energy. Look at the icon's menu too. |
| No wave behind the icons | Install version 1.1.5 or later. Earlier ones could stay hidden on Windows 11 24H2 and 25H2. Another wallpaper program may also use the same place, so close it. |
| The settings open slowly | Some programs that watch all windows, such as remote-control tools, slow down every new window. |
| Wallpaper Engine is not found | Choose its folder in the dialog. It is called `wallpaper_engine` and lies in `steamapps\common` in your Steam library. |
| Wallpaper Engine shows a text instead of the wave | The wallpaper was moved or copied. Export it again. |
| Anything else | `%LOCALAPPDATA%\Crosswave\crosswave.log` says what happened since the last start. |

## Wallpaper Engine

Crosswave can also run as a wallpaper in [Wallpaper Engine](https://www.wallpaperengine.io). There are two ways to get it:

- **From the app.** Open *Settings > General > Wallpaper Engine* and choose *Export*. The wallpaper starts with your
  present look, and the presets that you saved are in its *Visualizer* list.
- **Without the app.** Run `crosswave-<version>-wallpaper-engine-setup.exe`. Check the Wallpaper Engine folder first.
  Choose your update file or reuse existing wave data. Setup uses the last settings and presets saved by the app,
  if available.

It is called *Crosswave* in Wallpaper Engine, under *Installed*. Exit the app before you use it there, or both will draw
the wave.

Wallpaper Engine gives wallpapers less detailed sound, so the wave follows music a little less closely than in the
Crosswave app. *One picture across displays* isn't available.

The panel on the right has most picture and music settings. Wallpaper Engine keeps your panel changes for each monitor.
Export again to update the defaults and saved presets. Settings for individual displays stay in the app.
To follow Wallpaper Engine's frame limit, turn on *Use Wallpaper Engine's frame limit*.

The panel's *Strength* multiplies the strength saved in a preset. At 0.5, you get half the preset's strength.
Keep `presets.ini` at or below 1 MiB and 1,000 presets.

**Do not upload or share this wallpaper.** It contains data from your update file that belongs to Sony. Crosswave
marks the project private and leaves out Workshop tags to discourage publishing. This cannot prevent every upload.
The wallpaper only runs in its original folder. If you move your Steam library, export again.

To remove it, choose *Export* again and then *Remove the wallpaper*, or run the setup program for Wallpaper Engine once
more. Check the folder before you confirm. Crosswave leaves projects with a Workshop ID or link alone and exports to
a separate folder. Removing the Crosswave app leaves the wallpaper in place.

The setup program for Wallpaper Engine also works without questions, with `--quiet`, `--pup`, `--dir` for the folder of
Wallpaper Engine, and `--uninstall`. `--help` explains them and the exit codes.
