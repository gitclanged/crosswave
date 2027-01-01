//! Which chord the music plays, as a place on the circle of fifths. Chords that share notes are neighbours there, so a
//! colour wheel laid over it gives related chords related colours.
//!
//! One resonator for each semitone swings with its tone and hardly with others. That needs no blocks of samples, costs
//! little, and its view of time suits each pitch: short for high tones and longer for deep ones.

use std::f32::consts::TAU;

/// Samples per second that the resonators get. Chords are below half of that.
const RATE: f32 = 4000.0;
/// From the F sharp below the bass clef's middle, 92.5 Hz. Kicks are deeper, and most overtones are higher.
const LOWEST: f32 = 42.0;
const NOTES: usize = 48;
/// How narrow the resonators are: the share of its frequency within which one swings at full strength.
const WIDTH: f32 = 0.018;
/// Seconds between two looks at them, and seconds that a new chord takes to be believed.
const LOOK: f32 = 0.02;
const BELIEVED: f32 = 0.22;

#[derive(Clone)]
pub(crate) struct Harmony {
    /// Two in a row for each note, as real and imaginary parts. One alone would hear its neighbours too well.
    state: [[f32; NOTES]; 4],
    /// What one step does to them: a turn and a little loss.
    turn: [[f32; NOTES]; 2],
    gain: [f32; NOTES],
    /// Two simple low passes and the average of the samples that make one for the resonators.
    smooth: [f32; 2],
    pace: f32,
    sum: f32,
    count: u32,
    every: u32,
    steps: u32,
    place: [f32; 2],
}

impl Harmony {
    pub fn new(rate: u32) -> Self {
        let every = (rate as f32 / RATE).round().max(1.0) as u32;
        let step = rate as f32 / every as f32;
        let hertz = |i: usize| 440.0 * ((LOWEST + i as f32 - 69.0) / 12.0).exp2();
        let loss = |i: usize| (-TAU * 0.5 * WIDTH * hertz(i) / step).exp();
        let angle = |i: usize| TAU * hertz(i) / step;
        // Tones that this rate cannot carry stay silent.
        let carried = |i: usize| f32::from(u8::from(hertz(i) < 0.45 * step));
        Self {
            state: [[0.0; NOTES]; 4],
            turn: [
                std::array::from_fn(|i| loss(i) * angle(i).cos()),
                std::array::from_fn(|i| loss(i) * angle(i).sin()),
            ],
            gain: std::array::from_fn(|i| carried(i) * (1.0 - loss(i))),
            smooth: [0.0; 2],
            pace: 1.0 - (-TAU * 1300.0 / rate as f32).exp(),
            sum: 0.0,
            count: 0,
            every,
            steps: 0,
            place: [0.0; 2],
        }
    }

    pub fn push(&mut self, sample: f32) {
        self.smooth[0] += (sample - self.smooth[0]) * self.pace;
        self.smooth[1] += (self.smooth[0] - self.smooth[1]) * self.pace;
        self.sum += self.smooth[1];
        self.count += 1;
        if self.count < self.every {
            return;
        }
        // Far below anything audible, but it keeps the resonators from counting in the slowest kind of numbers.
        let sample = self.sum / self.every as f32 + 1e-12;
        (self.sum, self.count) = (0.0, 0);
        let [a, b, c, d] = &mut self.state;
        let [cos, sin] = &self.turn;
        for i in 0..NOTES {
            let (x, y) = (a[i], b[i]);
            a[i] = x * cos[i] - y * sin[i] + sample * self.gain[i];
            b[i] = x * sin[i] + y * cos[i];
            let (x, y) = (c[i], d[i]);
            c[i] = x * cos[i] - y * sin[i] + a[i] * self.gain[i];
            d[i] = x * sin[i] + y * cos[i] + b[i] * self.gain[i];
        }
        self.steps += 1;
        if self.steps as f32 >= LOOK * RATE {
            self.steps = 0;
            self.look();
        }
    }

    /// The direction is the chord, where each twelfth of a turn is a fifth and C is 0. The length, from 0 to 1, tells how
    /// clear it is.
    pub fn place(&self) -> [f32; 2] {
        self.place
    }

    fn look(&mut self) {
        let [_, _, c, d] = &self.state;
        // Roots, because a chord is no less a chord when one of its notes is louder.
        let strength: [f32; NOTES] = std::array::from_fn(|i| c[i].hypot(d[i]).sqrt());
        let mut sum = [0.0; 2];
        let mut all = 1e-6;
        for i in 1..NOTES - 1 {
            // Only tones that stand out from their neighbours. Drums and noise are equally strong everywhere.
            let tone = (strength[i] - 0.6 * strength[i - 1].max(strength[i + 1])).max(0.0);
            let fifths = (7 * (LOWEST as usize + i)) % 12;
            let (sin, cos) = (TAU * fifths as f32 / 12.0).sin_cos();
            sum = [sum[0] + tone * cos, sum[1] + tone * sin];
            all += tone;
        }
        let share = strength.iter().sum::<f32>();
        // A clear major or minor chord comes to 0.64, and tones are about a third of all strength there.
        let clear = (4.0 * all / share.max(1e-3)).min(1.0);
        let pace = 1.0 - (-LOOK / BELIEVED).exp();
        let scale = 1.55 * clear / all;
        // A single note is clearer than any chord.
        let scale = scale / (scale * sum[0].hypot(sum[1])).max(1.0);
        for (place, sum) in self.place.iter_mut().zip(sum) {
            let now = scale * sum;
            *place += (if now.is_finite() { now } else { 0.0 } - *place) * pace;
        }
        if !self.state.as_flattened().iter().all(|v| v.is_finite()) {
            self.state = [[0.0; NOTES]; 4];
            self.smooth = [0.0; 2];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a second of these notes comes to, with overtones like those of most instruments. Turns, and how clear.
    fn chord(notes: &[f32], rate: u32) -> (f32, f32) {
        let mut harmony = Harmony::new(rate);
        for i in 0..rate {
            let t = i as f32 / rate as f32;
            let tone = |note: &f32| {
                let phase = TAU * ((440.0 * ((note - 69.0) / 12.0).exp2() * t) % 1.0);
                (1..5).map(|k| (phase * k as f32).sin() / (k * k) as f32).sum::<f32>()
            };
            harmony.push(0.1 * notes.iter().map(tone).sum::<f32>());
        }
        let [x, y] = harmony.place();
        ((y.atan2(x) / TAU).rem_euclid(1.0), x.hypot(y))
    }

    fn apart(a: f32, b: f32) -> f32 {
        let d = (a - b).rem_euclid(1.0);
        d.min(1.0 - d)
    }

    #[test]
    fn related_chords_are_neighbours_at_every_rate_and_height() {
        let [c, g, f, a_minor, f_sharp] = [
            [48.0, 52.0, 55.0, 60.0],
            [55.0, 59.0, 62.0, 67.0],
            [53.0, 57.0, 60.0, 65.0],
            [57.0, 60.0, 64.0, 69.0],
            [54.0, 58.0, 61.0, 66.0],
        ];
        let (home, clear) = chord(&c, 48_000);
        assert!(clear > 0.5, "{clear}");
        for (other, most) in [(g, 0.14), (f, 0.14), (a_minor, 0.14)] {
            let away = apart(home, chord(&other, 48_000).0);
            assert!((0.03..most).contains(&away), "{other:?}: {away}");
        }
        assert!(apart(home, chord(&f_sharp, 48_000).0) > 0.35);
        for rate in [22_050, 44_100, 192_000] {
            assert!(apart(home, chord(&c, rate).0) < 0.04, "{rate}");
        }
        assert!(apart(home, chord(&c.map(|n| n + 12.0), 48_000).0) < 0.06);
    }

    #[test]
    fn noise_drums_and_nonsense_are_no_chords() {
        let mut harmony = Harmony::new(48_000);
        let mut dice = 1_u32;
        let mut most = 0.0_f32;
        for i in 0..96_000 {
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (dice >> 8) as f32 / (1 << 24) as f32 - 0.5;
            let t = (i % 24_000) as f32 / 48_000.0;
            harmony.push(0.2 * noise + (TAU * (50.0 * t - 3.0 * (-30.0 * t).exp())).sin() * (-12.0 * t).exp());
            if i > 24_000 {
                most = most.max(harmony.place()[0].hypot(harmony.place()[1]));
            }
        }
        assert!(most < 0.35, "{most}");
        for value in [f32::NAN, f32::INFINITY, f32::MAX] {
            (0..4000).for_each(|_| harmony.push(value));
        }
        (0..48_000).for_each(|_| harmony.push(0.0));
        assert!(harmony.place().iter().all(|v| v.abs() < 0.05), "{:?}", harmony.place());
        for rate in [8000, 768_000] {
            Harmony::new(rate).push(0.5);
        }
    }
}
