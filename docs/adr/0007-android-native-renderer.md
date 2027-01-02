# 0007: Draw the Android live wallpaper with OpenGL ES

Date: 2027-01-01. Status: proposed.

## Context

Android supplies a surface for each live wallpaper engine. A preview can run alongside the home or lock screen.
The wallpaper can stay loaded all day, although the user sees it only briefly. The WebGL renderer already gets
GLSL ES 3.00 programs from the shared scene.

## Decision

Use a Kotlin wallpaper service in its own process. Give each engine a render looper with a Choreographer and a
thread-local Rust player. EGL binds its OpenGL ES 3 context directly to the surface's native window. A small JNI
interface carries lifecycle events, the local clock and settings. Programs, textures and per-frame data stay in Rust
and the graphics driver. The Compose settings screen uses the same player for its own preview.

Use the existing 60 Hz simulation and interpolate at the display rate. A frame cap uses absolute deadlines and skips
missed frames. Release the window and output-sized texture when hidden and restart elapsed time at zero on return.

Keep the desktop camera in landscape. Below a square aspect ratio, multiply the wave and sparkle scale by width divided
by height. A phone then shows the same central portion of the ribbon as a square screen. A full-height crop would
hide most of the folds, and fitting the entire width would make the wave very thin. **Fill tall screens** leaves that
framing step by step: the wave gets its full scale back and swings higher instead.

Read the user's update on the phone. Only a non-seekable provider needs a temporary cache file. Validate the generated
pack with the shared scene before replacing an installed pack. Both settings and assets stay in private storage.

## Consequences

- The service can run without Compose. While settings are open, a second process and its preview cost additional memory.
- Each active engine owns GPU resources and can recover independently after context loss.
- Settings come from the core table. A directory watch delivers atomic file replacements across the process boundary.
- Rendering half floats depends on the driver. The 8-bit fallback can lose highlights. Color, frame pacing and power
  consumption need checks on physical devices.
