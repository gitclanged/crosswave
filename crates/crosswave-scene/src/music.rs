//! Modulate only what is drawn. Neither the particle launch velocities nor the
//! underlying cloth clock should depend on the music or the number of displays.

use std::f32::consts::TAU;

use crosswave_core::clock::smoothstep;
use crosswave_core::cloth::{POINTS, STRANDS};
use crosswave_core::music::{Analyser, Levels};
use crosswave_core::settings::Settings;
use crosswave_core::surface::spline;
use crosswave_core::trace::{COLUMNS, ROWS, Range};

use crate::Scene;
use crate::births::threads;
use crate::pass::Vec4;

/// Height of the loudest sound on the ribbon at the usual strength, as a share of half the height of the picture.
const LIFT: f32 = 0.5;
/// The same for sparkles. They should float with the sound, not shake.
const DANCE: f32 = 0.1;
/// Extra sparkles for each step: at full loudness, with the loudest high notes, and at the height of a beat.
const BIRTHS: [f32; 3] = [8.0, 16.0, 90.0];
/// Distance of the threads that bass, middle and high notes have for themselves, in the same measure.
const THREADS: f32 = 0.16;
/// Seconds of each of the two steps in which the cloth follows the sound. One step would start with a jerk: cloth has
/// weight, so it gathers speed first.
const WEIGHT: f32 = 0.045;
/// What is left of the wave's own folds when sound shapes it.
const OWN_FOLDS: f32 = 0.3;

#[derive(Clone, Default)]
pub(super) struct Music {
    /// From 0 for the normal wave to 1 for the form of the sound.
    turned: f32,
    /// How much of the sound's form there is at the moment.
    fullness: f32,
    lift: f32,
    threads: f32,
    /// Height of the sound's form on extra ribbons.
    extra_lift: f32,
    dance: f32,
    /// Extra sparkles for each of their steps, and the part of one that is due.
    births: f32,
    due: f32,
    /// Heights for the wave and for the sparkles.
    sheet: Vec<Vec4>,
    phase: f32,
    speed: f32,
    /// How much higher the whole cloth swells and its crests roll: what the sound asks for, a step on the way, and now.
    moves: [[f32; 2]; 3],
    pulse: f32,
    flare: f32,
    /// Everything, no matter what the wave and the sparkles listen to, and what the sparkles and the colours hear.
    heard: Levels,
    near: Levels,
    colours: Levels,
    /// How much the music has to say, from 0 in silence to 1.
    says: f32,
}

/// What the wave, the sparkles, and the light with the colours listen to: shares of everything, bass, middle and high notes. Another choice takes a
/// second to arrive, or the picture would jump.
#[derive(Clone)]
pub(super) struct Listening([[f32; 4]; 3]);

/// Seconds for a change of what something listens to.
const TURNING: f32 = 1.0;

impl Listening {
    pub(super) fn new(settings: &Settings) -> Self {
        let only = |index: usize| {
            let range = Range::from_index(index);
            std::array::from_fn(|i| if Range::from_index(i) == range { 1.0 } else { 0.0 })
        };
        Self([settings.music_wave_range, settings.music_sparkle_range, settings.music_color_range].map(only))
    }

    pub(super) fn advance(&mut self, seconds: f32, settings: &Settings) {
        let Self(wanted) = Self::new(settings);
        for (share, wanted) in self.0.as_flattened_mut().iter_mut().zip(wanted.as_flattened()) {
            *share += (wanted - *share).clamp(-seconds / TURNING, seconds / TURNING);
        }
    }

    /// What the wave hears, then the sparkles, then the light and the colours.
    fn heard(&self, levels: Levels) -> [Levels; 3] {
        self.0.map(|shares| {
            // Chords belong to the whole song.
            let mut sum = Levels { harmony: levels.harmony, ..Levels::default() };
            for (i, share) in shares.into_iter().enumerate().filter(|(_, share)| *share > 0.0) {
                let part = levels.heard(Range::from_index(i));
                sum.bass += share * part.bass;
                sum.mid += share * part.mid;
                sum.treble += share * part.treble;
                sum.level += share * part.level;
                sum.beat += share * part.beat;
                sum.hit += share * part.hit;
                sum.riff += share * part.riff;
                sum.pick += share * part.pick;
                sum.pitch += share * part.pitch;
            }
            sum
        })
    }
}

/// How strong one effect is. Low settings count in full, and high ones less, so that two of them together do not fling
/// the wave off the screen.
pub(crate) fn strength(part: f32, settings: &Settings) -> f32 {
    let product = part * settings.music_strength;
    product.min(product.sqrt())
}

impl Scene {
    /// Supply one smoothed sample before advancing the scene, shared by its displays.
    pub fn set_music(&mut self, levels: Levels) {
        let settings = &self.directed;
        if !settings.music_enabled || levels == Levels::default() {
            self.music = None;
            return;
        }
        if self.music.is_none() {
            self.listening = Listening::new(settings);
        }
        self.music.get_or_insert_default().update(levels, self.listening.heard(levels), settings);
    }

    /// The same for everything that the analyser knows. The wave may still be on its way back when all is quiet.
    pub fn set_sound(&mut self, levels: Levels, sound: &Analyser) {
        self.directed.clone_from(sound.settings());
        self.set_music(levels);
        let settings = &self.directed;
        let Some(([turned, fullness], sheet)) =
            sound.trace().filter(|([turned, _], _)| settings.music_enabled && *turned > 0.0)
        else {
            if let Some(music) = &mut self.music {
                (music.turned, music.lift, music.threads, music.dance, music.extra_lift) = (0.0, 0.0, 0.0, 0.0, 0.0);
            }
            return;
        };
        let music = self.music.get_or_insert_default();
        if levels == Levels::default() {
            music.update(levels, [levels; 3], settings);
        }
        // The sound only takes the place of the wave's own folds as far as it moves the wave.
        let takes = strength(settings.music_wave, settings).min(1.0);
        let strength = |part: f32| turned * strength(part, settings);
        let [formed, ribbons_formed] = self.show.formed();
        music.turned = turned * takes * formed;
        music.fullness = fullness;
        // The form itself has the same height for loud and soft songs, so the beat comes from here.
        let [heard, ..] = self.listening.heard(levels);
        let punch = 0.6 + 0.3 * heard.level + 0.35 * heard.beat;
        music.lift = LIFT * punch * strength(settings.music_wave) * formed;
        // They close a little earlier than the form lies down, or two empty threads would stay.
        music.threads = THREADS * turned * strength(settings.music_wave) * self.show.opening() * self.show.open();
        music.says = music.says.max(turned * fullness);
        music.extra_lift = 1.2 * LIFT * punch * strength(1.0) * ribbons_formed;
        music.dance = DANCE * strength(settings.music_dance);
        music.sheet.clear();
        music.sheet.extend(sheet);
    }
}

impl Music {
    fn update(&mut self, levels: Levels, [wave_hears, sparkles_hear, colours_hear]: [Levels; 3], settings: &Settings) {
        let clean = |value: f32| if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        let parts = |levels: Levels| [levels.bass, levels.mid, levels.treble, levels.level, levels.beat].map(clean);
        (self.heard, self.near, self.colours) = (levels, sparkles_hear, colours_hear);
        self.says = smoothstep((clean(levels.level) - 0.05) / 0.25);
        let [bass, _, _, level, beat] = parts(colours_hear);
        let strength = |part: f32| strength(part, settings);
        let wave = strength(settings.music_wave);
        self.pulse = strength(settings.music_light)
            * (0.22 * level + 0.23 * bass + 0.55 * beat + 0.2 * clean(colours_hear.riff * colours_hear.pick)).min(1.0);
        let [_, _, treble, level, beat] = parts(sparkles_hear);
        let [steady, bright, burst] = BIRTHS;
        // The square keeps quiet passages calm.
        self.births = settings.music_births
            * settings.music_strength
            * (steady * level * level + bright * treble * treble + burst * beat * beat);
        self.flare = strength(settings.music_sparkles) * (0.45 * treble + 0.55 * beat);
        let [bass, mid, _, level, beat] = parts(wave_hears);
        self.speed = 0.48 + 0.38 * level + 0.22 * mid;
        self.moves[0] =
            [wave * (0.24 * bass + 0.10 * mid + 0.09 * beat), wave * (0.11 * bass + 0.045 * level + 0.055 * beat)];
    }

    /// Whether the wave is as the console shows it, apart from ripples and riffs.
    pub(super) fn rests(&self) -> bool {
        self.turned == 0.0 && self.lift == 0.0 && self.moves[self.moves.len() - 1] == [0.0; 2]
    }

    /// How much of the wave still looks like the console's.
    pub(super) fn plain(&self) -> f32 {
        1.0 - self.turned
    }

    pub(super) fn lift(&self) -> f32 {
        self.lift
    }

    pub(super) fn threads(&self) -> f32 {
        self.threads
    }

    pub(super) fn extra_lift(&self) -> f32 {
        self.extra_lift
    }

    pub(super) fn heard(&self) -> Levels {
        self.heard
    }

    pub(super) fn near(&self) -> Levels {
        self.near
    }

    /// What the colours hear. How loud the music is counts for them in any case.
    pub(super) fn colours(&self) -> Levels {
        Levels { level: self.heard.level, ..self.colours }
    }

    pub(super) fn says(&self) -> f32 {
        self.says
    }

    pub(super) fn dance(&self) -> f32 {
        self.dance
    }

    /// The number of extra sparkles for the next step.
    pub(super) fn births(&mut self) -> usize {
        self.due += self.births;
        let births = self.due as usize;
        self.due = self.due.fract();
        births
    }

    /// How far the form of the sound lifts a place of the cloth, as a share of half the height of the picture.
    /// Both coordinates run from 0 to 1, across the screen and from the front edge to the back. `open`: how far the ribbon
    /// has opened into three threads.
    pub(super) fn lift_at(&self, across: f32, depth: f32, open: f32) -> f32 {
        if self.lift == 0.0 {
            return 0.0;
        }
        let [middle, top] = threads(depth);
        let at = |column: usize, row: usize| {
            let [bass, _, voice, high] = self.sheet[row * COLUMNS + column];
            bass + open * ((1.0 - middle) * bass + (middle - top) * voice + top * high - bass)
        };
        // As smooth as in `glue/trace_wave.glsl`. A straight line would cut the corners of a sharp form.
        let near = |place: f32, last: usize| {
            let place = place.clamp(0.0, 1.0) * last as f32;
            let first = place as usize;
            let weights = spline(place.fract());
            std::array::from_fn::<_, 4, _>(|i| ((first + i).saturating_sub(1).min(last), weights[i]))
        };
        let (columns, rows) = (near(across, COLUMNS - 1), near(depth, ROWS - 1));
        let height = rows
            .iter()
            .map(|&(row, share)| share * columns.iter().map(|&(column, share)| share * at(column, row)).sum::<f32>());
        self.threads * (middle + top - 1.0) + self.lift * height.sum::<f32>()
    }

    /// How far sparkles at this place of the screen bounce with the sound, about as in `glue/sparkle.vert.glsl`. Theirs come
    /// from different moments of the past half of the sheet, and this is the one in the middle.
    pub(super) fn bounce_at(&self, across: f32, up: f32) -> f32 {
        if self.dance == 0.0 {
            return 0.0;
        }
        let column = (across.clamp(0.0, 1.0) * (COLUMNS - 1) as f32).round() as usize;
        self.dance * (1.0 - up.abs()).max(0.0).powi(2) * self.sheet[ROWS / 4 * COLUMNS + column][1]
    }

    /// The form of the sound, if anything shows it.
    pub(super) fn sheet(&self) -> Option<Vec<Vec4>> {
        (self.lift != 0.0 || self.dance != 0.0 || self.extra_lift != 0.0).then(|| self.sheet.clone())
    }

    pub(super) fn advance(&mut self, seconds: f32) {
        self.phase = (self.phase + seconds * self.speed).fract();
        let near = 1.0 - (-seconds / WEIGHT).exp();
        for step in 1..self.moves.len() {
            for (i, wanted) in self.moves[step - 1].into_iter().enumerate() {
                self.moves[step][i] += (wanted - self.moves[step][i]) * near;
            }
        }
    }

    pub(super) fn bend(&self, net: &mut [Vec4]) {
        if self.turned > 0.0 {
            // The form of the sound needs a calm cloth. Its own folds lie down around its middle height.
            let middle = net.iter().map(|point| point[1] / point[3]).sum::<f32>() / net.len() as f32;
            let keep = 1.0 - self.turned * self.fullness * (1.0 - OWN_FOLDS);
            for point in net.iter_mut() {
                let level = middle * point[3];
                point[1] = level + (point[1] - level) * keep;
            }
        }
        let [.., moves] = self.moves;
        if moves == [0.0; 2] {
            return;
        }
        let [swell, ripple] = moves.map(|amount| amount * self.plain());
        // Each strand gets a slightly different lift, so the folds roll as a crest
        // travels along the ribbon. Work before user placement, in projected units.
        for column in 0..POINTS {
            let along = column as f32 / (POINTS - 1) as f32;
            let (crest, slope) = (TAU * (1.65 * along + self.phase)).sin_cos();
            for (row, point) in net[column..].iter_mut().step_by(POINTS).enumerate() {
                let across = row as f32 / (STRANDS - 1) as f32 - 0.5;
                let lift = ripple * (crest + 0.65 * across * slope);
                point[1] = point[1] * (1.0 + swell) + point[3] * lift;
            }
        }
    }

    pub(super) fn light(&self, light: &mut [Vec4; 3], effects: &mut Vec4, glare: f32) {
        // The final pass runs on every image. Keep the cached glow at its usual
        // exposure and add the extra light right side up, over the moving ribbon.
        light[0][2] += 0.09 * self.pulse;
        for colour in &mut light[1..] {
            for channel in &mut colour[..3] {
                *channel *= 1.0 + 0.62 * self.pulse;
            }
        }
        effects[0] += glare * 0.85 * self.pulse;
    }

    /// Factors for the size and the brightness of the sparkles.
    pub(super) fn burst(&self) -> (f32, f32) {
        (1.0 + 0.42 * self.flare, 1.0 + 1.1 * self.flare)
    }
}
