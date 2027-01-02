//! A short history of the inputs to drawing. No second simulation, back buffers or audio samples.
use super::{Fading, Look, Scene, Settings, Show, Sparkles, Swarm, Vec4, View, colors, music, pass::Frame};
use std::{collections::VecDeque, sync::Arc};

/// A single list keeps saving and restoring symmetrical. The cloth itself never travels back in time.
/// The two large pools share their storage until the next simulation step writes to them.
macro_rules! drawing {
    ($($field:ident: $ty:ty),+ $(,)?) => {
        struct Sample {
            time: f64,
            net: Option<Box<(crosswave_core::wave::Net, f64)>>,
            $($field: $ty,)+
        }

        impl Sample {
            fn take(time: f64, scene: &Scene) -> Self {
                Self { time, net: Some(Box::new((scene.wave.net(), scene.wave.elapsed()))), $($field: scene.$field.clone(),)+ }
            }

            fn exchange(&mut self, scene: &mut Scene) {
                std::mem::swap(&mut self.net, &mut scene.recorded);
                $(std::mem::swap(&mut self.$field, &mut scene.$field);)+
            }
        }
    };
}

drawing! {
    directed: Settings, look: Option<Look>, intro: Option<f32>, sky: Fading, turn: f32,
    music: Option<music::Music>, show: Show, colours: colors::Colours, middle: f32,
    swarm: [Swarm; 2], pending: f32, sparkles: Arc<Sparkles>, sparks: Option<Arc<Sparkles>>,
}

#[derive(Default)]
pub struct Timeline {
    samples: VecDeque<Sample>,
    now: f64,
    uploaded: Option<f64>,
}

impl Timeline {
    /// Call after advance. Bound memory even if several fast displays advance the clock in very small increments.
    pub fn record(&mut self, scene: &mut Scene, seconds: f32, longest_ms: f32) {
        self.now += f64::from(seconds);
        if self.samples.back().is_some_and(|last| self.now - last.time < 0.0009) {
            return;
        }
        // The next step needs the current centre for births even if every display is delayed.
        if scene.music.is_some() && scene.settings.wave_enabled {
            scene.projected(&scene.look().line);
        }
        let start = self.now - f64::from(longest_ms) / 1000.;
        while self.samples.get(1).is_some_and(|s| s.time <= start) {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample::take(self.now, scene));
    }

    /// `rate`: how many moments come along per second, or 0 if nobody knows. Without rounding to whole ones, a delay
    /// halfway between two of them would pick now the earlier and now the later one, and the picture would stutter.
    fn nearest(&self, delay_ms: f32, rate: u32) -> Option<usize> {
        let every = if rate == 0 { 0. } else { 1000. / rate as f32 };
        let delay_ms = if every > 0. { (delay_ms / every).round() * every } else { delay_ms };
        if delay_ms <= 0. {
            return None;
        }
        let wanted = self.now - f64::from(delay_ms) / 1000.;
        let i = self.samples.partition_point(|s| s.time < wanted);
        let earlier = i.saturating_sub(1);
        let first = self.samples.get(earlier)?;
        Some(if self.samples.get(i).is_some_and(|s| s.time - wanted < wanted - first.time) { i } else { earlier })
    }

    /// Seconds behind the live picture, so the timing bar follows the sample that is actually drawn.
    pub fn age(&self, delay_ms: f32, rate: u32) -> f64 {
        self.nearest(delay_ms, rate).map_or(0., |i| self.now - self.samples[i].time)
    }

    /// Each delay owns its drawn textures. Uploads belong to the show, so a switch between moments must
    /// invalidate the three uploads together, including when returning to the live picture.
    pub fn frame(&mut self, scene: &mut Scene, view: &View<'_>, region: Vec4, rate: u32) -> Frame {
        let sample = self.nearest(view.settings.desk_delay, rate).map(|i| &mut self.samples[i]);
        let time = sample.as_ref().map(|s| s.time);
        if time != self.uploaded {
            scene.forget_uploads();
            self.uploaded = time;
        }
        let Some(sample) = sample else { return scene.region(view, region) };
        sample.exchange(scene);
        let frame = scene.region(view, region);
        sample.exchange(scene);
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pass::Language;
    use crosswave_core::{clock::LocalTime, music::Levels, settings::MUSIC_MANUAL};

    fn scene(settings: &Settings) -> Option<Scene> {
        let Some(file) = std::env::var_os("CROSSWAVE_PACK") else {
            eprintln!("Set CROSSWAVE_PACK to check recorded moments.");
            return None;
        };
        let assets = crosswave_assets::Assets::from_bytes(&std::fs::read(file).unwrap()).unwrap();
        let mut scene = Scene::new(&assets, Language::Hlsl).unwrap();
        scene.forget_sources();
        scene.set_settings(settings);
        Some(scene)
    }

    #[test]
    fn keeps_a_bracket_at_five_hundred_hz_and_does_not_grow_on_pause() {
        let Some(mut scene) = scene(&Settings::DEFAULT) else { return };
        let mut timeline = Timeline::default();
        let noon = LocalTime::new(2027, 1, 1, 12.);
        assert_eq!(timeline.nearest(10., 0), None);
        scene.advance(0., noon);
        for _ in 0..1000 {
            timeline.record(&mut scene, 0., 100.);
        }
        assert_eq!(timeline.samples.len(), 1);
        assert_eq!(timeline.nearest(100., 0), Some(0));
        assert_eq!(timeline.age(100., 0), 0.);
        for _ in 0..200 {
            scene.advance(0.002, noon);
            timeline.record(&mut scene, 0.002, 100.);
        }
        assert!(timeline.samples.len() <= 52);
        for delay in [1., 4., 17., 52., 99., 100.] {
            let i = timeline.nearest(delay, 0).unwrap();
            let error = (timeline.now - timeline.samples[i].time) * 1000. - f64::from(delay);
            assert!(error.abs() <= 1.001, "{delay} ms, error {error}");
        }
        scene.advance(1., noon);
        timeline.record(&mut scene, 1., 100.);
        assert_eq!(timeline.samples.len(), 2);
        assert_eq!(timeline.nearest(100., 0), Some(1));
    }

    #[test]
    fn switching_moments_restores_every_pass_and_upload_including_music() {
        for wave_twist in [0., 1.] {
            check_recording(wave_twist);
        }
    }

    fn check_recording(wave_twist: f32) {
        let settings = Settings {
            wave_twist,
            music_enabled: true,
            music_mode: MUSIC_MANUAL,
            music_colors: 1.,
            hue_cycle: 2.,
            ..Settings::default()
        };
        let Some(mut scene) = scene(&settings) else { return };
        let mut timeline = Timeline::default();
        let mut expected = None;
        let mut sound = crosswave_core::music::Analyser::default();
        let now = LocalTime::new(2027, 3, 13, 13.);
        let region = [0.13, 0.02, 0.21, 0.87];
        for i in 0..=12 {
            let level = 0.3 + i as f32 * 0.05;
            let samples: Vec<_> = (0..480).map(|k| level * (k as f32 * 0.07).sin()).collect();
            sound.pcm(&samples, 48000, 1);
            sound.follow(0.01, &settings);
            scene.set_sound(
                Levels { bass: level, mid: level, treble: level, level, beat: level, ..Default::default() },
                &sound,
            );
            scene.advance(0.01, now);
            timeline.record(&mut scene, 0.01, 100.);
            if i == 4 {
                expected = Some(scene.clone());
            }
        }
        let past = Settings { desk_delay: 76., ..settings.clone() };
        assert!((timeline.age(past.desk_delay, 0) - 0.08).abs() < 1e-6);
        assert_eq!(timeline.age(0., 0), 0.);
        let view = View { settings: &past, width: 1700, height: 700, output: 1 };
        let old = expected.unwrap().region(&view, region);
        let live = View { settings: &settings, output: 0, ..view };
        let latest = scene.clone().region(&live, region);
        assert!(old != latest);
        assert!(old.passes.iter().any(|p| scene.programs()[p.program].name == "picture_afterglow"));
        assert!(old.passes.iter().any(|p| scene.programs()[p.program].name == "sparkles"));
        assert!(timeline.frame(&mut scene, &view, region, 0) == old);
        assert!(timeline.frame(&mut scene, &live, region, 0) == latest);
        let repeat = timeline.frame(&mut scene, &live, region, 0);
        assert!(repeat.uploads.is_empty());
        assert!(repeat.passes.iter().all(|p| p.output == crate::pass::Output::Screen));
    }

    #[test]
    fn a_delay_between_two_moments_moves_evenly() {
        let Some(mut scene) = scene(&Settings::DEFAULT) else { return };
        let noon = LocalTime::new(2027, 1, 1, 12.);
        // Images come a little early or late, as from a real timer.
        for (rate, delay) in [(125, 12.), (125, 20.), (125, 10.), (500, 11.), (500, 13.), (60, 9.)] {
            let every = 1. / rate as f64;
            let mut timeline = Timeline::default();
            let (mut clock, mut shown) = (0., Vec::new());
            for i in 0..120 {
                let at = i as f64 * every + [0., 0.0002, -0.0002, 0.0001, 0.0003][i % 5];
                timeline.record(&mut scene, (at - clock).max(0.) as f32, delay + 9.);
                clock = at;
                shown.push(timeline.now - timeline.age(delay, rate));
            }
            scene.advance(0., noon);
            for pair in shown[40..].windows(2) {
                let step = (pair[1] - pair[0]) / every;
                assert!((0.7..1.3).contains(&step), "{rate} images, {delay} ms: a step of {step}");
            }
        }
    }
}
