# 0001: One Rust core, two front ends

Date: 2026-12-31. Status: accepted.

## Context

The same animation has to run as a native Windows program on x64 and Arm64, and inside Wallpaper Engine, which cannot
pass its settings to a native program. Two separate implementations of the simulation would drift apart.

## Decision

The simulation, the clock schedule and the list of settings live in `crosswave-core`, a Rust library with no
dependencies and no platform calls. The native app links it. The Wallpaper Engine version compiles it to WebAssembly.
Each front end contains only its renderer and its integration with the host.

Rust was chosen over C++ because one toolchain cross-compiles to both Windows architectures and to WebAssembly, and
because the installer parses a large untrusted file, where memory safety matters.

## Consequences

- A change to the motion or to a setting appears in both versions.
- There are two renderers (HLSL and GLSL) to keep in step. Comparing screenshots from both guards against drift.
