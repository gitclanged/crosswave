//! JNI exports for app.crosswave.Native. No JVM callbacks, global object
//! references or native addresses exposed to callers.
mod egl;
mod export;
mod fd;

use crate::sound::{Ear, SNAPSHOT, Sound};
use crosswave_core::{
    clock::LocalTime,
    cover::{SIDE, extract},
    settings::{Rgb, Settings},
};
use crosswave_gles::{
    import::{self, Issue, Progress},
    playback::{Frame, Playback},
    preferences, renderer,
    viewport::Viewport,
};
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
    let length = usize::try_from(count).map_err(|_| "Negative length")?;
    let part = buffer.get_mut(..length).ok_or("Array too long")?;
    // SAFETY: Each caller is a JNI entry point with a live local jbyteArray. The
    // copy stays within both the array and the buffer, so it raises no exception.
    unsafe {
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
    log(error);
    fallback
}

/// For short diagnostic messages. Never log file contents or shader listings.
fn log(message: &str) {
    if let Ok(message) = CString::new(message) {
        // SAFETY: Both C strings live until the logger returns.
        unsafe {
            __android_log_write(6, c"Crosswave".as_ptr(), message.as_ptr());
        }
    }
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
extern "system" fn Java_app_crosswave_Native_clean(env: Env, _: Object, name: Object) -> Object {
    boundary(null_mut(), || Ok(string(env, preferences::clean(&read(env, name)?))))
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

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_player(_: Env, _: Object, playing: u8) {
    boundary((), || {
        sound().playing = playing != 0;
        Ok(())
    })
}

/// Straight RGBA in rows, or null for a song without a cover.
#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_cover(env: Env, _: Object, rgba: Object, width: i32, height: i32) {
    boundary((), || {
        let cover = if rgba.is_null() {
            None
        } else {
            if width <= 0 || height <= 0 {
                return Err("Empty album art");
            }
            let mut buffer = [0; SIDE * SIDE * 4];
            let count = width.checked_mul(height).and_then(|n| n.checked_mul(4)).ok_or("Album art too large")?;
            extract(bytes(env, rgba, count, &mut buffer)?, width as usize, height as usize)
        };
        sound().show(cover);
        Ok(())
    })
}

/// What [`Player::attach`] answers.
const READY: i32 = 0;
const NO_PACK: i32 = 1;
const TOO_WEAK: i32 = 2;

#[derive(Default)]
struct Player {
    context: Option<egl::Context>,
    renderer: Option<renderer::Renderer>,
    scene: Option<Scene>,
    /// Whether the scene has had no settings yet.
    fresh: bool,
    stamp: Option<(SystemTime, u64)>,
    view: Viewport,
    playback: Playback,
    ear: Ear,
}

thread_local! {
    static PLAYER: RefCell<Player> = RefCell::default();
}

/// From `Native.kt`: year, month and day as digits, and the second of the day.
fn local(date: i32, second: i32) -> LocalTime {
    let date = date.max(0) as u32;
    LocalTime::new(date / 10000, (date / 100 % 100).clamp(1, 12), (date % 100).clamp(1, 31), second as f32 / 3600.)
}

/// As Android writes colours.
fn argb(colour: Rgb) -> u32 {
    let [r, g, b] = colour.0.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    u32::from_be_bytes([255, r, g, b])
}

impl Player {
    fn attach(&mut self, env: Env, surface: Object, pack: &Path) -> Result<i32> {
        let stamp = pack.metadata().ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp != self.stamp || (stamp.is_some() && self.scene.is_none()) {
            *self = Self::default();
            if stamp.is_some() {
                self.scene = import::load(pack).ok();
                self.fresh = true;
            }
            self.stamp = stamp;
        }
        if self.context.is_none() {
            self.context = Some(egl::Context::new(false)?)
        }
        self.context.as_mut().ok_or("Missing context")?.attach(env, surface)?;
        self.playback.stop();
        let Some(scene) = &mut self.scene else { return Ok(NO_PACK) };
        if self.renderer.is_none() {
            self.renderer = match renderer::Renderer::new(scene, log) {
                Err(renderer::TOO_SMALL) => {
                    log(renderer::TOO_SMALL);
                    return Ok(TOO_WEAK);
                }
                renderer => Some(renderer?),
            };
        }
        Ok(READY)
    }

    /// `app`: for the preview in the app. It would repeat the start-up fade whenever the app opens, and hide for seconds what
    /// one wants to see. There, only turning the fade on plays it.
    fn configure(&mut self, text: &str, saver: bool, app: bool, width: i32, height: i32) -> Result<()> {
        let settings = Settings::from_text(text).0;
        let scene = self.scene.as_mut().ok_or("Missing scene")?;
        self.view = Viewport::new(&settings, (width.max(1) as u32, height.max(1) as u32));
        scene.set_settings(&self.view.settings);
        if std::mem::take(&mut self.fresh) && app {
            scene.wake(f32::INFINITY);
        }
        self.ear.choose(&self.view.settings, saver, scene);
        self.playback.start(&settings, saver);
        Ok(())
    }

    /// Before the first image after `hidden` seconds. `playing`: whether something plays at this moment.
    fn wake(&mut self, hidden: f32, playing: bool) -> Result<()> {
        let scene = self.scene.as_mut().ok_or("Missing scene")?;
        self.ear.wake(hidden, playing, &mut sound(), scene);
        Ok(())
    }

    fn present(&self) -> Result<()> {
        self.context.as_ref().ok_or("No EGL context")?.present()
    }

    fn frame(&mut self, now: u64, time: LocalTime, hz: f32) -> Result<i64> {
        let (elapsed, next) = match self.playback.tick(now, hz) {
            Frame::Sleep => return Ok(-1),
            Frame::Wait(delay) => return Ok(now.saturating_add(delay) as i64),
            Frame::Draw { elapsed_ns, next_ns } => (elapsed_ns, next_ns),
        };
        let scene = self.scene.as_mut().ok_or("Missing scene")?;
        let seconds = elapsed as f32 / 1e9;
        if next.is_none() {
            // A fade could never end in a picture that stands still.
            scene.wake(f32::INFINITY);
        }
        if self.ear.listens() {
            {
                let sound = sound();
                self.ear.hear(&sound);
                self.ear.look(&sound, scene);
            }
            self.ear.follow(seconds, &self.view.settings, scene);
        }
        scene.advance(seconds, time);
        self.renderer.as_mut().ok_or("Missing renderer")?.draw(scene, &self.view)?;
        self.playback.rest(scene.is_calm(), seconds);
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
    app: u8,
    w: i32,
    h: i32,
) -> u8 {
    boundary(0, || {
        PLAYER.with_borrow_mut(|p| p.configure(&read(env, text)?, saver != 0, app != 0, w, h))?;
        Ok(1)
    })
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_wake(_: Env, _: Object, hidden: f32, playing: u8) {
    boundary((), || PLAYER.with_borrow_mut(|p| p.wake(hidden.max(0.0), playing != 0)))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_rate(_: Env, _: Object) -> f32 {
    boundary(0.0, || PLAYER.with_borrow(|p| Ok(p.playback.rate())))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_listens(_: Env, _: Object) -> u8 {
    boundary(0, || PLAYER.with_borrow(|p| Ok(p.ear.listens().into())))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_covers(_: Env, _: Object) -> u8 {
    boundary(0, || PLAYER.with_borrow(|p| Ok((p.ear.listens() && p.view.settings.use_cover()).into())))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_frame(
    _: Env,
    _: Object,
    nanos: i64,
    date: i32,
    second: i32,
    hz: f32,
) -> i64 {
    boundary(-2, || PLAYER.with_borrow_mut(|p| p.frame(nanos.max(0) as u64, local(date, second), hz)))
}

/// The background's colours at the top and the bottom while no music changes them, or 0 if there is no scene.
#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_colours(_: Env, _: Object, date: i32, second: i32) -> i64 {
    boundary(0, || {
        PLAYER.with_borrow(|p| {
            let colours =
                p.scene.as_ref().map(|scene| scene.background_colours_for(local(date, second), p.view.size).map(argb));
            Ok(colours.map_or(0, |[top, bottom]| (i64::from(top) << 32) | i64::from(bottom)))
        })
    })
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
