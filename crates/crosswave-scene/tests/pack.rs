//! Runs the scene with a real asset pack, which cannot be part of the repository. Without `CROSSWAVE_PACK` these tests
//! pass without doing anything.

use crosswave_assets::Assets;
use crosswave_core::clock::LocalTime;
use crosswave_core::settings::Settings;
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
fn a_quarter_turn_draws_the_wave_for_the_other_shape() {
    let turned = Settings { rotation: 1, render_scale: 0.5, ..Settings::default() };
    assert_eq!(View { output: 0, width: 1080, height: 1920, settings: &turned }.size_of(Size::Wave), (960, 540));
    let half = Settings { rotation: 2, ..Settings::default() };
    assert_eq!(View { output: 0, width: 1080, height: 1920, settings: &half }.size_of(Size::Wave), (1080, 1920));
}
