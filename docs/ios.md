# Crosswave for iOS

> **A preview.** It imports your update file and shows the wave. It cannot set a wallpaper, because iOS offers no live
> wallpapers to apps. It has run on one iPhone with iOS 27. Other devices have not been tried, and part of the list under
> [Checks](#checks) is still to do.

Crosswave needs iOS or iPadOS 17 or later. Each person supplies their own update file. The app contains no firmware or
extracted artwork, and it is not part of the releases.

## Build

On a Mac with [Xcode](https://developer.apple.com/xcode/) 16 or later and [rustup](https://rustup.rs), run

```sh
rustup target add aarch64-apple-ios
apps/ios/build.sh
```

It writes `dist/crosswave-<version>-ios-unsigned.ipa`. To run the app from Xcode instead, open
`apps/ios/Crosswave.xcodeproj`, choose your team under *Signing & Capabilities* and run it on your device. If the
bundle identifier is taken, change it in `apps/ios/Crosswave.xcconfig`. Xcode builds the Rust library itself. For the
simulator, also add the target `aarch64-apple-ios-sim`. Only `build.sh` draws the app's icon.

`cargo xtask` is for Windows and does not build this app.

## Install without a Mac

Each run of the CI workflow has the unsigned app as `crosswave-ios-unsigned` under *Artifacts*. iOS only opens apps with a
signature, so you need a tool that signs the file with your own Apple Account before it installs it. With a free account,
the app stops opening after seven days. Install it again over the old one, and the wave data stays.

## Use it

1. Tap **Open PlayStation page** and save the update as `PS3UPDAT.PUP`. A copy that you already have works too.
2. Tap **Choose file** and select it. Keep Crosswave open until the import is done.
3. Tap the picture to hide the controls or to bring them back.

The app has no network code. iOS itself fetches a file that is still in iCloud, and hands the app a copy of the update.
Opening it in place often fails in apps that were signed by a sideloading tool. Crosswave deletes the copy after the
import, or at the next start if iOS has ended it. Rust checks the update and only replaces `wave.cwpack` after the new one has been loaded successfully. A canceled or failed import leaves
the last one intact. The file is in the app's own *Application Support* folder, which is excluded from backups. Deleting
the app removes it. Do not share it.

## How it draws

`apps/ios/Sources/WaveView.swift` owns a `CAEAGLLayer` and a context for OpenGL ES 3. iOS has no framebuffer 0 for the
screen, so the renderer draws into a framebuffer object that belongs to the layer. The settings are the defaults, at no
more than 60 images per second. In the background the app draws nothing, because iOS ends apps that do. The picture uses
the same camera as Android, which shows the central part of the wave on an upright phone.

The functions between Swift and Rust are in `crates/crosswave-ios/include/crosswave.h`. If drawing fails, the app shows
the reason, so that it can go into a bug report without a Mac.

## Checks

`cargo xtask check` tests the shared modules. The CI job `iOS app` checks and builds the rest. On a device, test

- an import from *On My iPhone* and from iCloud Drive, also with another app that claims `.pup` files, a wrong file, and canceling
- a second import over the first one
- the picture, compared with the desktop or Android at the same month and hour
- turning the device, and split view on an iPad
- leaving the app and coming back, also right after opening it and during an import
- Low Power Mode while the wave is visible
