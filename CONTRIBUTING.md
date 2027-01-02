# Contributing

Thank you for helping. [AGENTS.md](AGENTS.md) has the short list of rules. They apply to people and to coding agents.

## Set up

1. Install [rustup](https://rustup.rs). The right compiler and targets install themselves from `rust-toolchain.toml`.
2. Install the Visual Studio C++ build tools with the x64, x86 and Arm64 compilers and a Windows SDK.
3. Run `cargo xtask check`. It needs no firmware.

To see the wallpaper, build its data from your own update file and start the app in a window:

```powershell
cargo xtask pack path\to\PS3UPDAT.PUP
$env:CROSSWAVE_PACK = "target\wave.cwpack"
cargo run -p crosswave-wallpaper -- --window 1280x720 --stats
```

## Tests with real firmware

These variables switch on more tests. Without them, the tests print a message and pass.

| Variable | Value |
|---|---|
| `CROSSWAVE_PUP` | An update file. Tests the whole way from the file to the pack. |
| `CROSSWAVE_LINES_QRC` | An extracted `lines.qrc` |
| `CROSSWAVE_LINES_DIR` | The unpacked content of `lines.qrc`. Tests the shader translator. |
| `CROSSWAVE_PACK` | A pack. Tests the scene, and the app uses it instead of the installed one. |
| `CROSSWAVE_PAGE` | The file that `cargo xtask page` makes, set while building. Tests the export to Wallpaper Engine with the real page, and lets the app do it. |
| `CROSSWAVE_WEBGL_BROWSER` | A Chromium-based browser. Compiles the GLSL shaders in it. |

## Changes

- Keep a pull request to one subject and explain why the change is needed.
- With a pull request you confirm that the work is yours to give and that it comes under the [MIT License](LICENSE).
- Add a test that fails without the change, where that is possible.
- Compare pictures before and after when you touch a shader: `--screenshot` always draws the same image for the same
  arguments and settings if you fix the date and time as well, for example with `--set month=6 --set time_of_day=day`.
  For anything that changes the default look, say how you know that the console looks like that.
- Measure before and after when you touch something that runs for every image. `--stats` writes the frame rate and
  processor time to `%LOCALAPPDATA%\Crosswave\crosswave.log`, and
  `cargo run --release -p crosswave-scene --example cost -- target\wave.cwpack` prints the cost of the simulation.
- Write a [decision record](docs/adr/README.md) when you choose between real alternatives.
- **Never add firmware files, or anything extracted from them, to an issue, a pull request or a test.** That includes
  screenshots of textures and disassembly listings. A screenshot of the finished wallpaper is fine in an issue or a pull
  request, but not as a file in the repository.

## Releases

Update the version in `Cargo.toml`, `Cargo.lock` and `apps/android/app/build.gradle.kts`, and the
[changelog](CHANGELOG.md), then push a tag such as `v1.2.3`. The release
workflow builds the files, signs a statement of their origin and creates a draft release with that part of the changelog.
Only publish the files for Windows from there, so that everybody can check where they come from.

The workflow does not have the key for the Android app. Check out the tag, build the app with that key as [Crosswave
for Android](docs/android.md#build) says, add its line to `SHA256SUMS`, and upload both to the draft.

After a change of the libraries, a test tells whether [their notices](THIRD-PARTY-NOTICES.md) are complete. It does not know
the libraries inside Rust's standard library. Check those by hand when `rust-toolchain.toml` changes.
