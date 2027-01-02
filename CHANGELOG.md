# Changelog

Notable changes for people who use Crosswave. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org).

Versions before 1.0.0 were previews.

## [Unreleased]

### Added

- **An iOS app, as a preview.** It imports your own `PS3UPDAT.PUP` on an iPhone or iPad and shows the wave. Apple offers no
  live wallpapers to apps, so it cannot set one. You have to build and sign it yourself. [Crosswave for
  iOS](https://github.com/gitclanged/crosswave/blob/main/docs/ios.md) says how.

## [1.1.5] - 2027-01-02

### Fixed

- **The wallpaper now shows on Windows 11 24H2 and 25H2 when no other live wallpaper has run.** Crosswave was running but the
  desktop kept its old picture ([#2](https://github.com/gitclanged/crosswave/issues/2)). Windows only makes room behind the
  desktop icons when a program asks for it. Crosswave didn't ask, so it only worked after a program such as Wallpaper
  Engine had.
- A new version takes over from an older copy that is still running. Before, it closed again without a word.
- Opening Crosswave while it is running shows its settings. Before, nothing happened.

Install this version over 1.1.0, or start the new portable file. Your settings, presets and wave data stay. The Android app
and the setup for Wallpaper Engine are the same as in 1.1.0 except for the version number.

### Which file to download

- `windows-setup` installs or updates the Windows app without administrator rights.
- `windows-portable` runs the app without setup. Take `x64` for most PCs and `arm64` for those with a Snapdragon or another
  Arm processor.
- `wallpaper-engine-setup` only makes the wallpaper for Wallpaper Engine and doesn't install the app.
- `android` is the live wallpaper for phones with Android 10 or later and a 64-bit Arm processor. It is a preview that
  has run on one phone so far.
  [Crosswave for Android](https://github.com/gitclanged/crosswave/blob/main/docs/android.md#install) says how to install it.

You need `PS3UPDAT.PUP` from PlayStation on first install. The programs for Windows are not signed, so Windows may warn
about them. Android may warn too, because the app does not come from a store. `SHA256SUMS` lists all checksums.

## [1.1.0] - 2027-01-02

### Added

- **One picture across displays** on Windows stretches the wave across your desk. Align the screens in full screen,
  leave room for the bezels and use a moving bar to match displays with different delays.
- **Wallpaper Engine export and setup.** Export your present look and saved presets from
  *Settings > General > Wallpaper Engine*, or run the setup for Wallpaper Engine without the app. The copy is marked
  private, leaves Workshop projects alone and only runs in its original folder. The wave follows music a little less
  closely there than in the app.
- **Fill tall screens** under *Settings > Wave* shows more of the wave and gives its curves and sparkles more room on
  narrow and vertical displays.
- **Twist** turns the wave into slow, uneven loops. Leave it at 0 for the original wave.
- *My own colors* under *Colors come from* keeps your background colors while music plays.
- **Android** (preview): the app is now among the downloads. New in it are colors from album art through notification
  access without reading notifications, **Save power without music** (about 60 images per second while calm, on at
  first), a color picker with hue, saturation and hex code, and a preview that floats over the settings like a small
  copy of your home screen. Drag it where you like, or tap it to see it full size.

### Changed

- Crosswave now uses American spelling. Choose *Album art* under *Colors come from* to use the colors your player shows.
- Saving or choosing a preset no longer changes where the colors come from.
- *Other colors at night* only show while *Time of day* follows the clock, as their description says. On Android they are
  only listed then.
- The names of all downloads start with the version and say what the file is for.

### Fixed

- On displays with different refresh rates, the wave no longer reacts twice to the same beat.
- Leaving a saved preset for *Auto* restores the settings you had there, and preset names starting with stars and spaces
  no longer disappear.
- Moving *Resolution* no longer makes the afterglow go dark for a moment, and Crosswave recognizes a replacement display
  when you return from a game.
- Android: picked colors stay however you leave the picker. The preview has the proportions of the screen and shows only
  the color being picked. After unlocking, the wallpaper shows the current colors and time of day at once.
- Android: **Change this preset** no longer makes other presets stronger, Bluetooth headphone volume changes keep the
  right wave strength, saving a video works when the phone draws faster than it encodes, and unreadable files never
  clear your settings or presets.

### Security

- A damaged or tampered wave file gives an error or the normal picture. It could make the app crash at every start.
- The log replaces the path of your user folder, which contains your account name, with `%USERPROFILE%`.

### Which file to download

- `windows-setup` installs or updates the Windows app without administrator rights.
- `windows-portable` runs the app without setup. Take `x64` for most PCs and `arm64` for those with a Snapdragon or another
  Arm processor.
- `wallpaper-engine-setup` only makes the wallpaper for Wallpaper Engine and doesn't install the app.
- `android` is the live wallpaper for phones with Android 10 or later and a 64-bit Arm processor. It is a preview that
  has run on one phone so far.
  [Crosswave for Android](https://github.com/gitclanged/crosswave/blob/main/docs/android.md#install) says how to install it.

You need `PS3UPDAT.PUP` from PlayStation on first install. The programs for Windows are not signed, so Windows may warn
about them. Android may warn too, because the app does not come from a store. `SHA256SUMS` lists all checksums.

## [1.0.0] - 2027-01-01

The first public release: the PlayStation 3 menu background as a wallpaper for Windows 10 and 11, on x64 and Arm PCs. You
need the PS3 system software file `PS3UPDAT.PUP`, which PlayStation offers for download. Crosswave asks for it and builds
the wallpaper from it on your PC.

- **The console's own picture.** The same wave, sparkles and light as on a PS3, with its colors for each month and time of
  day, in any resolution and at any frame rate.
- **Light.** A program of less than 2 MB. It pauses while a window covers the desktop, and frees everything while you play
  a game.
- **Yours to change.** Colors for day and night, speed, size, tilt, glow, and the number, size, spread and speed of the
  sparkles. Each display can have its own settings.
- **A music visualizer**, off at first. The wave follows what the PC plays. *Auto* directs everything to suit the song, 13
  presets keep one look, and you can save your own. The colors can come from the album art.

`crosswave-setup` installs it and needs no administrator rights. The other two files run without setup: `x64` for most
PCs, `arm64` for those with a Snapdragon or another Arm processor. The programs are not signed, so Windows may warn about
them. `SHA256SUMS` lists their checksums.

## [0.2.7] - 2027-01-01

### Fixed

- In a silent part of a song the picture no longer turns dark. The colors stay as bright as the music left them.
- A single sound, such as that of a message, no longer brings music colors for a long time while a muted video plays. The
  colors now wait for a song at most four times as long as you have heard it, and never longer than 90 seconds.
- A thin dark line between opposite colors in album art is gone.

## [0.2.6] - 2027-01-01

### Added

- **Your own colors for the night.** Choose *My own colors* under *Settings > Colors*, then switch on *Other colors at
  night*. Two more colors fade in around 6 in the evening and leave around 6 in the morning. With the PS3's colors, the
  picture has always followed the clock.
- The Android wallpaper can follow music too, with the same presets and settings, and its saved videos last five seconds.
  It is for developers to build and has not been tried on a phone yet.

### Changed

- **Clouds instead of a swirl.** Music now moves the colors as soft clouds without a fixed form: the bass makes the large
  ones swell, melodies and high notes move the others. *Auto* no longer chooses *Swirl*, which is softer too and stays as a
  choice under *Color shape*. The preset Choir has clouds now.
- **The colors stay in quiet parts of a song.** As long as your player tells Windows that it is playing, a silence no longer
  brings back your own colors. The wave still comes to rest. If nothing can be heard for 90 seconds, for example because
  the player is muted, your own colors return.

### Fixed

- **Blocky edges between the colors**, most of all with album art that has only a few. Each color now passes into the
  next over a wide stretch, and the background has sixteen times as many pixels while music colors it.
- Dark album art no longer leaves gray patches.

## [0.2.5] - 2027-01-01

### Added

- **Suspend while gaming.** While a game is open, Crosswave leaves all displays and frees the graphics card, the memory and
  the sound, which *Pause* never did. It comes back a few seconds after you close the game. It is on by default. To change
  that, or to have it for all full-screen programs, open *Settings > Performance*.
- **A new preset, *Ultraviolet*:** the normal wave at its strongest, in clouds of violet light.

### Changed

- While music plays, new sparkles come from the wave as you see it. They used to begin where the wave would be without
  music. Without music nothing has changed.
- The presets now also choose ripples, riffs, spin, dark moments, *Loud and quiet*, the shape and amount of the colors, and
  how long they take to settle. Until now these came from your own settings. *Strength* and *Colors come from* stay yours,
  but Supernova and Ultraviolet add to your strength. To change anything else in a preset, press *Change*. If your player's
  own volume is low and a preset hardly moves, do that and lower *Loud and quiet*.

### Fixed

- **Hitches on fast displays.** When Windows left out some refreshes, the wave fell behind and then hurried to catch up,
  which looked like a longer stop. Each image now shows the wave where it belongs.
- With music, a short stall every two seconds is gone.
- **Missed bass hits.** Much dance music mutes its bass for a moment to make room for each kick. Crosswave took those kicks
  for weak ones and ignored most of them.
- **Colors from album art.** They were mixed into your own colors, so orange album art turned a cyan wave gray.
  Now they take the place of yours while music plays. Warm colors no longer look brown, and similar ones no longer have a
  gray stripe between them.

## [0.2.4] - 2027-01-01

### Changed

- **Much less graphics use without music.** While nothing plays, displays with 240 Hz or more show about 120 images per
  second, because the wave then moves by only about half a pixel from one to the next. At 500 Hz that is a quarter of the
  work, for Crosswave and for Windows. The first sound brings the full rate back. To have it all the time, turn off
  *Settings > Performance > Save power without music*.
- With your own background colors, each image needs a little less graphics time, with and without music.
- *React to music* needs no extra graphics memory anymore while nothing plays: 8 MB less for each display.
- Each image takes less processor time.
- Displays with different refresh rates side by side, such as 144 and 60 Hz, now all move evenly.
- **Riffs play on the wave itself.** The extra bright line above the wave is gone. Each note of a guitar or another
  melody now runs through the wave as a shake with a glint of light. In *Three voices*, the middle thread plays it. The
  normal wave stays calm and only glints.

## [0.2.3] - 2027-01-01

### Fixed

- On *Auto*, the wave and the sparkles could switch several times a second between two parts of the music when one of them
  was quiet. That made the wave sticky.
- The dark parts of the background flickered with the wave in loud songs, most of all on very wide and upright screens. Wide
  screens were also darker than others.
- In songs with slow beats, every bar counted as a drop, with a new color and a new shape each time.
- Music without drums could turn the whole background black for some seconds. Some light now always stays.
- *Subwoofer*, and a wave that listens to *Bass and drums*, no longer answer to claps and picked notes.
- With a long *Settling time*, smooth extra ribbons disappeared before they had become part of the wave.
- Colors from album art no longer jump in the afterglow or between albums that share a color. They no longer fade to
  other colors when the desktop comes back into view. Crosswave tries again if Windows does not answer at first.
  In Wallpaper Engine the main color in the album art counts as much as the others.
- The first start of a new version takes a third of the time again.
- Music without beats now changes the shape of the colors and the place where they start as well.
- The wave and its extra ribbons need about a fifth less graphics time while music plays.

## [0.2.2] - 2027-01-01

### Added

- **Colors that spread from the wave.** New colors start at a part of the ribbon, each time at another one, and run into
  each other like ink in water. *Color shape* offers *Clouds*, *Swirl*, *From the wave* and the former *Bands*. *Auto*
  changes between the first three with the song.
- **Dark moments.** Quiet passages and the breath before a drop let black into the background, and the drop brings the
  light back. *Dark moments* sets how dark it gets, and 0 keeps the background bright.
- **Colors from album art.** On Windows and in Wallpaper Engine, the visualizer can use the colors in the album art
  your player shows. Choose *Album art* under *Colors come from*.
- **Auto for what each part listens to.** With *My own settings*, the wave, the sparkles and the light with the colors can
  each be on *Auto*. Crosswave then gives each of them a part of the music and changes that with the song.
- *Light and colors listen to*: the part of the music that drives the light pulse and the music colors.

### Changed

- A new color hardly shows an edge anymore. Only while a song builds up do colors sweep visibly across the picture.
- Fast passages without bass keep their pace: beats are also found in the middle and high notes.
- Extra ribbons no longer float to the middle and fade. They bend into the present form of the wave, point by point, even
  while it turns or hangs upside down, and become part of it.
- *Auto* picks another part of the music when the one it has chosen falls silent.

## [0.2.1] - 2027-01-01

### Added

- **Your own presets.** Save the visualizer's settings under a name in *Settings > Music*. They stand in the list under
  *Yours*, above the built-in ones, and can be renamed, changed and deleted. They live in `presets.ini`, next to the
  settings, and *Reset* leaves them alone.
- **A visualizer for each display.** Every display can react to music in its own way: choose a preset, follow just the
  bass or switch music off for one display in *Settings > Displays > Music*.
- **Guitar riffs.** Crosswave hears each note and strum of a guitar or another leading melody, and its pitch. Riffs run
  through the cloth like a shaken rope, and over most visualizer shapes a bright string draws the melody. *Riffs* sets how
  strongly.
- **Music colors.** Chords and drops send colors across the background in the ripple direction, with a light tint
  on the wave and sparkles. Your own colors return when the music pauses or stops.
- *Extra ribbon shape*: smooth like the wave, or the form of the sound. *Spin speed*: how fast the wave turns.

### Changed

- Beats are found far more reliably: on test songs with known drums, about 98 % right instead of 57 %, and 2 false beats a
  minute instead of 28.
- Loud and quick music spins the wave faster. When the music stops, an upside-down wave changes its form back instead of
  turning around.
- Presets change gradually from one to the next.

### Fixed

- Stutter on PCs with a fast and a slow display. Windows asked for images for the slow one at the pace of the fast one,
  which held both up. Movement also no longer depends on the exact moment at which an image is drawn.
- Extra ribbons no longer vanish at once.

## [0.2.0] - 2027-01-01

### Added

- **A music visualizer.** Crosswave can follow what the PC plays, never the microphone. Off at first. On *Auto* it
  picks shapes, movements, colors and strengths that suit the song, and changes them on a beat every 10 to 30 seconds.
  Twelve presets keep one look, from *Gentle pulse* to *Supernova*, and each can be the start for your own. All of it is
  also a setting:
  - The ribbon turns into the music's waveform, its spectrum, or three threads for bass, middle and high notes. The last
    quarter of a second rolls over the cloth. The wave and the sparkles can listen to different parts of the music.
  - The wave leaves light behind that floats away in one of five movements. With *Spin* the whole ribbon turns.
  - Beats send soft ripples along the ribbon, from left to right or the way you choose, throw extra ribbons off it and
    make the light pulse. High notes shimmer like mother-of-pearl.
  - Sparkles fly off the crests, and their number, size, spread and speed follow the music.
  - Loudness is measured against other music and against the last minutes, so quiet passages and quiet songs move the wave
    a little and loud ones a lot. Afterward it settles back into the normal wave.
- **Settings for each display**: rotation, size, tilt, position, brightness, color, sparkles, resolution and frame
  limit. Crosswave can also leave single displays alone.
- Sparkles up to three times as large as before, and as few as you like. New settings for their spread, a mix of sizes,
  and drifting up like embers or down like snow.
- New settings for a slow color cycle and the wave's horizontal position, and wider ranges for its size and tilt.
- The app asks for the PS3 update file when it has no wave data, so it also works without setup. *Settings > General*
  can load another file, and `--pup` does the same from the command line.
- Double-clicking a slider or its value sets it back to the original.
- An Android live wallpaper with its own setup and a video export for theme pickers. It has not been tried on a phone yet.

### Changed

- The settings, the icon's menu and setup follow the Windows 11 design, in light, dark and contrast themes. They work
  with the keyboard and with screen readers.
- The new color picker shows every change on the desktop while you drag.
- A single click on the icon opens the settings.

### Fixed

- The app without setup had no way to load the PS3 update file.
- Settings that cover the whole desktop pause only the displays that another window covers.
- Updating the Wallpaper Engine folder keeps its title, tags and Workshop number.

### Performance

- About 40 % less processor time and a third less work for the graphics processor for each image. The picture is the same
  to the last bit.
- Starts faster, and uses less memory.
- Looks around only once a minute while the screen is off or the PC is locked.
- The Wallpaper Engine version does nothing at all while it is paused.

## [0.1.0] - 2027-01-01

### Added

- The PS3 menu background as a native wallpaper for Windows 10 and 11 on x64 and Arm64, with the original colors for
  each month and time of day.
- A setup program that builds the wallpaper from your own `PS3UPDAT.PUP`.
- A settings window for colors, wave, sparkles, effects and performance. Changes show at once.
- Any resolution and frame rate, with an optional frame limit. Drawing at up to four times the display's resolution.
- Pausing while the desktop is covered, the screen is off, the PC is locked or, if you like, on battery.
- A Wallpaper Engine version for personal use, with the same settings.
