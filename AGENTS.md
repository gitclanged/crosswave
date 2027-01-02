# Working on Crosswave

Crosswave recreates the PlayStation 3 menu background on Windows from data in the user's own firmware file.
Start with [docs/architecture.md](docs/architecture.md); decisions and their reasons are in [docs/adr](docs/adr/README.md).

## Rules that must not be broken

- **No Sony data in the repository.** No firmware files, extracted textures, tables, shader code, disassembly listings or
  screenshots of them, and none in test fixtures. Describe behavior in your own words in `docs/reverse-engineering/`.
  The only exception is the finished picture `docs/images/wave.png`. Do not add others.
- **No code from other recreations.** Several are GPL-licensed; this project is MIT. Facts may be used, code may not.
- **Defaults equal the console.** Every setting's default must leave the original picture unchanged.
- **Firmware parsing treats input as hostile.** Return errors; never panic, never trust a length.
- **Settings are declared once**, in `crates/crosswave-core/src/settings.rs`. Do not repeat keys or ranges elsewhere.

## Commands

| Task | Command |
|---|---|
| Check everything | `cargo xtask check` |
| Run the app in a window, with `CROSSWAVE_PACK` set to an asset pack | `cargo run -p crosswave-wallpaper -- --window 1280x720` |
| Build release files for all PCs | `cargo xtask dist` |
| Make the wallpaper for Wallpaper Engine, which only works in its folder | `cargo xtask wallpaper-engine` |
| Build the Android app (needs an NDK) | `cargo xtask android` |
| Build the iOS app (needs a Mac with Xcode) | `apps/ios/build.sh` |
| Build the asset pack from a PUP | `cargo xtask pack path\to\PS3UPDAT.PUP` |

Tests that need real firmware run only when `CROSSWAVE_PUP` (the update file) or `CROSSWAVE_LINES_DIR` (an unpacked
`lines.qrc`) is set. They print a message and pass otherwise.

## Conventions

- Rust edition 2024, `cargo fmt`, no clippy warnings. Each `unsafe` block has a `SAFETY` comment.
- `crosswave-core` has no dependencies and makes no platform calls: it also compiles to WebAssembly.
- Few dependencies. A new one needs a reason in the pull request.
- Comments explain why, not what. Text shown to users is plain and in sentence case.
- Text that people read uses American spelling: "colors", "gray", "center". Say "album art", not "album cover". Stored keys
  and values keep the spelling they have.
- Update `CHANGELOG.md` for anything a user would notice.
