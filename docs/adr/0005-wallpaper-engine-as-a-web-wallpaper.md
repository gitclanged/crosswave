# 0005: Wallpaper Engine as a web wallpaper

Date: 2026-12-31. Status: accepted.

## Context

Wallpaper Engine supports scene, web, video and application wallpapers. Scenes cannot run the cloth simulation with the
original shaders. Application wallpapers get no settings panel. Web wallpapers get sliders, colour pickers and
drop-down lists, and can use WebGL 2 and WebAssembly.

## Decision

Build a web wallpaper: the shared core as WebAssembly, a WebGL 2 renderer, and a `project.json` generated from the
shared settings table. All files are embedded in scripts because pages opened from disk cannot fetch other files.

## Consequences

- It uses more memory than the native app, because Wallpaper Engine hosts a browser.
- The generated folder contains data from the user's firmware. It stays local.
