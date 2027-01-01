//! Prints what one image costs on the processor: `cargo run --release -p crosswave-scene --example cost -- PACK`.

use std::hint::black_box;
use std::time::{Duration, Instant};

use crosswave_assets::Assets;
use crosswave_core::clock::LocalTime;
use crosswave_core::settings::Settings;
use crosswave_scene::pass::Language;
use crosswave_scene::{Scene, View};

const IMAGES: u32 = 2000;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("Name the asset pack.")?;
    let assets = Assets::from_bytes(&std::fs::read(path)?)?;
    let start = Instant::now();
    let mut scene = Scene::new(&assets, Language::Hlsl)?;
    let time = LocalTime::new(2027, 1, 1, 12.0);
    scene.advance(0.0, time);
    println!("start: {:?}", start.elapsed());

    let settings = Settings::default();
    let view = View { output: 0, width: 1920, height: 1080, settings: &settings };
    for rate in [60.0, 240.0] {
        let (mut simulation, mut passes) = (Duration::ZERO, Duration::ZERO);
        for _ in 0..IMAGES {
            let start = Instant::now();
            scene.advance(1.0 / rate, time);
            let advanced = Instant::now();
            black_box(scene.frame(&view));
            simulation += advanced - start;
            passes += advanced.elapsed();
        }
        println!(
            "{rate} images per second: simulation {:?}, pass list {:?} each",
            simulation / IMAGES,
            passes / IMAGES
        );
    }
    Ok(())
}
