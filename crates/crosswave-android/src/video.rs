//! Frame times are integer indices. Neither simulation nor lighting consults the
//! wall clock again after the recording starts.
use crate::viewport::Viewport;
use crosswave_assets::Assets;
use crosswave_core::clock::LocalTime;
use crosswave_scene::{Scene, pass::Language};

const TICKS_PER_SECOND: u32 = 60;
/// Guides to the theme picker of OnePlus tell people to cut videos to six seconds. A little less leaves it nothing to cut,
/// which would spoil the seam.
const SECONDS: u32 = 5;

#[derive(Clone, Copy)]
pub struct Timeline {
    fps: u32,
}

pub struct Sample {
    pub nanos: i64,
    pub tick: u32,
    pub ahead_tick: u32,
    pub ahead_weight: f32,
}

impl Timeline {
    pub fn new(fps: u32) -> Option<Self> {
        matches!(fps, 30 | 60).then_some(Self { fps })
    }

    pub fn count(self) -> u32 {
        self.fps * SECONDS
    }

    pub fn sample(self, index: u32) -> Option<Sample> {
        if index >= self.count() {
            return None;
        }
        let overlap = self.fps * 3 / 2;
        let t = index.min(overlap - 1) as f32 / (overlap - 1) as f32;
        let tick = index * (TICKS_PER_SECOND / self.fps);
        Some(Sample {
            nanos: i64::from(index) * 1_000_000_000 / i64::from(self.fps),
            tick,
            ahead_tick: tick + TICKS_PER_SECOND * SECONDS,
            // Zero slope at both ends prevents a pulse in brightness or velocity.
            ahead_weight: 1.0 - t * t * (3.0 - 2.0 * t),
        })
    }
}

struct Track {
    scene: Scene,
    tick: u32,
}

impl Track {
    fn advance_to(&mut self, tick: u32, time: LocalTime) {
        while self.tick < tick {
            self.scene.advance(1.0 / TICKS_PER_SECOND as f32, time);
            self.tick += 1;
        }
    }
}

pub struct Recording {
    view: Viewport,
    time: LocalTime,
    timeline: Timeline,
    index: u32,
    current: Track,
    ahead: Option<Track>,
}

pub struct Picture<'a> {
    pub view: &'a Viewport,
    pub current: &'a mut Scene,
    pub ahead: Option<&'a mut Scene>,
    pub sample: Sample,
}

impl Recording {
    pub fn new(
        assets: &Assets,
        timeline: Timeline,
        time: LocalTime,
        mut view: Viewport,
    ) -> Result<Self, crosswave_scene::Error> {
        // An opening fade would restart on every repeat. Record the settled wallpaper.
        view.settings.boot_intro = false;
        // A silent video has no music to follow.
        view.settings.music_enabled = false;
        let track = || -> Result<_, crosswave_scene::Error> {
            let mut scene = Scene::new(assets, Language::Glsl)?;
            scene.set_settings(&view.settings);
            scene.advance(0.0, time);
            Ok(Track { scene, tick: 0 })
        };
        Ok(Self { time, timeline, index: 0, current: track()?, ahead: Some(track()?), view })
    }

    pub fn next_picture(&mut self) -> Option<Picture<'_>> {
        let sample = self.timeline.sample(self.index)?;
        self.index += 1;
        self.current.advance_to(sample.tick, self.time);
        if sample.ahead_weight == 0.0 {
            self.ahead = None;
        }
        if let Some(ahead) = &mut self.ahead {
            ahead.advance_to(sample.ahead_tick, self.time);
            // One GPU resource set serves both simulations during the overlap.
            ahead.scene.forget_textures();
            self.current.scene.forget_textures();
        }
        Some(Picture {
            view: &self.view,
            current: &mut self.current.scene,
            ahead: self.ahead.as_mut().map(|track| &mut track.scene),
            sample,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crosswave_core::settings::Settings;

    #[test]
    fn exactly_five_seconds_at_both_rates_without_a_duplicate_endpoint() {
        assert!(Timeline::new(0).is_none());
        for fps in [30, 60] {
            let timeline = Timeline::new(fps).unwrap();
            let n = 5 * fps;
            assert_eq!(timeline.count(), n);
            for i in 0..n {
                let p = timeline.sample(i).unwrap();
                assert_eq!(p.nanos, i64::from(i) * 1_000_000_000 / i64::from(fps));
                assert_eq!(p.tick, i * 60 / fps);
                assert_eq!(p.ahead_tick - p.tick, 300);
            }
            assert!(timeline.sample(n).is_none());
            let first = timeline.sample(0).unwrap();
            let last = timeline.sample(n - 1).unwrap();
            assert_eq!(last.tick + 60 / fps, first.ahead_tick);
        }
    }

    #[test]
    fn overlap_starts_entirely_ahead_and_ends_entirely_on_the_main_track() {
        for fps in [30, 60] {
            let t = Timeline::new(fps).unwrap();
            let overlap = fps * 3 / 2;
            let weight = |i| t.sample(i).unwrap().ahead_weight;
            assert_eq!(weight(0), 1.);
            assert_eq!(weight(overlap - 1), 0.);
            for i in 1..overlap {
                assert!(weight(i) < weight(i - 1));
                assert!((weight(i) + weight(overlap - 1 - i) - 1.).abs() < 1e-6);
            }
            assert!((overlap..t.count()).all(|i| weight(i) == 0.));
        }
    }

    #[test]
    fn one_more_step_at_the_end_reaches_the_first_wave_and_sparkles() {
        let Some(path) = std::env::var_os("CROSSWAVE_PACK") else {
            eprintln!("Set CROSSWAVE_PACK to test recording continuity");
            return;
        };
        let assets = crate::import::load_assets(std::path::Path::new(&path)).unwrap();
        let time = LocalTime::new(2027, 3, 14, 7.25);
        let uploads = |view: &Viewport, scene: &mut Scene| {
            scene.forget_textures();
            view.frame(scene).uploads.into_iter().map(|u| u.data).collect::<Vec<_>>()
        };
        for fps in [30, 60] {
            let timeline = Timeline::new(fps).unwrap();
            let settings = Settings { boot_intro: true, music_enabled: true, ..Settings::default() };
            let view = Viewport::new(&settings, (1080, 2400));
            let mut recording = Recording::new(&assets, timeline, time, view).unwrap();
            let start = recording.next_picture().unwrap();
            assert!(!start.view.settings.boot_intro && !start.view.settings.music_enabled);
            let first = uploads(start.view, start.ahead.unwrap());
            assert!(!first.is_empty());
            for _ in 1..timeline.count() {
                let picture = recording.next_picture().unwrap();
                let _ = picture.view.frame(picture.current);
            }
            assert!(recording.next_picture().is_none());
            assert!(recording.ahead.is_none());
            recording.current.advance_to(300, time);
            // Never include any contents of the user's pack in diagnostics.
            assert!(first == uploads(&recording.view, &mut recording.current.scene));
        }
    }
}
