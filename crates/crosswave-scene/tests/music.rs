//! The real asset pack stays outside the tree. Compare scenes at the same clock
//! time rather than checking in reference images or uniform data.

use std::f32::consts::TAU;

use crosswave_assets::Assets;
use crosswave_core::clock::LocalTime;
use crosswave_core::music::{Analyser, Levels};
use crosswave_core::settings::{MUSIC_MANUAL, Settings};
use crosswave_core::trace::{COLUMNS, ROWS};
use crosswave_scene::pass::{Draw, Frame, Language, Pass};
use crosswave_scene::{Scene, View};

const FULL: Levels = Levels {
    bass: 1.,
    mid: 1.,
    treble: 1.,
    level: 1.,
    beat: 1.,
    hit: 0.,
    beat_high: 0.,
    riff: 1.,
    pick: 1.,
    pitch: 1.,
    harmony: [1., 0.],
};

fn pair() -> Option<(Scene, Scene)> {
    let Some(path) = std::env::var_os("CROSSWAVE_PACK") else {
        eprintln!("Set CROSSWAVE_PACK to run the music scene checks.");
        return None;
    };
    let assets = Assets::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let scene = || Scene::new(&assets, Language::Glsl).unwrap();
    Some((scene(), scene()))
}

fn image(scene: &mut Scene, dt: f32) -> Frame {
    scene.advance(dt, LocalTime::new(2027, 6, 1, 12.));
    draw(scene, 0)
}

fn draw(scene: &mut Scene, output: usize) -> Frame {
    scene.frame(&View { output, width: 1280, height: 720, settings: &Settings::default() })
}

fn identical(a: &Frame, b: &Frame) {
    assert!(a == b);
    let bits = |v: &[f32; 4]| v.map(f32::to_bits);
    for (x, y) in a.uploads.iter().zip(&b.uploads) {
        assert!(x.data.iter().map(bits).eq(y.data.iter().map(bits)));
    }
    for (x, y) in a.passes.iter().zip(&b.passes) {
        assert!(x.uniforms.iter().map(bits).eq(y.uniforms.iter().map(bits)));
    }
}

#[test]
fn disabled_silent_and_settled_frames_are_identical() {
    let Some((mut original, mut music)) = pair() else { return };
    assert!(!Settings::default().music_enabled);
    music.set_music(FULL);
    identical(&image(&mut original, 0.), &image(&mut music, 0.));
    let mut analyser = Analyser::default();
    let dt = 1. / 120.;
    original.set_settings(&Settings::default());
    // Only the speed has an effect that stays: sparkles that are ahead of others.
    music.set_settings(&Settings {
        music_enabled: true,
        music_mode: MUSIC_MANUAL,
        music_speed: 0.,
        ..Settings::default()
    });
    for i in 0..2400 {
        if i == 40 {
            analyser.spectrum(&[0.4; 128], 1. / 30.);
        }
        let levels = analyser.advance(dt, 1.);
        music.set_music(levels);
        let (a, b) = (image(&mut original, dt), image(&mut music, dt));
        // Sparkles that began where the sound had moved the wave live for up to twelve seconds.
        if !(40..800).contains(&i) {
            assert_eq!(levels, Levels::default());
        }
        if !(40..2100).contains(&i) {
            identical(&a, &b);
        } else if i == 42 {
            assert!(a != b);
        }
    }
}

#[test]
fn album_colours_follow_auto_and_presets_and_fall_back_to_the_same_running_show() {
    for (color_mode, music_mode, program) in [(0, 0, "cover_background"), (1, 3, "cover_gradient")] {
        let Some((mut usual, mut album)) = pair() else { return };
        let settings = Settings { music_enabled: true, music_mode, color_mode, ..Settings::default() };
        let cover = Settings { music_color_source: 1, ..settings.clone() };
        usual.set_settings(&settings);
        album.set_settings(&cover);
        let art = crosswave_core::cover::extract(&[100, 100, 100, 255], 1, 1);
        usual.set_cover(art);
        album.set_cover(art);
        let mut analyser = Analyser::default();
        let dt = 1.0 / 30.0;
        for i in 0..120 {
            if i == 60 {
                album.set_cover(None);
            }
            analyser.spectrum(&[0.5; 128], dt);
            let levels = analyser.follow(dt, &cover);
            assert!(analyser.settings().use_cover());
            let draw = |scene: &mut Scene, settings: &Settings| {
                scene.set_sound(levels, &analyser);
                scene.advance(dt, LocalTime::new(2027, 6, 1, 12.));
                scene.frame(&View { output: 0, width: 640, height: 360, settings })
            };
            let (a, b) = (draw(&mut usual, &settings), draw(&mut album, &cover));
            if i == 59 {
                assert_eq!(album.programs()[b.passes[0].program].name, program);
                let picture =
                    b.passes.iter().find(|p| album.programs()[p.program].name == "picture_afterglow").unwrap();
                let [left, right, shimmer] = picture.uniforms.last_chunk::<3>().unwrap();
                for light in [left, right] {
                    assert!((light[0] - light[1]).abs() < 1e-5 && (light[1] - light[2]).abs() < 1e-5);
                }
                assert_eq!(shimmer[2], 1.0);
                assert!(a.uploads == b.uploads);
            } else if i == 80 {
                assert!(a != b);
            } else if i > 108 {
                identical(&a, &b);
            }
        }
    }
}

#[test]
fn music_colours_alone_change_both_skies_and_their_light_and_return_bit_for_bit() {
    for (color_mode, background) in [(0, "music_background"), (1, "music_gradient")] {
        let Some((mut plain, mut music)) = pair() else { return };
        let mut settings = Settings {
            color_mode,
            hue_shift: 42.7,
            music_enabled: true,
            music_mode: MUSIC_MANUAL,
            music_form: 0,
            music_wave: 0.,
            music_light: 0.,
            music_sparkles: 0.,
            music_births: 0.,
            music_sizes: 0.,
            music_spread: 0.,
            music_speed: 0.,
            music_ribbons: 0.,
            music_afterglow: 0.,
            music_shimmer: 0.,
            ..Settings::default()
        };
        let dt = 1. / 30.;
        let next = |scene: &mut Scene, settings: &Settings| {
            scene.advance(dt, LocalTime::new(2027, 6, 1, 12.));
            scene.frame(&View { output: 0, width: 1280, height: 720, settings })
        };
        let off = Settings { music_enabled: false, ..settings.clone() };
        plain.set_settings(&off);
        music.set_settings(&settings);
        identical(&next(&mut plain, &off), &next(&mut music, &settings));
        settings.music_colors = 0.;
        music.set_settings(&settings);
        music.set_music(FULL);
        for _ in 0..45 {
            identical(&next(&mut plain, &off), &next(&mut music, &settings));
        }
        settings.music_colors = 1.;
        music.set_settings(&settings);
        music.set_music(FULL);
        let (usual, playing) = (next(&mut plain, &off), next(&mut music, &settings));
        assert_eq!(music.programs()[playing.passes[0].program].name, background);
        assert_eq!(usual.passes.len(), playing.passes.len());
        assert!(usual.uploads == playing.uploads);
        for (a, b) in usual.passes.iter().zip(&playing.passes).skip(1) {
            let name = music.programs()[b.program].name;
            assert_eq!(
                a.uniforms != b.uniforms,
                matches!(name, "glare" | "picture" | "sparkles" | "sparkles_glare"),
                "{name}"
            );
        }
        for _ in 0..45 {
            next(&mut plain, &off);
            next(&mut music, &settings);
        }
        music.set_music(Levels::default());
        let limit = ((settings.music_settle + 2.) / dt) as usize;
        for i in 0..limit {
            let (a, b) = (next(&mut plain, &off), next(&mut music, &settings));
            if i == 0 {
                assert!(a != b);
            } else if i == limit - 1 {
                identical(&a, &b);
            }
        }
    }
}

#[test]
fn frozen_wave_moves_between_glow_passes_and_all_displays_share_one_sample() {
    let Some((mut plain, mut music)) = pair() else { return };
    let settings = Settings { wave_speed: 0., sparkle_speed: 0., ..Settings::default() };
    plain.set_settings(&settings);
    music.set_settings(&Settings { music_enabled: true, music_mode: MUSIC_MANUAL, ..settings });
    let whole = image(&mut plain, 0.);
    let first = image(&mut music, 0.);
    identical(&whole, &first);
    let dt = 1. / 240.;
    music.set_music(FULL);
    let next = image(&mut music, dt);
    let still = image(&mut plain, dt);
    assert_eq!(next.passes.len(), whole.passes.len() - 5);
    assert_eq!(next.passes.len(), still.passes.len());
    assert!(next.uploads[0] != still.uploads[0]);
    assert!(next.passes[1].uniforms != still.passes[1].uniforms);
    assert!(next.passes[2].uniforms != still.passes[2].uniforms);
    // A second display that looks the same draws everything for itself, but from the same wave.
    let second = draw(&mut music, 1);
    assert!(second.uploads.is_empty());
    // Its background is already the finer one that music has. The first display still shows the one from before.
    let same = |(a, b): (&Pass, &Pass)| (a.program, &a.uniforms, &a.draw) == (b.program, &b.uniforms, &b.draw);
    assert!(second.passes[second.passes.len() - 3..].iter().zip(&next.passes[1..]).all(same));
    let later = image(&mut music, dt);
    assert!(next.uploads[0] != later.uploads[0]);
    music.set_music(Levels { beat: 0.5, ..FULL });
    let fading = image(&mut music, dt);
    assert_eq!(fading.passes.len(), next.passes.len());
    assert!(fading.passes[1].uniforms != next.passes[1].uniforms);
    assert!(fading.passes[2].uniforms != next.passes[2].uniforms);
    music.set_settings(&settings);
    plain.set_settings(&settings);
    identical(&image(&mut music, dt), &image(&mut plain, dt));
}

#[test]
fn wave_light_and_sparkles_can_react_independently() {
    let Some((mut plain, mut music)) = pair() else { return };
    for (wave, light, sparkles) in [(1., 0., 0.), (0., 1., 0.), (0., 0., 1.)] {
        let settings = Settings {
            music_enabled: true,
            music_mode: MUSIC_MANUAL,
            music_wave: wave,
            music_light: light,
            music_sparkles: sparkles,
            music_colors: 0.,
            music_sizes: 0.,
            music_spread: 0.,
            music_speed: 0.,
            ..Settings::default()
        };
        plain.set_settings(&settings);
        music.set_settings(&settings);
        // The wave comes to rest first.
        music.set_music(Levels::default());
        music.set_music(FULL);
        let (a, b) = (image(&mut plain, 0.016), image(&mut music, 0.016));
        assert_eq!(a.uploads[0] != b.uploads[0], wave > 0.);
        for (before, after) in a.passes.iter().zip(&b.passes) {
            let changed = match plain.programs()[before.program].name {
                "picture" => light > 0.,
                "sparkles" | "sparkles_glare" => sparkles > 0.,
                // The ripple of the beat is on its way.
                "wave" if wave > 0. => continue,
                _ => false,
            };
            assert_eq!(before.uniforms != after.uniforms, changed);
        }
    }
}

/// Forgets where the sparkles are, but not how they move, turn and fade.
fn without_places(scene: &Scene, mut frame: Frame) -> Frame {
    let dust = scene.textures().iter().position(|t| t.name == "dust").unwrap();
    for upload in frame.uploads.iter_mut().filter(|upload| upload.texture == dust) {
        for sparkle in upload.data.chunks_mut(3) {
            sparkle[0][..3].fill(0.0);
        }
    }
    frame
}

#[test]
fn full_reaction_is_bounded_and_does_not_disturb_particle_births_or_velocities() {
    let Some((mut plain, mut music)) = pair() else { return };
    music.set_settings(&Settings {
        music_enabled: true,
        music_mode: MUSIC_MANUAL,
        music_strength: 2.,
        music_wave: 2.,
        music_light: 2.,
        music_sparkles: 2.,
        // This test alternates sound and silence every image. Music colours fade over the settling time.
        music_colors: 0.,
        music_births: 0.,
        music_sizes: 0.,
        music_spread: 0.,
        music_speed: 0.,
        music_shimmer: 0.,
        music_afterglow: 0.,
        music_ribbons: 0.,
        // These go on for a while after the sound.
        music_ripples: 0.,
        music_riffs: 0.,
        ..Settings::default()
    });
    for i in 0..240 {
        music.set_music(if i % 2 == 0 { FULL } else { Levels::default() });
        let (a, b) = (image(&mut plain, 1. / 60.), image(&mut music, 1. / 60.));
        assert!(b.uploads.iter().flat_map(|u| &u.data).flatten().all(|v| v.is_finite()));
        // They only begin where the music has moved the wave.
        let (a, b) = (without_places(&plain, a), without_places(&music, b));
        assert_eq!(a.uploads.len(), b.uploads.len());
        assert!(a.uploads[1..] == b.uploads[1..]);
        assert!(a.passes.iter().map(|p| p.draw).eq(b.passes.iter().map(|p| p.draw)));
        for pass in &b.passes {
            if let Draw::Quads { count } = pass.draw {
                assert!(count <= 2048);
            }
            assert!(pass.uniforms.iter().flatten().all(|x| x.is_finite()));
        }
        for [_, y, _, w] in &b.uploads[0].data {
            assert!((y / w).abs() < 5.);
        }
        if i % 2 != 0 {
            identical(&a, &b);
        }
    }
}

/// The third vector of our own uniforms in the first pass of a program.
fn third(scene: &Scene, frame: &Frame, name: &str) -> [f32; 4] {
    third_of(scene, frame.passes.iter().find(|p| scene.programs()[p.program].name == name).unwrap())
}

fn third_of(scene: &Scene, pass: &Pass) -> [f32; 4] {
    own_of(scene, pass, 2)
}

/// One of our own uniforms in the vertex shader.
fn own_of(scene: &Scene, pass: &Pass, number: usize) -> [f32; 4] {
    let blocks = &scene.programs()[pass.program].blocks;
    let first = blocks.iter().take_while(|block| block.name != "vu").map(|block| block.len).sum::<usize>();
    pass.uniforms[first + number]
}

/// Lets both scenes run for some time while only one of them hears a beat and what hums after it, or silence. Returns the last images.
fn listen(
    (plain, music): &mut (Scene, Scene),
    analyser: &mut Analyser,
    settings: &Settings,
    images: usize,
    strength: f32,
) -> (Frame, Frame) {
    let mut last = None;
    for i in 0..images {
        if strength > 0.0 {
            let sample = |j: usize| {
                let time = (i * 800 + j) as f32 / 48_000.0;
                // A bass drum, whose pitch falls, and then a hum.
                let kick = 48.0 * time + 3.0 * (time / 0.024).ln_1p();
                let tau = std::f32::consts::TAU;
                strength * ((tau * kick).sin() * (-12.0 * time).exp() + 0.8 * (tau * 70.0 * time).sin())
            };
            analyser.samples((0..800).map(sample), 48_000, 1);
        }
        let levels = analyser.follow(1. / 60., settings);
        music.set_sound(levels, analyser);
        last = Some((image(plain, 1. / 60.), image(music, 1. / 60.)));
    }
    last.unwrap()
}

#[test]
fn the_wave_takes_the_form_of_the_sound_and_returns_exactly() {
    for form in 1..=2 {
        let Some(mut scenes) = pair() else { return };
        let settings = Settings {
            music_enabled: true,
            music_mode: MUSIC_MANUAL,
            music_form: form,
            music_speed: 0.,
            ..Settings::default()
        };
        scenes.1.set_settings(&settings);
        let mut analyser = Analyser::default();
        let (before, during) = listen(&mut scenes, &mut analyser, &settings, 90, 0.5);
        let trace = scenes.1.textures().iter().position(|t| t.name == "trace").unwrap();
        let sheet = during.uploads.iter().find(|u| u.texture == trace).unwrap();
        assert_eq!(sheet.data.len(), COLUMNS * ROWS);
        assert!(sheet.data.iter().flatten().all(|v| v.abs() <= 1.1));
        assert!(before.uploads.iter().all(|u| u.texture != trace));
        let wave = |frame: &Frame| {
            let pass = frame.passes.iter().find(|p| matches!(p.draw, Draw::Grid { .. })).unwrap();
            let Draw::Grid { columns, rows } = pass.draw else { unreachable!() };
            // The front ends count vertices with 16 bits, and the last number has a special meaning in OpenGL.
            assert!(columns * rows < 65_536);
            columns
        };
        assert!(wave(&before) == 128 && wave(&during) > 128);
        // No sound at all, as when the music is paused. The last sparkles that began on the music's wave have to go first.
        let (usual, settled) = listen(&mut scenes, &mut analyser, &settings, 1200, 0.0);
        identical(&usual, &settled);
    }
}

#[test]
fn wave_and_sparkles_follow_the_form_independently() {
    for (form, wave, dance) in [(0, 1.0, 1.0), (1, 1.0, 0.0), (1, 0.0, 1.0), (0, 0.0, 0.0)] {
        let Some(mut scenes) = pair() else { return };
        let settings = Settings {
            music_enabled: true,
            music_mode: MUSIC_MANUAL,
            music_form: form,
            music_wave: wave,
            music_dance: dance,
            ..Settings::default()
        };
        scenes.1.set_settings(&settings);
        let (_, frame) = listen(&mut scenes, &mut Analyser::default(), &settings, 90, 0.5);
        let own = |name: &str| third(&scenes.1, &frame, name);
        assert_eq!(own("wave")[0] != 0.0, form == 1 && wave > 0.0);
        assert_eq!(own("sparkles")[1] != 0.0, dance > 0.0);
    }
}

#[test]
fn music_throws_more_sparkles_even_when_there_are_none() {
    let count = |frame: &Frame| {
        frame
            .passes
            .iter()
            .find_map(|p| if let Draw::Quads { count } = p.draw { Some(count) } else { None })
            .unwrap_or(0)
    };
    for (births, amount) in [(1.0, 1.0), (1.0, 0.0), (0.0, 1.0)] {
        let Some(mut scenes) = pair() else { return };
        let settings = Settings {
            music_enabled: true,
            music_mode: MUSIC_MANUAL,
            music_births: births,
            music_speed: 0.,
            sparkle_count: amount,
            ..Settings::default()
        };
        scenes.1.set_settings(&settings);
        let (width, height) = (1280, 720);
        let view = View { settings: &settings, width, height, output: 0 };
        let mut analyser = Analyser::default();
        listen(&mut scenes, &mut analyser, &settings, 60, 0.5);
        let (plain, music) = (count(&image(&mut scenes.0, 0.0)), count(&scenes.1.frame(&view)));
        let usual = if amount > 0.0 { plain } else { 0 };
        assert_eq!(music > usual, births > 0.0, "{births} {amount}: {usual} {music}");
    }
}

#[test]
fn sparkles_grow_scatter_and_hurry_with_the_music_and_calm_down_after_it() {
    let Some(mut scenes) = pair() else { return };
    let settings = Settings {
        music_enabled: true,
        music_mode: MUSIC_MANUAL,
        music_births: 0.,
        music_sparkles: 0.,
        music_dance: 0.,
        ..Settings::default()
    };
    scenes.1.set_settings(&settings);
    let mut analyser = Analyser::default();
    let dust = scenes.0.textures().iter().position(|t| t.name == "dust").unwrap();
    // Sizes of all sparkles, and how far the sparkles are from the middle on average.
    let measure = |frame: &Frame| {
        let data = &frame.uploads.iter().find(|u| u.texture == dust).unwrap().data;
        let alive = || data.as_chunks::<3>().0.iter().filter(|[place, ..]| place[3] > 0.);
        let height = alive().map(|[place, ..]| place[1].abs()).sum::<f32>() / alive().count() as f32;
        (alive().map(|[_, _, motion]| motion[3]).fold(0., f32::max), height)
    };
    let (plain, loud) = listen(&mut scenes, &mut analyser, &settings, 180, 0.5);
    let ((usual, near), (large, far)) = (measure(&plain), measure(&loud));
    assert_eq!(usual, 1.);
    assert!(large > 1.05 && large < 3., "{large}");
    assert!(far > 1.05 * near && far < 2.5 * near, "{near} {far}");
    let (_, settled) = listen(&mut scenes, &mut analyser, &settings, 420, 0.0);
    assert_eq!(measure(&settled).0, 1.);
}

#[test]
fn a_whole_show_is_bounded_and_ends() {
    check_show(640, 360, Settings::default());
}

#[test]
fn extra_ribbons_twist_independently_and_rejoin_the_wave_on_a_phone() {
    check_show(1080, 2376, Settings { wave_twist: 1., tall_fill: 1., ..Settings::default() });
}

fn check_show(width: u32, height: u32, settings: Settings) {
    let Some((_, mut scene)) = pair() else { return };
    let settings = Settings { music_enabled: true, music_strength: 2., sparkle_speed: 0., ..settings };
    assert_eq!(settings.music_mode, 0);
    scene.set_settings(&settings);
    let view = View { output: 0, width, height, settings: &settings };
    let mut analyser = Analyser::default();
    let mut most = 0;
    let mut last = 0;
    for i in 0..3600 {
        // A minute with a kick twice a second, a pause in the middle, and silence at the end.
        let time = i as f32 / 60.;
        let playing = time < 50. && !(24.0..27.0).contains(&time);
        if playing {
            let sample = |j: usize| {
                let time = time + j as f32 / 48_000.;
                let since = time % 0.5;
                let tau = std::f32::consts::TAU;
                0.7 * (-9. * since).exp() * (tau * 55. * since).sin() + 0.1 * (tau * 440. * time).sin()
            };
            analyser.samples((0..800).map(sample), 48_000, 1);
        }
        let levels = analyser.follow(1. / 60., &settings);
        scene.set_sound(levels, &analyser);
        scene.advance(1. / 60., LocalTime::new(2027, 6, 1, 12.));
        let frame = scene.frame(&view);
        assert!(frame.passes.iter().flat_map(|p| &p.uniforms).flatten().all(|v| v.is_finite()));
        assert!(frame.uploads.iter().flat_map(|u| &u.data).flatten().all(|v| v.is_finite()));
        let mut grids = frame.passes.iter().filter(|p| matches!(p.draw, Draw::Grid { .. }));
        last = grids.clone().count();
        if settings.wave_twist > 0. && last > 1 {
            // Each ribbon needs the wave's exact phases where it rejoins, and a separate offset where it is free.
            let mut rolls = Vec::new();
            let wave = grids.next().unwrap();
            assert_eq!(own_of(&scene, wave, 39)[0], 1.);
            assert_eq!(own_of(&scene, wave, 36)[3], 0.);
            for extra in grids {
                assert_eq!(own_of(&scene, extra, 40), own_of(&scene, wave, 40));
                let roll = own_of(&scene, extra, 36)[3];
                assert!(roll != 0. && !rolls.contains(&roll));
                rolls.push(roll);
            }
        }
        most = most.max(last);
    }
    // The wave and the extra ribbons, and then the wave alone as if nothing had been.
    assert!((3..=5).contains(&most), "{most}");
    assert_eq!(last, 1);
}

#[test]
fn a_strength_of_zero_leaves_the_picture_alone() {
    let plain = Settings { music_enabled: true, music_speed: 0., music_births: 0., ..Settings::default() };
    for settings in [
        Settings { music_strength: 0., ..plain.clone() },
        Settings { music_strength: 0., music_mode: MUSIC_MANUAL, music_flow: 5, ..plain.clone() },
    ] {
        let Some(mut scenes) = pair() else { return };
        scenes.1.set_settings(&settings);
        let mut analyser = Analyser::default();
        let (usual, _) = listen(&mut scenes, &mut analyser, &settings, 300, 0.5);
        let view = View { output: 0, width: 1280, height: 720, settings: &settings };
        // Another look at the same moment, this time with the settings of the music.
        let loud = scenes.1.frame(&view);
        assert!(loud.passes.iter().filter(|p| matches!(p.draw, Draw::Grid { .. })).count() <= 1);
        let last = |frame: &Frame| {
            frame.passes.iter().rev().take(3).map(|p| (p.program, p.uniforms.clone())).collect::<Vec<_>>()
        };
        assert!(last(&usual) == last(&loud));
    }
    // The same for the wave alone.
    let settings = Settings { music_wave: 0., music_mode: MUSIC_MANUAL, ..plain };
    let Some(mut scenes) = pair() else { return };
    scenes.1.set_settings(&settings);
    let (usual, loud) = listen(&mut scenes, &mut Analyser::default(), &settings, 300, 0.5);
    let (net, trace) = (usual.uploads[0].texture, loud.uploads[0].texture);
    assert!(net != trace);
    let net = |frame: &Frame| frame.uploads.iter().find(|u| u.texture == net).unwrap().data.clone();
    assert!(net(&usual) == net(&loud));
}

#[test]
fn sparkles_that_stand_still_also_calm_down() {
    let Some(mut scenes) = pair() else { return };
    let mut settings = Settings { music_enabled: true, ..Settings::default() };
    scenes.1.set_settings(&settings);
    let mut analyser = Analyser::default();
    let count = |frame: &Frame| {
        frame.passes.iter().find_map(|p| if let Draw::Quads { count } = p.draw { Some(count) } else { None }).unwrap()
    };
    let (_, loud) = listen(&mut scenes, &mut analyser, &settings, 300, 0.5);
    settings.sparkle_speed = 0.;
    scenes.1.set_settings(&settings);
    let (_, calm) = listen(&mut scenes, &mut analyser, &settings, 700, 0.0);
    assert!(count(&loud) > count(&calm) && count(&calm) <= 2048, "{} {}", count(&loud), count(&calm));
}

#[test]
fn a_change_of_settings_keeps_the_light_behind_the_wave() {
    let Some(mut scenes) = pair() else { return };
    let settings = Settings { music_enabled: true, ..Settings::default() };
    scenes.1.set_settings(&settings);
    let mut analyser = Analyser::default();
    let view = View { output: 0, width: 1280, height: 720, settings: &settings };
    listen(&mut scenes, &mut analyser, &settings, 200, 0.5);
    // What the next image keeps of the light: the second of the program's first numbers of our own.
    let keeps = |scene: &mut Scene| {
        scene.advance(1. / 60., LocalTime::new(2027, 6, 1, 12.));
        let frame = scene.frame(&view);
        let pass = frame.passes.iter().find(|p| scene.programs()[p.program].name == "afterglow").unwrap();
        pass.uniforms[pass.uniforms.len() - 5][1]
    };
    keeps(&mut scenes.1);
    let usual = keeps(&mut scenes.1);
    // As the app does it for every change.
    scenes.1.keep_outputs(1);
    scenes.1.set_settings(&settings);
    assert!(usual > 0.9 && (keeps(&mut scenes.1) - usual).abs() < 0.05);
}

/// "Fill tall screens" gives the wave more or fewer rows while somebody moves its slider. The light keeps its size.
#[test]
fn the_light_stays_while_only_the_detail_of_the_wave_changes() {
    let Some(mut scenes) = pair() else { return };
    let settings = Settings { music_enabled: true, ..Settings::default() };
    scenes.1.set_settings(&settings);
    listen(&mut scenes, &mut Analyser::default(), &settings, 200, 0.5);
    let mut keeps = |settings: &Settings, (width, height)| {
        scenes.1.set_settings(settings);
        scenes.1.advance(1. / 60., LocalTime::new(2027, 6, 1, 12.));
        let view = View { output: 0, width, height, settings };
        let frame = scenes.1.frame(&view);
        let pass = frame.passes.iter().find(|p| scenes.1.programs()[p.program].name == "afterglow").unwrap();
        (view.drawn_sizes(), pass.uniforms[pass.uniforms.len() - 5][1])
    };
    keeps(&settings, (1080, 2400));
    let (before, usual) = keeps(&settings, (1080, 2400));
    let (after, moved) = keeps(&Settings { tall_fill: 0.05, ..settings.clone() }, (1080, 2400));
    assert!(before[0] != after[0] && before[1] == after[1]);
    assert!(usual > 0.9 && (moved - usual).abs() < 0.05, "{usual} {moved}");
    // A display that turns around needs new textures for it, and they begin dark.
    let turned = keeps(&settings, (2400, 1080)).1;
    assert_eq!(turned, 0.);
}

/// Where each sparkle appears at the moment, along the screen.
fn places(scene: &Scene, frame: &Frame, dust: &mut Vec<[f32; 4]>) -> Vec<f32> {
    let pass = frame.passes.iter().find(|p| matches!(p.draw, Draw::Quads { .. })).unwrap();
    if let Some(upload) = frame.uploads.iter().find(|u| u.texture == pass.textures[0]) {
        dust.clone_from(&upload.data);
    }
    let [since, ..] = third(scene, frame, "sparkles");
    dust.as_chunks::<3>().0.iter().map(|texels| texels[0][0] + since * texels[2][0]).collect()
}

#[test]
fn a_kick_scatters_the_sparkles_without_throwing_them_back_and_forth() {
    for (fps, sparkle_speed) in [(30, 1.), (60, 1.), (60, 0.25), (60, 0.1), (144, 1.)] {
        let plain = Settings {
            music_enabled: true,
            music_mode: MUSIC_MANUAL,
            music_births: 0.,
            music_spread: 0.,
            sparkle_speed,
            ..Settings::default()
        };
        // The same sparkles three times: as usual, twice as far from their birthplaces, and as the music wants it.
        let all = [
            plain.clone(),
            Settings { sparkle_spread: 2., ..plain.clone() },
            Settings { music_spread: 1., ..plain.clone() },
        ];
        let Some(((a, b), (c, _))) = pair().zip(pair()) else { return };
        let mut scenes = [a, b, c];
        let mut dust = [const { Vec::new() }; 3];
        for (scene, settings) in scenes.iter_mut().zip(&all) {
            scene.set_settings(settings);
        }
        let (mut last, mut highest, mut back, mut most) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        for i in 0..6 * fps {
            let beat = (-((i as f32 / fps as f32) % 0.5) / 0.08).exp();
            let shown: [Vec<f32>; 3] = std::array::from_fn(|k| {
                scenes[k].set_music(Levels {
                    bass: beat,
                    mid: 0.3,
                    treble: 0.3,
                    level: 0.5,
                    beat,
                    ..Levels::default()
                });
                scenes[k].advance(1. / fps as f32, LocalTime::new(2027, 6, 1, 12.));
                let view = View { output: 0, width: 1280, height: 720, settings: &all[k] };
                let frame = scenes[k].frame(&view);
                places(&scenes[k], &frame, &mut dust[k])
            });
            let mut spreads: Vec<f32> = (0..shown[0].len())
                .map(|k| (shown[2][k] - shown[0][k], shown[1][k] - shown[0][k]))
                .filter(|(_, way)| way.abs() > 0.05)
                .map(|(moved, way)| moved / way)
                .collect();
            spreads.sort_by(f32::total_cmp);
            let spread = spreads[spreads.len() / 2];
            // How far it has gone back from the last high point, and how far it then comes up again.
            if spread > last {
                back = back.max(highest - last);
                highest = spread
            }
            (last, most) = (spread, most.max(spread));
        }
        // About the same everywhere. Looking ahead in the wrong way adds half as much again.
        assert!((0.25..0.37).contains(&most) && back < 0.1, "{fps} {sparkle_speed}: {most} {back}");
    }
}

#[test]
fn the_source_of_the_colours_glides_however_wildly_the_wave_dances() {
    let Some((_, mut scene)) = pair() else { return };
    let settings = Settings { music_enabled: true, music_mode: MUSIC_MANUAL, music_form: 1, ..Settings::default() };
    scene.set_settings(&settings);
    let mut analyser = Analyser::default();
    // The places of both parts and how far the colours have moved on from the first to the second.
    let mut before: Option<([f32; 4], f32)> = None;
    let mut changes = 0;
    for i in 0..1800 {
        let sound = (0..800).flat_map(|j| {
            let t = (i * 800 + j) as f32 / 48_000.;
            let kick = (-(t % 0.5) / 0.1).exp() * (TAU * 55. * t).sin();
            [0.5 * kick + 0.4 * (TAU * 190. * t).sin() * (2. * t).sin(); 2]
        });
        analyser.samples(sound, 48_000, 2);
        let levels = analyser.follow(1. / 60., &settings);
        scene.set_sound(levels, &analyser);
        let frame = image(&mut scene, 1. / 60.);
        let Some(pass) = frame.passes.iter().find(|p| scene.programs()[p.program].name == "music_background") else {
            continue;
        };
        // Then the size of the screen and five clouds.
        let [.., more, places, _, _, _, _, _, _] = pass.uniforms[..] else { panic!() };
        if let Some((last, moved)) = before {
            // The second part becomes the first when the next change begins.
            let begins = more[1] < moved;
            changes += usize::from(begins);
            let pairs = if begins {
                [(places[0], last[2]), (places[1], last[3])]
            } else {
                [(places[0], last[0]), (places[1], last[1])]
            };
            assert!(pairs.iter().all(|(a, b)| (a - b).abs() < 0.01), "{i}: {last:?} {places:?}");
        }
        before = Some((places, more[1]));
    }
    assert!(changes >= 4, "{changes}");
}

#[test]
fn claps_mean_nothing_to_a_wave_that_only_hears_the_bass() {
    let Some((mut plain, mut music)) = pair() else { return };
    let still = |scene: &Scene, frame: &Frame| {
        let wave = frame.passes.iter().find(|p| scene.programs()[p.program].name == "wave").unwrap();
        (wave.uniforms.clone(), frame.passes.iter().filter(|p| matches!(p.draw, Draw::Grid { .. })).count())
    };
    for (range, moves) in [(1, false), (0, true)] {
        let settings = Settings {
            music_enabled: true,
            music_mode: MUSIC_MANUAL,
            music_form: 0,
            music_wave_range: range,
            music_ribbons: 4.,
            ..Settings::default()
        };
        let mut shown = [(); 2].map(|()| None);
        for (scene, (shown, claps)) in [&mut plain, &mut music].into_iter().zip(shown.iter_mut().zip([0., 1.])) {
            scene.set_settings(&settings);
            for i in 0..180 {
                let hit = if i % 30 == 29 { claps } else { 0. };
                let beat = claps * (-((i + 1) % 30) as f32 / 6.).exp();
                scene.set_music(Levels { mid: 0.5, level: 0.6, beat, hit, beat_high: claps, ..Levels::default() });
                let frame = image(scene, 1. / 60.);
                *shown = Some(still(scene, &frame));
            }
        }
        assert_eq!(shown[0] != shown[1], moves);
    }
}

#[test]
fn smooth_ribbons_finish_their_way_even_if_the_wave_settles_slowly() {
    let Some((_, mut scene)) = pair() else { return };
    let settings = Settings {
        music_enabled: true,
        music_mode: MUSIC_MANUAL,
        music_form: 0,
        music_dance: 0.,
        music_ribbons: 4.,
        music_settle: 10.,
        ..Settings::default()
    };
    scene.set_settings(&settings);
    // How far each ribbon has become part of the wave is the third number.
    let ribbons = |scene: &Scene, frame: &Frame| -> Vec<[f32; 4]> {
        let waves = frame.passes.iter().filter(|p| matches!(p.draw, Draw::Grid { .. }));
        waves.skip(1).map(|pass| own_of(scene, pass, 33)).collect()
    };
    let mut before = Vec::new();
    for i in 0..2400 {
        let plays = i < 600;
        let hit = if plays && i % 30 == 0 { 1. } else { 0. };
        let level = if plays { 0.8 } else { 0. };
        scene.set_music(Levels { bass: level, level, beat: level, hit, ..Levels::default() });
        let frame = image(&mut scene, 1. / 60.);
        let now = ribbons(&scene, &frame);
        if now.len() < before.len() {
            assert!(before.iter().any(|own: &[f32; 4]| own[2] > 0.97), "{i}: {before:?}");
        }
        before = now;
    }
    assert!(before.is_empty());
}

#[test]
fn extra_ribbons_fade_out_however_soon_the_wave_settles() {
    let Some(mut scenes) = pair() else { return };
    let settings = Settings {
        music_enabled: true,
        music_mode: MUSIC_MANUAL,
        music_ribbons: 4.,
        music_settle: 0.2,
        ..Settings::default()
    };
    scenes.1.set_settings(&settings);
    let mut analyser = Analyser::default();
    let ribbons = |frame: &Frame| frame.passes.iter().filter(|p| matches!(p.draw, Draw::Grid { .. })).count() - 1;
    for _ in 0..4 {
        listen(&mut scenes, &mut analyser, &settings, 40, 0.5);
        listen(&mut scenes, &mut analyser, &settings, 20, 0.0);
    }
    let (_, loud) = listen(&mut scenes, &mut analyser, &settings, 40, 0.5);
    assert!(ribbons(&loud) > 0);
    // Each ribbon may have a mesh of its own, and the shader has to know which. Otherwise it draws white planes.
    let meshes: Vec<_> = loud
        .passes
        .iter()
        .filter_map(|pass| match pass.draw {
            Draw::Grid { columns, .. } => Some((columns, third_of(&scenes.1, pass)[1])),
            _ => None,
        })
        .collect();
    assert!(meshes.iter().all(|(columns, parts)| *columns == 127 * *parts as u32 + 1), "{meshes:?}");
    let (_, soon) = listen(&mut scenes, &mut analyser, &settings, 75, 0.0);
    assert!(ribbons(&soon) > 0);
    let (_, later) = listen(&mut scenes, &mut analyser, &settings, 600, 0.0);
    assert_eq!(ribbons(&later), 0);
}

#[test]
fn every_song_ends_in_a_calm_picture_that_needs_no_memory_for_light() {
    let cover = crosswave_core::cover::extract(&[200, 30, 90, 255, 20, 180, 160, 255], 2, 1);
    // All presets, and the user's own settings with everything in them.
    for music_mode in 0..=MUSIC_MANUAL {
        let Some(mut scenes) = pair() else { return };
        let settings = Settings {
            music_enabled: true,
            music_mode,
            music_form: 1,
            music_ribbons: 4.,
            music_color_source: music_mode % 2,
            ..Settings::default()
        };
        scenes.1.set_settings(&settings);
        scenes.1.set_cover(cover);
        let mut analyser = Analyser::default();
        // The other displays have outputs of their own.
        let mut hear = |strength: f32, seconds: usize| {
            listen(&mut scenes, &mut analyser, &settings, 60 * seconds, strength);
            scenes.1.frame(&View { output: 1, width: 1280, height: 720, settings: &settings });
            assert!(scenes.0.is_calm() && !scenes.0.has_light(0));
            (scenes.1.is_calm(), scenes.1.has_light(1))
        };
        assert_eq!(hear(0., 1), (true, false), "{music_mode}");
        assert_eq!(hear(0.5, 8), (false, true), "{music_mode}");
        // A pause between two songs changes nothing.
        assert_eq!(hear(0., 2), (false, true), "{music_mode}");
        assert_eq!(hear(0.5, 2), (false, true), "{music_mode}");
        // The last light is still there when all else is over.
        assert_eq!(hear(0., 10), (true, true), "{music_mode}");
        assert_eq!(hear(0., 20), (true, false), "{music_mode}");
        assert_eq!(hear(0.5, 1), (false, true), "{music_mode}");
    }
}

#[test]
fn sparkles_that_are_switched_off_in_a_song_do_not_keep_the_picture_busy() {
    let Some(mut scenes) = pair() else { return };
    let mut settings = Settings { music_enabled: true, ..Settings::default() };
    scenes.1.set_settings(&settings);
    let mut analyser = Analyser::default();
    listen(&mut scenes, &mut analyser, &settings, 300, 0.5);
    settings.sparkles_enabled = false;
    scenes.1.set_settings(&settings);
    listen(&mut scenes, &mut analyser, &settings, 60, 0.5);
    listen(&mut scenes, &mut analyser, &settings, 700, 0.);
    assert!(scenes.1.is_calm());
}

/// Everything but the sparkles, which live for some time after the music that has thrown them.
fn without_sparkles(scene: &Scene, mut frame: Frame) -> Frame {
    let dust = scene.textures().iter().position(|t| t.name == "dust").unwrap();
    frame.uploads.retain(|upload| upload.texture != dust);
    frame.passes.retain(|pass| !matches!(pass.draw, Draw::Quads { .. }));
    frame
}

#[test]
fn nothing_of_a_song_is_left_in_a_picture_that_was_hidden_for_long() {
    for music_mode in [0, 13, MUSIC_MANUAL] {
        let Some(mut scenes) = pair() else { return };
        // At 0 the colours of Auto come from the director alone.
        for music_colors in [1., 0.] {
            let settings = Settings { music_enabled: true, music_mode, music_colors, ..Settings::default() };
            scenes.1.set_settings(&settings);
            let mut analyser = Analyser::default();
            listen(&mut scenes, &mut analyser, &settings, 600, 0.5);
            let shown =
                |scene: &mut Scene| scene.frame(&View { output: 0, width: 1280, height: 720, settings: &settings });
            shown(&mut scenes.1);
            assert!(!scenes.1.is_calm() && scenes.1.has_light(0));

            // A glance at another picture does not end the song, and one still image does not move it on.
            scenes.1.wake(0.5);
            assert!(!scenes.1.is_calm() && scenes.1.has_light(0));

            scenes.1.set_music(Levels::default());
            scenes.1.wake(3600.);
            scenes.1.advance(0., LocalTime::new(2027, 6, 1, 12.));
            let hidden = shown(&mut scenes.1);
            assert!(scenes.1.is_calm() && !scenes.1.has_light(0));
            scenes.0.forget_textures();
            let plain = image(&mut scenes.0, 0.);
            identical(&without_sparkles(&scenes.0, plain), &without_sparkles(&scenes.1, hidden));
        }
    }
}

#[test]
fn colours_of_the_user_stay_through_every_song() {
    for (music_mode, color_mode) in [(0, 0), (0, 1), (13, 1), (MUSIC_MANUAL, 0)] {
        let Some((mut plain, mut music)) = pair() else { return };
        let off = Settings { color_mode, hue_shift: 30., ..Settings::default() };
        let own = Settings { music_enabled: true, music_mode, music_color_source: 2, ..off.clone() };
        plain.set_settings(&off);
        music.set_settings(&own);
        // Nobody has asked for this one.
        music.set_cover(crosswave_core::cover::extract(&[200, 30, 90, 255], 1, 1));
        let mut analyser = Analyser::default();
        let mut reacts = false;
        for i in 0..1200 {
            // One beat each half second, and a break.
            let level = if i % 30 < 4 && i % 600 < 480 { 0.7 } else { 0.1 };
            analyser.spectrum(&[level; 128], 1. / 30.);
            let levels = analyser.follow(1. / 30., &own);
            music.set_sound(levels, &analyser);
            let draw = |scene: &mut Scene, settings: &Settings| {
                scene.advance(1. / 30., LocalTime::new(2027, 6, 1, 12.));
                scene.frame(&View { output: 0, width: 640, height: 360, settings })
            };
            let (a, b) = (draw(&mut plain, &off), draw(&mut music, &own));
            assert!(a.passes[0] == b.passes[0], "{music_mode} {i}");
            reacts |= a.uploads[0] != b.uploads[0];
        }
        assert!(reacts);
    }
}
