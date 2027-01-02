//! Runs the scene with a real asset pack, which cannot be part of the repository. Without `CROSSWAVE_PACK` these tests
//! pass without doing anything.

use crosswave_assets::Assets;
use crosswave_core::clock::LocalTime;
use crosswave_core::settings::{Rgb, Settings};
use crosswave_scene::pass::{Draw, Frame, Language, Size};
use crosswave_scene::{Scene, View};

fn scene(language: Language) -> Option<Scene> {
    let path = std::env::var_os("CROSSWAVE_PACK")?;
    let assets = Assets::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    Some(Scene::new(&assets, language).unwrap())
}

fn draw(scene: &mut Scene, width: u32, height: u32) -> Frame {
    scene.frame(&View { output: 0, width, height, settings: &Settings::default() })
}

fn sparkles(frame: &Frame) -> u32 {
    frame.passes.iter().find_map(|p| if let Draw::Quads { count } = p.draw { Some(count) } else { None }).unwrap_or(0)
}

#[test]
fn the_first_image_has_the_usual_number_of_sparkles() {
    let Some(mut scene) = scene(Language::Glsl) else { return };
    scene.advance(0.0, LocalTime::new(2027, 1, 1, 12.0));
    let count = sparkles(&draw(&mut scene, 1920, 1080));
    assert!((1700..=2048).contains(&count), "{count}");
}

#[test]
fn images_between_steps_reuse_the_slow_parts() {
    let Some(mut scene) = scene(Language::Glsl) else { return };
    let noon = LocalTime::new(2027, 1, 1, 12.0);
    let draw = |scene: &mut Scene, seconds: f32, width: u32| {
        scene.advance(seconds, noon);
        let frame = draw(scene, width, 1080);
        (frame.passes.len(), frame.uploads.len())
    };
    let whole = draw(&mut scene, 0.0, 1920);
    let mut count = |rate: u32, images: usize| {
        let images: Vec<_> = (0..images).map(|_| draw(&mut scene, 1.0 / rate as f32, 1920)).collect();
        assert!(images.iter().all(|(passes, _)| [whole.0, whole.0 - 5].contains(passes)), "{whole:?} {images:?}");
        let redrawn = images.iter().filter(|(passes, _)| *passes == whole.0).count();
        let moved = images.iter().filter(|(_, uploads)| *uploads == whole.1).count();
        (redrawn, moved)
    };
    // The slow parts are redrawn about 35 times a second and the sparkles move 60 times, whatever the frame rate.
    assert_eq!(count(240, 28), (4, 7));
    assert_eq!(count(60, 8).0, 4);
    // Below that rate, every image is complete.
    count(30, 1);
    assert_eq!(count(30, 4), (4, 4));
    // Another size needs new textures, and so does new texture memory.
    assert_eq!(draw(&mut scene, 0.0, 1280).0, whole.0);
    assert_eq!(draw(&mut scene, 0.0, 1280).0, whole.0 - 5);
    scene.forget_textures();
    assert_eq!(draw(&mut scene, 0.0, 1280), whole);
}

#[test]
fn a_jump_of_the_clock_fades_the_sky() {
    let Some(mut scene) = scene(Language::Glsl) else { return };
    let mut passes = |seconds: f32, hour: f32| {
        scene.advance(seconds, LocalTime::new(2027, 1, 1, hour));
        draw(&mut scene, 1920, 1080).passes.len()
    };
    let usual = passes(0.0, 12.0);
    assert_eq!(
        [passes(0.1, 12.0), passes(0.1, 22.0), passes(1.0, 22.0), passes(1.0, 22.0)],
        [usual, usual + 1, usual + 1, usual]
    );
}

#[test]
fn the_wave_is_as_fast_at_one_image_per_second() {
    let Some(mut slow) = scene(Language::Glsl) else { return };
    let Some(mut fast) = scene(Language::Glsl) else { return };
    let noon = LocalTime::new(2027, 1, 1, 12.0);
    let settings = Settings { sparkle_speed: 4.0, wave_speed: 5.0, ..Settings::default() };
    slow.set_settings(&settings);
    fast.set_settings(&settings);
    let net = |scene: &mut Scene, images: u32| {
        scene.advance(0.0, noon);
        (0..images).for_each(|_| scene.advance(3.0 / images as f32, noon));
        draw(scene, 1920, 1080).uploads[0].data[40]
    };
    let (slow, fast) = (net(&mut slow, 3), net(&mut fast, 192));
    assert!(slow.iter().zip(fast).all(|(a, b)| (a - b).abs() < 0.01), "{slow:?} {fast:?}");
}

#[test]
fn every_display_has_its_own_slow_parts_and_shares_the_wave() {
    let Some(mut scene) = scene(Language::Glsl) else { return };
    let noon = LocalTime::new(2027, 1, 1, 12.0);
    let plain = Settings::default();
    let own = Settings { brightness: 1.5, glare: 0.0, ..Settings::default() };
    let mut draw = |seconds: Option<f32>, output: usize, settings: &Settings| {
        if let Some(seconds) = seconds {
            scene.advance(seconds, noon);
        }
        let frame = scene.frame(&View { output, width: 1920, height: 1080, settings });
        (frame.passes.len(), frame.uploads.len())
    };
    // Background, wave, four passes for the glow, picture, and two for the sparkles.
    assert_eq!(draw(Some(0.0), 0, &plain), (9, 2));
    assert_eq!(draw(None, 1, &own), (5, 0));
    for _ in 0..3 {
        assert_eq!(draw(Some(0.004), 0, &plain).0, 4);
        assert_eq!(draw(None, 1, &own), (4, 0));
    }
    // A display that looks the same can use the finished textures.
    assert_eq!(draw(None, 0, &plain), (3, 0));
}

#[test]
fn displays_can_show_different_numbers_of_sparkles() {
    let Some(mut scene) = scene(Language::Glsl) else { return };
    let [few, usual, many] = [0.25, 1.0, 3.0].map(|sparkle_count| Settings { sparkle_count, ..Settings::default() });
    scene.set_settings(&many);
    scene.advance(0.0, LocalTime::new(2027, 1, 1, 12.0));
    let mut count =
        |settings: &Settings| sparkles(&scene.frame(&View { output: 0, width: 1920, height: 1080, settings })) as f32;
    let (few, usual, many) = (count(&few), count(&usual), count(&many));
    assert!((1700.0..=2048.0).contains(&usual), "{usual}");
    assert!((many / usual - 3.0).abs() < 0.1 && (few / usual - 0.25).abs() < 0.02, "{few} {usual} {many}");
}

#[test]
fn filling_a_view_keeps_the_simulation_and_passes_and_leaves_wide_pictures_alone() {
    let Some(mut initial) = scene(Language::Glsl) else { return };
    let now = LocalTime::new(2027, 6, 1, 12.);
    initial.advance(0., now);
    for (width, height, rotation, wide) in [
        (1216, 2640, 0, false),
        (1440, 1440, 0, false),
        (1920, 1080, 0, true),
        (3440, 1440, 2, true),
        (1080, 1920, 1, true),
        (1920, 1080, 3, false),
    ] {
        let draw = |tall_fill| {
            let settings = Settings { rotation, tall_fill, ..Settings::default() };
            let mut scene = initial.clone();
            scene.set_settings(&settings);
            scene.advance(1. / 60., now);
            let view = View { output: 0, width, height, settings: &settings };
            (view.drawn_sizes(), scene.frame(&view))
        };
        let (sizes, original) = draw(0.);
        for value in [0.5, 1.] {
            let (new, frame) = draw(value);
            assert!(new[0].0 == sizes[0].0 && new[0].1 <= sizes[0].1);
            let (columns, rows) = sizes[0];
            if columns < rows {
                assert_eq!(new[0].1 == columns, value == 1.);
                assert!((columns..rows).contains(&new[0].1));
            } else {
                assert_eq!(new[0], sizes[0]);
            }
            assert_eq!(new[1], sizes[1]);
            assert_eq!(original.passes.len(), frame.passes.len());
            assert_eq!(original.uploads.len(), frame.uploads.len());
            assert!(original.uploads[0] == frame.uploads[0]);
            assert_eq!(original == frame, wide);
        }
    }
}

#[test]
fn twisting_uses_the_same_mesh_background_edges_and_one_wave_for_the_whole_desk() {
    let Some(mut scene) = scene(Language::Glsl) else { return };
    let noon = LocalTime::new(2027, 6, 1, 12.);
    let settings = Settings { tall_fill: 1., ..Settings::default() };
    let mut draw = |wave_twist, region| {
        let settings = Settings { wave_twist, ..settings.clone() };
        scene.set_settings(&settings);
        scene.advance(0., noon);
        let view = View { output: 0, width: 1080, height: 2376, settings: &settings };
        let colors = scene.background_colours_for(noon, (view.width, view.height));
        (colors, scene.region(&view, region))
    };
    let (original, plain) = draw(0., [0., 0., 1., 1.]);
    let (colors, whole) = draw(1., [0., 0., 1., 1.]);
    assert_eq!(original, colors);
    assert!(plain.uploads == whole.uploads);
    assert!(plain.passes.iter().map(|p| p.draw).eq(whole.passes.iter().map(|p| p.draw)));
    let grid = |frame: &Frame| frame.passes.iter().find(|p| matches!(p.draw, Draw::Grid { .. })).unwrap().clone();
    assert_ne!(grid(&plain), grid(&whole));
    for x in [0., 0.5] {
        let (_, half) = draw(1., [x, 0., 0.5, 1.]);
        assert_eq!(grid(&half), grid(&whole));
    }
    assert!(draw(0., [0., 0., 1., 1.]).1 == plain);
}

#[test]
fn a_quarter_turn_draws_the_wave_for_the_other_shape() {
    let turned = Settings { rotation: 1, render_scale: 0.5, ..Settings::default() };
    assert_eq!(View { output: 0, width: 1080, height: 1920, settings: &turned }.size_of(Size::Wave), (960, 540));
    let half = Settings { rotation: 2, ..Settings::default() };
    assert_eq!(View { output: 0, width: 1080, height: 1920, settings: &half }.size_of(Size::Wave), (1080, 1920));
}

#[test]
fn a_picture_that_was_hidden_shows_the_present_sky_at_once() {
    let Some(mut woken) = scene(Language::Glsl) else { return };
    let Some(mut fresh) = scene(Language::Glsl) else { return };
    let at = |hour| LocalTime::new(2027, 1, 1, hour);
    woken.advance(0.0, at(12.0));
    draw(&mut woken, 1920, 1080);
    woken.wake(1.0);
    // The textures may still be there.
    for (scene, hour) in [(&mut woken, 23.0), (&mut fresh, 23.0)] {
        scene.advance(0.0, at(hour));
    }
    let (woken, fresh) = (draw(&mut woken, 1920, 1080), draw(&mut fresh, 1920, 1080));
    assert_eq!(woken.passes.len(), fresh.passes.len());
    assert!(woken.passes[0] == fresh.passes[0] && woken.passes.last() == fresh.passes.last());
}

#[test]
fn a_still_picture_shows_what_is_set_and_no_start_up() {
    let Some(mut still) = scene(Language::Glsl) else { return };
    let Some(mut plain) = scene(Language::Glsl) else { return };
    let noon = LocalTime::new(2027, 1, 1, 12.0);
    let picture = |scene: &mut Scene, settings: &Settings, hidden: Option<f32>| {
        scene.set_settings(settings);
        if let Some(hidden) = hidden {
            scene.wake(hidden);
        }
        scene.advance(0.0, noon);
        draw(scene, 1920, 1080)
    };
    let usual = Settings::default();
    let starting = Settings { boot_intro: true, ..Settings::default() };
    let first = picture(&mut plain, &usual, None);
    // Hidden for a while, the start-up goes on where it was.
    assert!(picture(&mut still, &starting, Some(3.0)) != first && !still.is_calm());
    let shown = picture(&mut still, &starting, Some(f32::INFINITY));
    assert!(still.is_calm() && shown.passes[0] == first.passes[0]);
    // Every change shows, although no time passes.
    for changed in [Settings { month: 7, ..starting.clone() }, Settings { time_of_day: 4, ..starting.clone() }] {
        let shown = picture(&mut still, &changed, Some(f32::INFINITY));
        let Some(mut fresh) = scene(Language::Glsl) else { return };
        let wanted = picture(&mut fresh, &Settings { boot_intro: false, ..changed }, None);
        assert!(shown.passes[0] == wanted.passes[0] && shown.passes[0] != first.passes[0]);
        assert_eq!(shown.passes.len(), wanted.passes.len());
    }
}

#[test]
fn the_background_tells_its_colours() {
    let Some(mut scene) = scene(Language::Glsl) else { return };
    let at = |month, hour| LocalTime::new(2027, month, 1, hour);
    let bright = |[top, bottom]: [Rgb; 2]| [top, bottom].map(|color| color.0.iter().sum::<f32>());
    // The front end has the pictures by then.
    scene.forget_sources();
    let (day, night) = (scene.background_colours(at(6, 12.0)), scene.background_colours(at(6, 0.0)));
    assert!(
        bright(day).iter().zip(bright(night)).all(|(day, night)| *day > night && night >= 0.0),
        "{day:?} {night:?}"
    );
    assert!(day.iter().flat_map(|color| color.0).all(|v| (0.0..=1.0).contains(&v)));
    let close = |a: [Rgb; 2], b: [Rgb; 2]| {
        a.iter().flat_map(|c| c.0).zip(b.iter().flat_map(|c| c.0)).all(|(a, b)| (a - b).abs() < 1e-5)
    };
    assert!(!close(day, scene.background_colours(at(12, 12.0))));
    let noon = at(6, 12.0);
    assert_eq!(day, scene.background_colours_for(noon, (1216, 2640)));
    scene.set_settings(&Settings { tall_fill: 1.0, ..Settings::default() });
    assert_eq!(day, scene.background_colours_for(noon, (1920, 1080)));
    assert!(!close(day, scene.background_colours_for(noon, (1216, 2640))));
    // Fixed choices count more than the clock.
    scene.set_settings(&Settings { month: 6, time_of_day: 2, ..Settings::default() });
    assert!(close(day, scene.background_colours(at(12, 0.0))));
    scene.set_settings(&Settings { saturation: 0.0, ..Settings::default() });
    let grey = scene.background_colours(at(6, 12.0));
    assert!(grey.iter().all(|Rgb([r, g, b])| (r - g).abs() < 1e-5 && (g - b).abs() < 1e-5));
    scene.set_settings(&Settings { brightness: 0.0, ..Settings::default() });
    assert!(close([Rgb::hex(0); 2], scene.background_colours(at(6, 12.0))));

    // The user's own are exactly those that the picture gets.
    let mut own = Settings { color_mode: 1, color_night: true, hue_shift: 40.0, ..Settings::default() };
    for (time_of_day, hour) in [(0, 12.0), (0, 2.0), (0, 18.0), (4, 2.0)] {
        own.time_of_day = time_of_day;
        scene.set_settings(&own);
        scene.wake(0.0);
        scene.advance(0.0, at(6, hour));
        let frame = scene.frame(&View { output: 0, width: 640, height: 360, settings: &own });
        let [top, bottom] = scene.background_colours(at(6, hour));
        let drawn = &frame.passes[0].uniforms;
        assert!(close([top, bottom], [0, 1].map(|i| Rgb([drawn[i][0], drawn[i][1], drawn[i][2]]))));
        own.hue_shift = 0.0;
    }
    assert!(close(scene.background_colours(at(6, 2.0)), [own.color_top, own.color_bottom]));
    own.time_of_day = 0;
    scene.set_settings(&own);
    assert!(close(scene.background_colours(at(6, 2.0)), [own.color_night_top, own.color_night_bottom]));
}
