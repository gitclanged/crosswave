//! JNI exports for app.crosswave.Native. No JVM callbacks, global object
//! references or native addresses exposed to callers.
mod egl;
mod export;
mod fd;
mod gl;
mod renderer;

use crate::{
    import::{self, Issue, Progress},
    playback::{Frame, Playback},
    preferences,
    sound::{Ear, SNAPSHOT, Sound},
    viewport::Viewport,
};
use crosswave_core::{clock::LocalTime, settings::Settings};
use crosswave_scene::Scene;
use std::{
    cell::RefCell,
    ffi::{CString, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    ptr::null_mut,
    sync::{LazyLock, Mutex, MutexGuard},
    time::SystemTime,
};

type Object = *mut c_void;
type Env = *const *const Interface;
type Result<T> = std::result::Result<T, &'static str>;

// Indices in JNINativeInterface, including the four reserved entries. Use UTF-16
// throughout because Modified UTF-8 is not Rust UTF-8.
#[repr(C)]
struct Interface {
    before_strings: [*const c_void; 163],
    new_string: unsafe extern "system" fn(Env, *const u16, i32) -> Object,
    length: unsafe extern "system" fn(Env, Object) -> i32,
    before_array: [*const c_void; 6],
    array_length: unsafe extern "system" fn(Env, Object) -> i32,
    before_bytes: [*const c_void; 28],
    bytes: unsafe extern "system" fn(Env, Object, i32, i32, *mut u8),
    before_region: [*const c_void; 19],
    region: unsafe extern "system" fn(Env, Object, i32, i32, *mut u16),
}

fn read(env: Env, value: Object) -> Result<String> {
    if value.is_null() {
        return Err("Missing string");
    }
    // SAFETY: Each caller is a JNI entry point with a live local jstring.
    // Copy exactly its UTF-16 length before returning to the VM.
    unsafe {
        let len = ((**env).length)(env, value);
        if !(0..=65536).contains(&len) {
            return Err("String too long");
        }
        let mut units = vec![0u16; len as usize];
        ((**env).region)(env, value, 0, len, units.as_mut_ptr());
        String::from_utf16(&units).map_err(|_| "Invalid UTF-16")
    }
}

/// Copies the start of a byte array into `buffer` and returns that part.
fn bytes(env: Env, array: Object, count: i32, buffer: &mut [u8]) -> Result<&[u8]> {
    if array.is_null() {
        return Err("Missing array");
    }
    // SAFETY: Each caller is a JNI entry point with a live local jbyteArray. The
    // copy stays within both the array and the buffer, so it raises no exception.
    unsafe {
        let part = buffer.get_mut(..count.max(0) as usize).ok_or("Array too long")?;
        if count > ((**env).array_length)(env, array) {
            return Err("Array too short");
        }
        ((**env).bytes)(env, array, 0, part.len() as i32, part.as_mut_ptr());
        Ok(part)
    }
}

fn string(env: Env, text: String) -> Object {
    let units: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: NewString copies all units during the call and returns a local reference.
    unsafe { ((**env).new_string)(env, units.as_ptr(), units.len() as i32) }
}

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32;
}

fn boundary<T>(fallback: T, body: impl FnOnce() -> Result<T>) -> T {
    let error = match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(value)) => return value,
        Ok(Err(reason)) => reason,
        Err(_) => "Unexpected native error",
    };
    // Static diagnostic labels only. Never log file contents or shader listings.
    if let Ok(message) = CString::new(error) {
        // SAFETY: Both C strings live until the logger returns.
        unsafe {
            __android_log_write(6, c"Crosswave".as_ptr(), message.as_ptr());
        }
    }
    fallback
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_describe(env: Env, _: Object, text: Object) -> Object {
    boundary(null_mut(), || Ok(string(env, preferences::describe(&read(env, text)?))))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_canonical(env: Env, _: Object, text: Object) -> Object {
    boundary(null_mut(), || Ok(string(env, preferences::canonical(&read(env, text)?))))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_presets(
    env: Env,
    _: Object,
    file: Object,
    text: Object,
    action: i32,
    name: Object,
    new: Object,
) -> Object {
    boundary(null_mut(), || {
        let answer =
            preferences::presets(&read(env, file)?, &read(env, text)?, action, &read(env, name)?, &read(env, new)?);
        Ok(string(env, answer))
    })
}

fn progress() -> MutexGuard<'static, Progress> {
    static JOB: LazyLock<Mutex<Progress>> = LazyLock::new(Mutex::default);
    JOB.lock().unwrap_or_else(|e| e.into_inner())
}

fn cancelled() -> bool {
    progress().value() < 0
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_progress(_: Env, _: Object, action: i32) -> i32 {
    boundary(0, || {
        let mut job = progress();
        match action {
            1 => *job = Progress::default(),
            2 => job.cancel(),
            _ => {}
        }
        Ok(job.value())
    })
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_convert(
    env: Env,
    _: Object,
    descriptor: i32,
    dir: Object,
    cache: Object,
    free: i64,
) -> Object {
    boundary(null_mut(), || {
        let dir = read(env, dir)?;
        let cache = read(env, cache)?;
        let mut report = |n| progress().report(n);
        let result = fd::convert(descriptor, Path::new(&dir), Path::new(&cache), free.max(0) as u64, &mut report);
        let issue = if cancelled() { Some(Issue::Cancelled) } else { result.err() };
        Ok(string(env, issue.map_or("", Issue::message).to_owned()))
    })
}

/// Every picture of the process listens to the same sound.
fn sound() -> MutexGuard<'static, Sound> {
    static SOUND: LazyLock<Mutex<Sound>> = LazyLock::new(Mutex::default);
    SOUND.lock().unwrap_or_else(|e| e.into_inner())
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_hear(
    env: Env,
    _: Object,
    snapshot: Object,
    size: i32,
    rate: i32,
    nanos: i64,
    volume: f32,
) {
    boundary((), || {
        let mut buffer = [0; SNAPSHOT];
        let snapshot = bytes(env, snapshot, size, &mut buffer)?;
        sound().hear(snapshot, rate.max(0) as u32, nanos.max(0) as u64, volume);
        Ok(())
    })
}

#[derive(Default)]
struct Player {
    context: Option<egl::Context>,
    renderer: Option<renderer::Renderer>,
    scene: Option<Scene>,
    stamp: Option<(SystemTime, u64)>,
    view: Viewport,
    playback: Playback,
    ear: Ear,
    colours: i64,
}

thread_local! {
    static PLAYER: RefCell<Player> = RefCell::default();
}

impl Player {
    fn attach(&mut self, env: Env, surface: Object, pack: &Path) -> Result<i32> {
        let stamp = pack.metadata().ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp != self.stamp || (stamp.is_some() && self.scene.is_none()) {
            *self = Self::default();
            if stamp.is_some() {
                self.scene = import::load(pack).ok();
            }
            self.stamp = stamp;
        }
        if self.context.is_none() {
            self.context = Some(egl::Context::new(false)?)
        }
        self.context.as_mut().ok_or("Missing context")?.attach(env, surface)?;
        self.playback.stop();
        let Some(scene) = &mut self.scene else { return Ok(1) };
        if self.renderer.is_none() {
            self.renderer = Some(renderer::Renderer::new(scene)?)
        }
        Ok(0)
    }

    fn configure(&mut self, text: &str, saver: bool, hz: f32, width: i32, height: i32) -> Result<i32> {
        let settings = Settings::from_text(text).0;
        let scene = self.scene.as_mut().ok_or("Missing scene")?;
        self.view = Viewport::new(&settings, (width.max(1) as u32, height.max(1) as u32));
        scene.set_settings(&self.view.settings);
        self.ear.choose(&self.view.settings, saver, scene);
        self.playback.start(&settings, saver, hz);
        Ok(if saver && settings.pause_on_battery { -1 } else { settings.frame_rate_cap().unwrap_or(0) as i32 })
    }

    fn present(&self) -> Result<()> {
        self.context.as_ref().ok_or("No EGL context")?.present()
    }

    fn frame(&mut self, now: u64, date: u32, second: u32, sample: bool) -> Result<i64> {
        self.colours = 0;
        let (elapsed, next) = match self.playback.tick(now) {
            Frame::Sleep => return Ok(-1),
            Frame::Wait(delay) => return Ok(now.saturating_add(delay) as i64),
            Frame::Draw { elapsed_ns, next_ns } => (elapsed_ns, next_ns),
        };
        let local = LocalTime::new(date / 10000, (date / 100) % 100, date % 100, second as f32 / 3600.);
        let scene = self.scene.as_mut().ok_or("Missing scene")?;
        let seconds = elapsed as f32 / 1e9;
        if self.ear.listens() {
            self.ear.hear(&sound());
            self.ear.follow(seconds, &self.view.settings, scene);
        }
        scene.advance(seconds, local);
        self.renderer.as_mut().ok_or("Missing renderer")?.draw(scene, &self.view)?;
        if sample {
            self.colours = renderer::colours(self.view.size)
        }
        self.present()?;
        Ok(next.map_or(-1, |delay| now.saturating_add(delay) as i64))
    }

    fn hide(&mut self) {
        self.playback.stop();
        if let (Some(renderer), Some(scene)) = (&mut self.renderer, &mut self.scene) {
            renderer.release_targets();
            scene.forget_textures();
            self.ear.close(scene);
        }
        if let Some(context) = &mut self.context {
            context.detach()
        }
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_attach(env: Env, _: Object, surface: Object, pack: Object) -> i32 {
    boundary(-1, || PLAYER.with_borrow_mut(|p| p.attach(env, surface, Path::new(&read(env, pack)?))))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_configure(
    env: Env,
    _: Object,
    text: Object,
    saver: u8,
    hz: f32,
    w: i32,
    h: i32,
) -> i32 {
    boundary(-1, || PLAYER.with_borrow_mut(|p| p.configure(&read(env, text)?, saver != 0, hz, w, h)))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_listens(_: Env, _: Object) -> u8 {
    boundary(0, || PLAYER.with_borrow(|p| Ok(p.ear.listens().into())))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_frame(
    _: Env,
    _: Object,
    nanos: i64,
    date: i32,
    second: i32,
    sample: u8,
) -> i64 {
    boundary(-2, || PLAYER.with_borrow_mut(|p| p.frame(nanos as u64, date as u32, second as u32, sample != 0)))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_colours(_: Env, _: Object) -> i64 {
    boundary(0, || PLAYER.with_borrow(|p| Ok(p.colours)))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_present(_: Env, _: Object) -> u8 {
    boundary(0, || PLAYER.with_borrow(|p| p.present().map(|_| 1)))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_detach(_: Env, _: Object, finish: u8) {
    boundary((), || {
        PLAYER.with_borrow_mut(|p| {
            if finish != 0 {
                *p = Player::default()
            } else {
                p.hide()
            }
            Ok(())
        })
    })
}
