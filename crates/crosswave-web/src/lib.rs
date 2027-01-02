//! The scene behind a plain C interface, which `wallpaper-engine/crosswave.js` calls.
//!
//! The page copies text and bytes into a buffer from [`buffer`]. Results are addresses in the module's memory that stay
//! valid until the next call.

use std::cell::RefCell;
use std::fmt::Write as _;

use crosswave_assets::{Assets, lock};
use crosswave_core::clock::LocalTime;
use crosswave_core::cover::{self, Palette};
use crosswave_core::music::Analyser;
use crosswave_core::presets::{CHOICE, Presets};
use crosswave_core::settings::Settings;
use crosswave_scene::pass::{Blend, Draw, Filter, Format, Frame, Language, Output, Size, Source, Stage, Wrap};
use crosswave_scene::{Scene, View};

/// What a copy of somebody's wallpaper says instead of drawing the wave.
const ELSEWHERE: &str = "This is somebody’s personal copy of Crosswave, and it only runs in the folder that it was made \
                         for. You can make your own for free: github.com/gitclanged/crosswave. If this is yours and \
                         you have moved it, make it again.";

#[derive(Default)]
struct State {
    input: Vec<u8>,
    /// The answer of the last call that returns text.
    text: String,
    /// The folder of the page.
    place: String,
    /// What Wallpaper Engine's panel says.
    own: Settings,
    presets: Presets,
    /// The saved preset that is chosen there.
    worn: Option<String>,
    /// The result of both.
    settings: Settings,
    music: Analyser,
    cover: Option<Palette>,
    playing: bool,
    spectrum: Vec<f32>,
    scene: Option<Scene>,
    frame: Frame,
    commands: Vec<u32>,
}

impl State {
    fn size_of(&self, texture: usize, width: u32, height: u32) -> (u32, u32) {
        let view = View { output: 0, width, height, settings: &self.settings };
        self.scene.as_ref().and_then(|s| s.textures().get(texture)).map_or((1, 1), |t| view.size_of(t.size))
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(f)
}

/// A buffer of `len` bytes for the input of the next call.
#[unsafe(no_mangle)]
pub extern "C" fn buffer(len: usize) -> *mut u8 {
    with(|s| {
        s.input.clear();
        s.input.resize(len, 0);
        s.input.as_mut_ptr()
    })
}

/// Address of the text that the last call left. Its length is [`text_len`].
#[unsafe(no_mangle)]
pub extern "C" fn text() -> *const u8 {
    with(|s| s.text.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn text_len() -> usize {
    with(|s| s.text.len())
}

/// Takes the page's address. The pack is locked for its folder.
#[unsafe(no_mangle)]
pub extern "C" fn place() {
    with(|s| s.place = lock::folder_of_page(&String::from_utf8_lossy(&s.input)));
}

/// Takes the user's saved presets, in the form of the app's `presets.ini`.
#[unsafe(no_mangle)]
pub extern "C" fn presets() {
    with(|s| s.presets = Presets::from_text(&String::from_utf8_lossy(&s.input)).0);
}

/// Starts the scene with the locked asset pack in the buffer. After a failure, the text says why, for people.
#[unsafe(no_mangle)]
pub extern "C" fn start() -> bool {
    with(|s| {
        // No copy from the Workshop draws a wave, whoever made a key for it.
        let pack = if lock::from_workshop(&s.place) { None } else { lock::unlock(&s.input, &s.place) };
        s.input = Vec::new();
        let broken = |e: &dyn std::fmt::Display| format!("Crosswave cannot draw the wave. {e}");
        let scene = pack
            .ok_or_else(|| ELSEWHERE.to_owned())
            .and_then(|pack| Assets::from_bytes(&pack).map_err(|e| broken(&e)))
            .and_then(|assets| Scene::new(&assets, Language::Glsl).map_err(|e| broken(&e)));
        match scene {
            Ok(mut scene) => {
                scene.set_settings(&s.settings);
                scene.set_playing(s.playing);
                s.scene = Some(scene);
                true
            }
            Err(reason) => {
                s.text = reason;
                false
            }
        }
    })
}

/// Leaves a JSON description of the programs in the text.
#[unsafe(no_mangle)]
pub extern "C" fn programs() {
    with(|s| s.text = s.scene.as_ref().map(describe_programs).unwrap_or_default());
}

/// Leaves a JSON description of the textures in the text.
#[unsafe(no_mangle)]
pub extern "C" fn textures() {
    with(|s| s.text = s.scene.as_ref().map(describe_textures).unwrap_or_default());
}

/// Width of a texture without a fixed size, for a canvas of this size.
#[unsafe(no_mangle)]
pub extern "C" fn texture_width(texture: usize, width: u32, height: u32) -> u32 {
    with(|s| s.size_of(texture, width, height).0)
}

#[unsafe(no_mangle)]
pub extern "C" fn texture_height(texture: usize, width: u32, height: u32) -> u32 {
    with(|s| s.size_of(texture, width, height).1)
}

/// Makes the next image draw and upload everything again, for a page that has created new textures.
#[unsafe(no_mangle)]
pub extern "C" fn forget_textures() {
    with(|s| {
        if let Some(scene) = &mut s.scene {
            scene.forget_textures();
        }
    });
}

/// Changes a setting. The buffer holds `key=value`.
#[unsafe(no_mangle)]
pub extern "C" fn set() -> bool {
    with(|s| {
        let change = String::from_utf8_lossy(&s.input);
        let Some((key, value)) = change.split_once('=') else { return false };
        let was_enabled = s.settings.music_enabled;
        let saved = value.strip_prefix(CHOICE).filter(|_| key == "music_mode");
        let known = match saved {
            Some(name) => s.presets.taken(name).is_some(),
            None => s.own.set(key, value).is_ok(),
        };
        if key == "music_mode" && known {
            s.worn = saved.map(str::to_owned);
        }
        let worn = s.worn.as_ref().and_then(|name| s.presets.wear(name, &s.own));
        s.settings = worn.unwrap_or_else(|| s.own.clone());
        if was_enabled && !s.settings.music_enabled {
            s.music = Analyser::default();
        }
        if !s.settings.use_cover() {
            s.cover = None;
        }
        if let Some(scene) = s.scene.as_mut().filter(|_| known) {
            scene.set_settings(&s.settings);
        }
        known
    })
}

/// Value of a setting as text.
#[unsafe(no_mangle)]
pub extern "C" fn get() -> bool {
    with(|s| {
        let value = s.own.get(&String::from_utf8_lossy(&s.input));
        let known = value.is_some();
        s.text = value.unwrap_or_default();
        known
    })
}

/// The page checks after a settings change, so disabled callbacks need no Wasm calls.
#[unsafe(no_mangle)]
pub extern "C" fn music_enabled() -> bool {
    with(|s| s.settings.music_enabled)
}

/// Zero tells the page to skip decoding altogether.
#[unsafe(no_mangle)]
pub extern "C" fn cover_side() -> usize {
    with(|s| if s.settings.use_cover() { cover::SIDE } else { 0 })
}

/// A thumbnail, a row of fallback colours or no pixels at all. Keep only the palette across pauses.
#[unsafe(no_mangle)]
pub extern "C" fn thumbnail(width: usize, height: usize, playing: bool) {
    with(|s| {
        if s.settings.use_cover() {
            s.cover = cover::extract(&s.input, width, height);
        }
        s.input.fill(0);
        s.input.clear();
    });
    playback(playing);
}

#[unsafe(no_mangle)]
pub extern "C" fn playback(playing: bool) {
    with(|s| {
        if let Some(scene) = &mut s.scene {
            scene.set_cover(if playing { s.cover } else { None });
        }
    });
}

/// Whether a player is playing, if Wallpaper Engine tells. Then a quiet part of a song keeps its colours.
#[unsafe(no_mangle)]
pub extern "C" fn plays(playing: bool) {
    with(|s| {
        s.playing = playing;
        if let Some(scene) = &mut s.scene {
            scene.set_playing(playing);
        }
    });
}

/// Aligned storage for the next Wallpaper Engine callback, separate from the settings buffer.
#[unsafe(no_mangle)]
pub extern "C" fn audio_buffer() -> *mut f32 {
    with(|s| {
        s.spectrum.resize(128, 0.0);
        s.spectrum.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn audio(seconds: f32) {
    with(|s| {
        if s.settings.music_enabled {
            s.music.spectrum(&s.spectrum, seconds);
        }
        s.spectrum.fill(0.0);
    });
}

/// A pause freezes the display clock. Do not replay an old beat on resume.
#[unsafe(no_mangle)]
pub extern "C" fn pause_audio() {
    with(|s| s.music.pause());
}

#[unsafe(no_mangle)]
pub extern "C" fn advance(seconds: f32, year: u32, month: u32, day: u32, hour: f32) {
    with(|s| {
        if let Some(scene) = &mut s.scene {
            if s.settings.music_enabled {
                let levels = s.music.follow(seconds, &s.settings);
                scene.set_sound(levels, &s.music);
            }
            scene.advance(seconds, LocalTime::new(year, month, day, hour));
        }
    });
}

/// Draws one image of this size. Returns the address of the commands, which `crosswave.js` reads in the same order.
#[unsafe(no_mangle)]
pub extern "C" fn frame(width: u32, height: u32) -> *const u32 {
    with(|s| {
        let State { scene: Some(scene), settings, commands, frame, .. } = s else { return std::ptr::null() };
        *frame = scene.frame(&View { output: 0, width, height, settings });
        commands.clear();
        commands.push(frame.uploads.len() as u32);
        for upload in &frame.uploads {
            commands.extend([upload.texture as u32, upload.data.as_ptr() as usize as u32, upload.data.len() as u32]);
        }
        commands.push(frame.passes.len() as u32);
        for pass in &frame.passes {
            let output = match pass.output {
                Output::Screen => u32::MAX,
                Output::Texture(id) => id as u32,
            };
            let clear = pass.clear.unwrap_or_default().map(f32::to_bits);
            let (shape, a, b) = match pass.draw {
                Draw::FullScreen => (0, 3, 0),
                Draw::Grid { columns, rows } => (1, columns, rows),
                Draw::Quads { count } => (2, count, 0),
            };
            commands.extend([pass.program as u32, output, pass.clear.is_some().into()]);
            commands.extend(clear);
            commands.extend([(pass.blend == Blend::Add).into(), shape, a, b, pass.uniforms.as_ptr() as usize as u32]);
            commands.extend(pass.textures.iter().map(|&id| id as u32));
        }
        commands.as_ptr()
    })
}

fn describe_programs(scene: &Scene) -> String {
    let mut out = String::from("[");
    for (i, p) in scene.programs().iter().enumerate() {
        out += if i > 0 { "," } else { "" };
        let _ = write!(out, "{{\"name\":{:?},\"vertex\":", p.name);
        quote(&mut out, &p.vertex);
        out += ",\"fragment\":";
        quote(&mut out, &p.fragment);
        let blocks: Vec<_> = p.blocks.iter().map(|b| format!("[{:?},{}]", b.name, b.len)).collect();
        // WebGL counts both stages together. The vertex stage's units start at 16 to keep them apart.
        let unit = |t: &crosswave_scene::pass::TextureSlot| t.unit + if t.stage == Stage::Vertex { 16 } else { 0 };
        let textures: Vec<_> = p.textures.iter().map(|t| format!("[{:?},{}]", t.name, unit(t))).collect();
        let _ = write!(out, ",\"blocks\":[{}],\"textures\":[{}]}}", blocks.join(","), textures.join(","));
    }
    out + "]"
}

/// The data of fixed textures is given by address.
fn describe_textures(scene: &Scene) -> String {
    let mut out = String::from("[");
    for (i, t) in scene.textures().iter().enumerate() {
        out += if i > 0 { "," } else { "" };
        let size = match t.size {
            Size::Fixed(w, h) => format!("[{w},{h}]"),
            Size::Wave | Size::Afterglow => String::from("null"),
        };
        let format = match t.format {
            Format::R8 => "R8",
            Format::Rg8 => "RG8",
            Format::Rgba8 => "RGBA8",
            Format::Rg16F => "RG16F",
            Format::Rgba16F => "RGBA16F",
            Format::Rgba32F => "RGBA32F",
        };
        let filter = match t.filter {
            Filter::Nearest => "nearest",
            Filter::Linear => "linear",
            Filter::Mipmaps => "mipmaps",
        };
        let wrap = match t.wrap {
            Wrap::Clamp => "CLAMP_TO_EDGE",
            Wrap::Repeat => "REPEAT",
            Wrap::Mirror => "MIRRORED_REPEAT",
        };
        let levels = match &t.source {
            Source::Fixed(levels) => {
                levels.iter().map(|l| format!("[{},{}]", l.as_ptr() as usize, l.len())).collect::<Vec<_>>().join(",")
            }
            Source::Uploaded | Source::Drawn => String::new(),
        };
        let drawn = matches!(t.source, Source::Drawn);
        let _ = write!(
            out,
            "{{\"name\":{:?},\"size\":{size},\"format\":\"{format}\",\"filter\":\"{filter}\",\"wrap\":\"{wrap}\",\
             \"levels\":[{levels}],\"drawn\":{drawn}}}",
            t.name
        );
    }
    out + "]"
}

fn quote(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crosswave_core::music::Levels;

    fn give(text: &[u8]) {
        buffer(text.len());
        with(|s| s.input.copy_from_slice(text));
    }

    fn change(text: &str) -> bool {
        give(text.as_bytes());
        set()
    }

    #[test]
    fn a_saved_preset_lies_over_the_panel_and_leaves_it_as_it_was() {
        give("[Büro <1>]\nmusic_form = voices\nmusic_strength = 1.5\n".as_bytes());
        presets();
        assert!(change("music_mode=manual") && change("music_form=spectrum") && change("music_strength=0.5"));
        assert!(change("music_mode=saved:Büro <1>") && change("music_enabled=true"));
        let now = || with(|s| (s.settings.get("music_form").unwrap(), s.settings.music_strength));
        assert_eq!(now(), ("voices".to_owned(), 0.75));
        // The panel goes on: some of it counts at once, and the rest as soon as the preset is gone.
        assert!(change("music_strength=1") && change("music_form=wave") && change("wave_speed=2"));
        assert_eq!(now(), ("voices".to_owned(), 1.5));
        assert!(with(|s| s.settings.music_enabled && s.settings.wave_speed == 2.0));
        // A preset that is not there any more changes nothing.
        assert!(!change("music_mode=saved:Gone"));
        assert_eq!(now().0, "voices");
        assert!(change("music_mode=manual"));
        assert_eq!(now(), ("wave".to_owned(), 1.0));
        with(|s| *s = State::default());
    }

    #[test]
    fn a_copy_in_another_folder_says_so() {
        let home = "file:///C:/Steam/projects/myprojects/crosswave-export/index.html";
        let shop = "file:///C:/Steam/steamapps/workshop/content/431960/1/index.html";
        let dice = lock::Dice { salt: [1; 16], key: [2; 20] };
        let locked = lock::lock(b"no pack", &[home, shop].map(lock::folder_of_page), &dice);
        let says = |address: &str| {
            give(address.as_bytes());
            place();
            give(&locked);
            assert!(!start());
            with(|s| s.text.clone())
        };
        // Even if somebody had made a key for it.
        assert_eq!(says(shop), ELSEWHERE);
        assert_eq!(says("file:///D:/Steam/projects/myprojects/crosswave-export/index.html"), ELSEWHERE);
        // At home the next step complains, because this is no pack.
        assert!(says(home).contains("asset pack"));
        with(|s| *s = State::default());
    }

    #[test]
    fn the_page_only_needs_pixels_when_enabled_and_discards_them_immediately() {
        assert_eq!(cover_side(), 0);
        assert!(change("music_color_source=cover"));
        assert_eq!(cover_side(), 0);
        assert!(change("music_enabled=true"));
        assert_eq!(cover_side(), cover::SIDE);
        give(&[0, 0, 0, 255]);
        thumbnail(1, 1, false);
        with(|s| assert!(s.cover.is_some() && s.input.is_empty()));
        playback(true);
        thumbnail(0, 0, true);
        with(|s| {
            assert!(s.cover.is_none());
            *s = State::default();
        });
    }

    #[test]
    fn audio_callbacks_are_gated_and_pause_discards_old_beats() {
        let callback = || {
            audio_buffer();
            with(|s| s.spectrum[65] = 0.6);
            audio(1. / 30.);
            with(|s| {
                assert!(s.spectrum.iter().all(|v| *v == 0.));
                s.music.advance(1. / 60., 0.5)
            })
        };
        assert!(!music_enabled());
        assert_eq!(callback(), Levels::default());
        assert!(change("music_enabled=true"));
        assert!(music_enabled());
        let levels = callback();
        assert!(levels.bass > 0. && levels.beat > 0.);
        assert!(with(|s| s.music.advance(1. / 60., 0.5)).bass > levels.bass);
        pause_audio();
        assert_eq!(with(|s| s.music.advance(1. / 60., 0.5)), Levels::default());
        with(|s| *s = State::default());
    }
}
