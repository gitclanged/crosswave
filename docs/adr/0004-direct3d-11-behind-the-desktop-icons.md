# 0004: Direct3D 11 behind the desktop icons

Date: 2026-12-31. Status: accepted.

## Context

The app must be tiny, run on any Windows 10 or 11 PC, and cost almost nothing in the background. Windows has no
supported interface for animated wallpapers.

## Decision

Draw with Direct3D 11 into a flip-model swap chain on a window placed between the desktop icons and the normal
wallpaper. Direct3D 11 is part of Windows and has good drivers on old, integrated and Arm GPUs; the scene needs nothing
newer. Talk to Windows through the `windows` crate, with no UI framework and no runtime to install.

Two desktop layouts are supported: the classic one (a separate `WorkerW` window) and the "raised desktop" of Windows 11
24H2 and later, where the layers are children of `Progman`.

## Consequences

- The window layout is undocumented, so a future Windows version can break it. That code is isolated in one module.
- Drawing stops while the desktop is covered, the screen is off or the session is locked.
