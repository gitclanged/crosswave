# 0013: An iOS app with the shared OpenGL ES renderer

Date: 2027-01-02. Status: proposed.

## Context

iOS has no live wallpapers for apps. An app can show the wave itself, and it can save pictures and videos. The Android
library already has an importer, a player and a renderer for OpenGL ES 3 that know little about Android.

Apple has marked OpenGL ES as deprecated since iOS 12, but still ships it. Metal is its replacement. It would need a third
output of the shader translator, next to HLSL and GLSL, and a renderer of its own.

`cargo xtask` uses the Windows registry for the export to Wallpaper Engine and only compiles on Windows. Xcode only runs on
a Mac.

## Decision

- Move the portable modules and the renderer from `crosswave-android` to a new crate, `crosswave-gles`. Android keeps what
  needs JNI, EGL or its sound. Only the way in which the renderer reports a problem changes: it gets a function for that.
- Draw with OpenGL ES 3 on iOS as well. The layer on the screen is a framebuffer object there, which
  `Renderer::draw_to` takes as its target.
- `crosswave-ios` is a static library with a plain C interface of nine functions. Its code only exists for iOS, so
  `cargo xtask check` still covers the whole workspace on Windows.
- The app is SwiftUI with an Xcode project. A phase of the build calls Cargo. `apps/ios/build.sh` makes the unsigned app.
- The app makes the player on a thread of its own, because the shaders take a moment to compile, and then draws on the
  main thread.
- The first version imports an update and shows the wave with its default settings.

The alternatives were an iOS app that depends on the crate for Android, whose name would then mislead, and a copy of the
renderer, which would have to be repaired twice.

## Consequences

- A change of the renderer now affects two systems. CI compiles the iOS app, but nothing tests its picture. That
  needs a phone and the user's own update file.
- If Apple removes OpenGL ES, the app needs Metal. The scene and the import can stay.
- The app is not in the releases. Without Apple's paid membership, people have to sign it themselves.
