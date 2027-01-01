//! One ES context per render looper. The process shares the EGL display with
//! other engines and, for the in-app preview, Android's own UI renderer.
use super::{Env, Object, Result};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::OnceLock,
};

type Handle = *mut c_void;

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: Env, surface: Object) -> Handle;
    fn ANativeWindow_release(window: Handle);
}

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetDisplay(native: Handle) -> Handle;
    fn eglInitialize(display: Handle, major: *mut i32, minor: *mut i32) -> u32;
    fn eglChooseConfig(display: Handle, attribs: *const i32, configs: *mut Handle, size: i32, num: *mut i32) -> u32;
    fn eglCreateContext(display: Handle, config: Handle, share: Handle, attribs: *const i32) -> Handle;
    fn eglCreateWindowSurface(display: Handle, config: Handle, window: Handle, attribs: *const i32) -> Handle;
    fn eglMakeCurrent(display: Handle, draw: Handle, read: Handle, context: Handle) -> u32;
    fn eglDestroyContext(display: Handle, context: Handle) -> u32;
    fn eglDestroySurface(display: Handle, surface: Handle) -> u32;
    fn eglSwapInterval(display: Handle, interval: i32) -> u32;
    fn eglSwapBuffers(display: Handle, surface: Handle) -> u32;
}

const END: i32 = 0x3038;
const ES_VERSION: i32 = 0x3098;
// Window, OpenGL ES 3, 8-bit RGBA. No depth, stencil or multisampling requested.
const RECORDABLE_ANDROID: i32 = 0x3142;

fn display() -> Result<Handle> {
    static DISPLAY: OnceLock<usize> = OnceLock::new();
    // SAFETY: The default display is process-wide, initialized before sharing,
    // and lives until process teardown. eglTerminate would affect other users.
    let address = *DISPLAY.get_or_init(|| unsafe {
        let d = eglGetDisplay(null_mut());
        if d.is_null() || eglInitialize(d, null_mut(), null_mut()) == 0 { 0 } else { d as usize }
    });
    if address == 0 { Err("EGL initialization failed") } else { Ok(address as Handle) }
}

pub(super) struct Context {
    display: Handle,
    config: Handle,
    context: Handle,
    window: Handle,
    surface: Handle,
    recordable: bool,
}

impl Context {
    pub fn new(recordable: bool) -> Result<Self> {
        let display = display()?;
        // Only require EGL_RECORDABLE_ANDROID for the encoder's input surface.
        let extra = if recordable { RECORDABLE_ANDROID } else { END };
        let attributes = [0x3033, 4, 0x3040, 0x40, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, extra, 1, END];
        let mut config = null_mut();
        let mut count = 0;
        // SAFETY: Attribute lists are terminated. Both outputs hold a single entry.
        unsafe {
            if eglChooseConfig(display, attributes.as_ptr(), &mut config, 1, &mut count) == 0 || count != 1 {
                return Err("No ES 3 window configuration");
            }
            let context = eglCreateContext(display, config, null_mut(), [ES_VERSION, 3, END].as_ptr());
            if context.is_null() {
                return Err("EGL context creation failed");
            }
            Ok(Self { display, config, context, window: null_mut(), surface: null_mut(), recordable })
        }
    }

    pub fn attach(&mut self, env: Env, surface: Object) -> Result<()> {
        self.detach();
        // SAFETY: Called inside the Surface JNI method on its original thread.
        // Retain only the acquired ANativeWindow reference, never a local jobject.
        unsafe {
            self.window = ANativeWindow_fromSurface(env, surface);
            if self.window.is_null() {
                return Err("Surface unavailable");
            }
            self.surface = eglCreateWindowSurface(self.display, self.config, self.window, null());
            if self.surface.is_null() || eglMakeCurrent(self.display, self.surface, self.surface, self.context) == 0 {
                self.detach();
                return Err("EGL surface creation failed");
            }
            eglSwapInterval(self.display, i32::from(!self.recordable));
        }
        Ok(())
    }

    pub fn present(&self) -> Result<()> {
        // SAFETY: All swaps and destruction are serialized on this looper.
        if self.surface.is_null() || unsafe { eglSwapBuffers(self.display, self.surface) } == 0 {
            Err("EGL swap failed")
        } else {
            Ok(())
        }
    }

    pub fn detach(&mut self) {
        // SAFETY: This thread alone owns the surface, context and acquired window.
        unsafe {
            if !self.surface.is_null() {
                eglMakeCurrent(self.display, null_mut(), null_mut(), null_mut());
                eglDestroySurface(self.display, self.surface);
                self.surface = null_mut();
            }
            if !self.window.is_null() {
                ANativeWindow_release(self.window);
                self.window = null_mut();
            }
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        self.detach();
        // SAFETY: The last owner drops this context on the creating thread.
        unsafe {
            eglDestroyContext(self.display, self.context);
        }
    }
}
