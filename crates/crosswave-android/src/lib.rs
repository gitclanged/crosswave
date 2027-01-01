//! Android live wallpaper. Only the final hop to JNI, EGL and GLES needs the NDK.

pub mod import;
pub mod passes;
pub mod playback;
pub mod preferences;
pub mod sound;
pub mod video;
pub mod viewport;

#[cfg(target_os = "android")]
mod android;
