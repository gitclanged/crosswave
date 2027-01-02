//! What the phone apps share. Only the calls to OpenGL ES need a phone's system, so the rest is tested anywhere.
pub mod import;
pub mod passes;
pub mod playback;
pub mod preferences;
pub mod video;
pub mod viewport;

#[cfg(any(target_os = "android", target_os = "ios"))]
mod gl;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub mod renderer;
