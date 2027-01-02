//! Platform-independent heart of Crosswave: settings, the wave simulation and the sparkles.
//!
//! Everything here is deterministic, allocation-light and free of platform calls, so the same code runs in the
//! native wallpaper and, compiled to WebAssembly, inside Wallpaper Engine.

#![forbid(unsafe_code)]

mod built_in;
mod cast;
pub mod clock;
pub mod cloth;
pub mod cover;
pub mod desk;
mod director;
pub mod displays;
mod harmony;
mod looks;
pub mod music;
pub mod noise;
pub mod params;
pub mod presets;
pub mod settings;
pub mod sparkles;
pub mod surface;
pub mod trace;
pub mod wave;
