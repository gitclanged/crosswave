# Crosswave

The PlayStation 3 menu background as a live wallpaper for Windows, Android, and Wallpaper Engine (via export using the Windows program). Works on X64 and Arm64 PCs, as well as Android... for now. 

![A translucent ribbon of light with small sparkles, across a dark blue and turquoise background](docs/images/wave.png)

Crosswave does not play a video or imitate the look by eye. It reads the colors, textures and shaders from a PS3 update
file that you provide, and runs the same wave and sparkle simulation as the console. Two comparisons with pictures of real
consoles are described in [frame-pipeline.md](docs/reverse-engineering/frame-pipeline.md#comparison-with-a-console).

- **Small.** A program of less than 2 MB without a runtime or a browser. It stops drawing when a window covers the desktop,
  and frees everything while you play a game.
- **Faithful.** The color follows the month and the time of day, as on the console.
- **Adjustable.** Colors, speed, height, thickness, twist, glow, and the number, size, spread and speed of the sparkles.
- **Musical.** If you like, it becomes a visualizer for what your PC plays. The wave turns into the sound, leaves light
  behind, spins and throws off ribbons and sparkles, with colors from the music or the album art, and an automatic mode
  directs all of it to suit the song.
- **Any display.** Full resolution and the display's own frame rate, with an optional limit. Stretch one picture across
  your displays, fill vertical screens, or give each display its own settings.

## Install

You need Windows 10 or 11 and the PS3 system software file `PS3UPDAT.PUP` (about 200 MB), which
[PlayStation offers for download](https://www.playstation.com/en-us/support/hardware/ps3/system-software/).

1. Download `crosswave-<version>-windows-setup.exe` from the [latest release](../../releases/latest) and run it. It needs
   no administrator rights and picks the right program for your PC.
2. Choose your `PS3UPDAT.PUP` when setup asks for it. Setup checks the file and takes out the wallpaper's parts. The file
   is not changed, copied or uploaded.
3. Right-click the Crosswave icon in the notification area to open the settings, pause or exit.

For [Wallpaper Engine](#wallpaper-engine), there is `crosswave-<version>-wallpaper-engine-setup.exe`. It doesn't install the
app.

To use Crosswave without setup, run `crosswave-<version>-windows-portable-x64.exe` on most PCs, or the file that ends in
`portable-arm64.exe` on Arm PCs. It asks for the update file itself.

The programs are not signed, so Windows SmartScreen may warn about them. [SECURITY.md](SECURITY.md#releases) says how to
check a download. The [user guide](docs/user-guide.md) covers settings, silent installation and problems.

## Build

Install [rustup](https://rustup.rs) and the Visual Studio C++ build tools with the x64, x86 and Arm64 compilers and a
Windows SDK. Then:

```powershell
cargo xtask check                                  # format, lints, tests
cargo xtask pack path\to\PS3UPDAT.PUP              # wallpaper data for development
$env:CROSSWAVE_PACK = "target\wave.cwpack"
cargo run -p crosswave-wallpaper -- --window 1280x720
cargo xtask dist                                   # the programs of a release
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the details, and [docs/architecture.md](docs/architecture.md) explains how the parts
fit together.

## Wallpaper Engine

The same wave also runs in Wallpaper Engine. You can adjust its look in the panel. Export it from the app under
*Settings > General > Wallpaper Engine*, or run `crosswave-<version>-wallpaper-engine-setup.exe` if you don't use the app.
The wave follows music a little less closely there, and one picture across displays isn't available.

The result contains data from your update file and only works in its original folder. **Do not share it or upload it to
the Workshop.** The [user guide](docs/user-guide.md#wallpaper-engine) has the details.

## Android

There is also an Android live wallpaper, `crosswave-<version>-android.apk` in the [latest
release](../../releases/latest). It needs Android 10 or later on a 64-bit Arm phone, and your own `PS3UPDAT.PUP`. It is
a preview that has run on one phone so far. See [Crosswave for Android](docs/android.md#install).

## iOS

An iOS app that shows the wave can be built from the source. Apple offers no live wallpapers to apps, so it is only a
preview for now, and the releases don't contain it. See [Crosswave for iOS](docs/ios.md).

## Legal

Crosswave is an unofficial project, not affiliated with or endorsed by Sony. "PlayStation", "PS3" and "XMB" are
trademarks of Sony Interactive Entertainment. This repository and its releases contain no Sony files, textures or
shaders. They do contain publicly known constants of the console: the keys that are needed to open an update file and,
in the research tools, the text that its programs mix into the numbers of their functions. See
[decision 0002](docs/adr/0002-firmware-data-stays-on-the-users-pc.md).

The picture at the top shows the wallpaper as Crosswave draws it from a firmware file, so its design is Sony's. It is not
covered by this project's license. See [decision 0010](docs/adr/0010-one-picture-of-the-wave.md).

The code is under the [MIT License](LICENSE). The libraries in the programs have [notices of their
own](THIRD-PARTY-NOTICES.md).

## Thanks

- [RPCS3](https://rpcs3.net), which ran the console's own menu during the research, so that its frames could be captured and
  compared. Crosswave contains none of its code.
- [Nucleus](https://github.com/AlexAltea/nucleus) and [PS3DK](https://github.com/FirebirdTA01/PS3DK) for their public notes
  on the console's graphics chip.
- [ps3waves](https://github.com/aaslam12/ps3waves) for earlier research on the wave. Crosswave used published facts and
  captured values from it as a cross-check, and contains none of its code.
