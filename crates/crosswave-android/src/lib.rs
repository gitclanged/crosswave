//! Android live wallpaper. Only the final hop to JNI and EGL needs the NDK.

pub mod sound;

#[cfg(target_os = "android")]
mod android;
