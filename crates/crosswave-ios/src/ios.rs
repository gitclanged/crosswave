//! The functions of `include/crosswave.h`, which says how to call them.
use crosswave_core::{clock::LocalTime, settings::Settings};
use crosswave_gles::{
    import::{self, Issue, Progress},
    playback::{Frame, Playback},
    renderer::Renderer,
    viewport::Viewport,
};
use crosswave_scene::Scene;
use std::{
    ffi::{CStr, CString, c_char},
    fs::File,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    ptr::null_mut,
    sync::{LazyLock, Mutex, MutexGuard},
    time::SystemTime,
};

type Result<T> = std::result::Result<T, &'static str>;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}

/// What went wrong last. People without a Mac cannot read the phone's log, so the app shows this.
static ERROR: Mutex<String> = Mutex::new(String::new());

fn log(message: &str) {
    let mut error = lock(&ERROR);
    if !error.is_empty() {
        error.push('\n');
    }
    error.push_str(message);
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

/// # Safety
/// `text` is null or a C string that lives as long as the result is in use.
unsafe fn read<'a>(text: *const c_char) -> Result<&'a str> {
    if text.is_null() {
        return Err("Missing string");
    }
    // SAFETY: Not null, and the caller promises the rest.
    unsafe { CStr::from_ptr(text) }.to_str().map_err(|_| "Invalid UTF-8")
}

fn string(text: &str) -> *mut c_char {
    CString::new(text).map_or(null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
extern "C" fn crosswave_error() -> *mut c_char {
    boundary(null_mut(), || Ok(string(&std::mem::take(&mut *lock(&ERROR)))))
}

/// # Safety
/// `text` is null or comes from one of these functions, and is not used again.
#[unsafe(no_mangle)]
unsafe extern "C" fn crosswave_string_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: `string` made it with `into_raw`, and the caller gives it back only once.
        drop(unsafe { CString::from_raw(text) });
    }
}

fn progress() -> MutexGuard<'static, Progress> {
    static JOB: LazyLock<Mutex<Progress>> = LazyLock::new(Mutex::default);
    lock(&JOB)
}

#[unsafe(no_mangle)]
extern "C" fn crosswave_progress(action: i32) -> i32 {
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

/// # Safety
/// Both are null or C strings that live until this returns.
#[unsafe(no_mangle)]
unsafe extern "C" fn crosswave_import(update: *const c_char, folder: *const c_char) -> *mut c_char {
    let failed = string("The update couldn’t be read. Try a local copy.");
    let answer = boundary(None, || {
        // SAFETY: The caller promises it.
        let (update, folder) = unsafe { (read(update)?, read(folder)?) };
        let result = File::open(update)
            .map_err(Issue::from)
            .and_then(|mut file| import::install(Path::new(folder), &mut file, &mut |n| progress().report(n)));
        let issue = if progress().value() < 0 { Some(Issue::Cancelled) } else { result.err() };
        Ok(Some(string(issue.map_or("", Issue::message))))
    });
    match answer {
        Some(answer) => {
            // SAFETY: It was made above, and nobody else has it.
            unsafe { crosswave_string_free(failed) };
            answer
        }
        None => failed,
    }
}

pub struct Player {
    renderer: Renderer,
    scene: Scene,
    view: Viewport,
    playback: Playback,
    /// Since when nothing is drawn. Nothing before the first image.
    hidden: Option<SystemTime>,
}

impl Player {
    fn new(pack: &Path) -> Result<Self> {
        let mut scene = import::load(pack).map_err(Issue::message)?;
        let renderer = Renderer::new(&mut scene, log)?;
        // The fade at the start is for a wallpaper. Here it would hide for seconds what one wants to see.
        scene.wake(f32::INFINITY);
        Ok(Self { renderer, scene, view: Viewport::default(), playback: Playback::default(), hidden: None })
    }

    fn start(&mut self, settings: &str, saver: bool, size: (u32, u32)) {
        let settings = Settings::from_text(settings).0;
        self.view = Viewport::new(&settings, size);
        self.scene.set_settings(&self.view.settings);
        if let Some(since) = self.hidden.take() {
            self.scene.wake(since.elapsed().map_or(0.0, |time| time.as_secs_f32()));
        }
        self.playback.start(&settings, saver);
    }

    fn stop(&mut self) {
        self.playback.stop();
        self.hidden.get_or_insert_with(SystemTime::now);
    }

    fn draw(&mut self, framebuffer: u32, now: u64, time: LocalTime, hz: f32) -> Result<bool> {
        let Frame::Draw { elapsed_ns, .. } = self.playback.tick(now, hz) else { return Ok(false) };
        let seconds = elapsed_ns as f32 / 1e9;
        self.scene.advance(seconds, time);
        self.renderer.draw_to(&mut self.scene, &self.view, framebuffer)?;
        self.playback.rest(self.scene.is_calm(), seconds);
        Ok(true)
    }
}

/// The app loads a player on one thread and then uses it on another.
const _: () = {
    const fn moves_between_threads<T: Send>() {}
    moves_between_threads::<Player>()
};

/// # Safety
/// `pack` is null or a C string that lives until this returns. A context for OpenGL ES 3 is current.
#[unsafe(no_mangle)]
unsafe extern "C" fn crosswave_player_new(pack: *const c_char) -> *mut Player {
    boundary(null_mut(), || {
        // SAFETY: The caller promises it.
        let pack = unsafe { read(pack)? };
        Ok(Box::into_raw(Box::new(Player::new(Path::new(pack))?)))
    })
}

/// # Safety
/// `player` is null or comes from `crosswave_player_new`, and no other thread uses it. `settings` is null or a C string.
#[unsafe(no_mangle)]
unsafe extern "C" fn crosswave_player_start(
    player: *mut Player,
    settings: *const c_char,
    saver: bool,
    width: i32,
    height: i32,
) {
    boundary((), || {
        // SAFETY: The caller promises both.
        let (player, settings) = unsafe { (player.as_mut().ok_or("Missing player")?, read(settings)?) };
        player.start(settings, saver, (width.max(1) as u32, height.max(1) as u32));
        Ok(())
    })
}

/// # Safety
/// As for `crosswave_player_start`. The context from `crosswave_player_new` is current.
#[unsafe(no_mangle)]
unsafe extern "C" fn crosswave_player_draw(
    player: *mut Player,
    framebuffer: u32,
    nanos: u64,
    date: i32,
    second: i32,
    hz: f32,
) -> i32 {
    boundary(-1, || {
        // SAFETY: The caller promises it.
        let player = unsafe { player.as_mut() }.ok_or("Missing player")?;
        let date = date.max(0) as u32;
        let (month, day) = ((date / 100 % 100).clamp(1, 12), (date % 100).clamp(1, 31));
        let time = LocalTime::new(date / 10000, month, day, second as f32 / 3600.0);
        player.draw(framebuffer, nanos, time, hz).map(i32::from)
    })
}

/// # Safety
/// As for `crosswave_player_start`.
#[unsafe(no_mangle)]
unsafe extern "C" fn crosswave_player_stop(player: *mut Player) {
    boundary((), || {
        // SAFETY: The caller promises it.
        unsafe { player.as_mut() }.ok_or("Missing player")?.stop();
        Ok(())
    })
}

/// # Safety
/// As for `crosswave_player_start`, and nobody uses `player` again.
#[unsafe(no_mangle)]
unsafe extern "C" fn crosswave_player_free(player: *mut Player) {
    if !player.is_null() {
        boundary((), || {
            // SAFETY: It came from `Box::into_raw`, and the caller gives it back only once.
            drop(unsafe { Box::from_raw(player) });
            Ok(())
        })
    }
}
