//! Rhythm evidence independent of the display envelopes.
use super::accents::Accents;
use std::f32::consts::TAU;

// Nine low bins (25..225 Hz). A Hann taper over the last 40 ms separates
// nearby notes without delaying the input by a full beat or an FFT block.
pub(super) type Spectrum = [f32; 9];

#[derive(Clone, Default)]
pub(super) struct Bass {
    ring: [[f32; 2]; 32],
    at: usize,
    weights: [[[f32; 2]; 32]; 9],
}

impl Bass {
    // Weights are set once per device. Keep both speakers until after
    // measuring power, including anti-phase and one-sided signals.
    pub fn new() -> Self {
        let mut bank = Self::default();
        for (i, row) in bank.weights.iter_mut().enumerate() {
            for (j, weight) in row.iter_mut().enumerate() {
                let angle = TAU * j as f32 / 32.0;
                let window = (1.0 - angle.cos()) / 16.0;
                let (sin, cos) = ((i + 1) as f32 * angle).sin_cos();
                *weight = [cos * window, sin * window];
            }
        }
        bank
    }

    pub fn push(&mut self, low: [f32; 2]) {
        self.ring[self.at] = low;
        self.at = (self.at + 1) % 32;
    }

    pub fn measure(&self) -> Spectrum {
        self.weights.each_ref().map(|weights| {
            let mut sums = [0.0; 4];
            for (i, [c, s]) in weights.iter().enumerate() {
                let [l, r] = self.ring[(self.at + i) % 32];
                sums[0] += l * c;
                sums[1] += l * s;
                sums[2] += r * c;
                sums[3] += r * s;
            }
            (sums.iter().map(|x| x * x).sum::<f32>() * 0.5).sqrt()
        })
    }
}

fn max(v: &[f32]) -> f32 {
    v.iter().copied().fold(0.0, f32::max)
}

const FLOOR: f32 = 0.0008; // same idle gate as the continuous levels
const THRESHOLD: f32 = 0.48; // about half of a full-scale, isolated attack

#[derive(Clone, Copy, Default)]
pub(super) enum Beat {
    #[default]
    None,
    Kick {
        begins: bool,
    },
    Accent(f32),
}

#[derive(Clone, Default)]
pub(super) struct Detector {
    history: [Spectrum; 10],
    bright: [f32; 6],
    peak: Spectrum,
    overall: f32,
    refractory: f32,
    rhythm: Pulse,
    ducked: Ducked,
    accents: Accents,
}

impl Detector {
    pub fn hit(&mut self, x: Spectrum, dt: f32, bands: [f32; 3]) -> Beat {
        let [low, mid, high] = bands;
        let power = (low * low + mid * mid + high * high).sqrt();
        let kick = self.kick(x, dt, power, mid, high);
        let kick = self.ducked.hear(&self.history, self.overall, dt, kick);
        self.accents.hear(bands, dt, kick)
    }

    fn kick(&mut self, x: Spectrum, dt: f32, power: f32, mid: f32, high: f32) -> bool {
        // A click may lead the bass by a few cycles. Look back about 30 ms
        // (one spectrum callback, three PCM hops), never forward.
        let lag = (0.03 / dt).round().clamp(1.0, 4.0) as usize;
        let prev = self.history[lag - 1];
        self.history.rotate_right(1);
        self.history[0] = x;

        // Each frequency keeps its own reference for a few beats, so a
        // constant sub doesn't mask a fresh impact higher up.
        let decay = (-dt / 3.0).exp();
        self.overall = power.max(self.overall * decay).max(FLOOR);
        for (peak, v) in self.peak.iter_mut().zip(x) {
            *peak = v.max(*peak * decay);
        }
        let p = self.overall;
        let low = max(&x[..3]);
        let punch = max(&x[3..6]);
        let top = max(&x[6..]);

        // A >2 dB crest above both flanks indicates a short beater sound.
        let transient = max(&self.bright[..lag]);
        let edge = transient > 1.3 * (mid + high) && transient > 1.3 * max(&self.bright[lag..]);
        self.bright.rotate_right(1);
        self.bright[0] = mid + high;

        // Fast path for an isolated front spanning 100..150 Hz, or for
        // one accompanied by a click. Require upper bass to outshine
        // snare fundamentals and be well above ordinary sub harmonics.
        // Soft attacks are left to the sweep test. For immediate response
        // we want several bins within about 14 dB of the recent peak,
        // with weaker overtones above 175 Hz. These are empirical ratios.
        let wide = x[3].min(x[5]) > 0.20 * p && mid < 0.30 * p && max(&x[7..]) < 0.16 * p;
        // A high-starting drum can briefly dominate the upper bass while
        // pushing the sub out of the mix, even without a brighter click.
        let burst = low < 0.35 * p
            && x[6] > x[7]
            && x[5] > x[8]
            && x[7] > 0.12 * p
            && x[5] - prev[5] > 0.20 * p
            && x[6] - prev[6] > 0.20 * p;
        let isolated =
            (edge || wide) && punch > 0.55 * low && punch > top && mid < 0.45 * p && high < 0.20 * p && x[4] > 0.23 * p;
        let fast = burst || isolated;
        let score = self.impact(lag, fast, edge);

        // Very deep 808s can lack both sweep and click. Demand a sharp
        // doubling plus 30% headroom, dominant sub and few overtones.
        let deep = x[0].max(x[1]);
        let thump = deep > 1.35 * max(&self.peak[3..6])
            && deep > 0.66 * p
            && deep > max(&prev[..2]) * 2.0 + 0.30 * p
            && punch < 0.20 * p
            && top < 0.15 * p
            && mid + high < 0.32 * p;

        self.rhythm.tick(dt);
        let vote = if score > 0.30 || thump { self.rhythm.prior() } else { 0.0 };
        // Prediction can discount at most a third of the threshold. Never
        // light the picture on a timer. Leave room for fast double kicks.
        self.refractory = (self.refractory - dt).max(0.0);
        let hit = self.refractory == 0.0 && power > FLOOR && (thump || score > THRESHOLD - 0.15 * vote);
        if hit {
            // The highest attacks can reach the deep bins another
            // 30 ms later. Keep the same body from registering twice.
            self.refractory = if burst { 0.100 } else { 0.070 };
            // Only seed predictions with hits near the unassisted
            // threshold. Weak votes should not perpetuate themselves.
            if score > 0.46 || thump {
                self.rhythm.hear();
            }
        }
        hit
    }

    fn impact(&self, lag: usize, fast: bool, edge: bool) -> f32 {
        let p = self.overall;
        let x = &self.history[0];
        let top = max(&x[6..]);
        let mut score = 0.0f32;
        for n in 0..=lag {
            if n == 0 && !fast {
                continue;
            }
            let y = &self.history[n];
            let z = &self.history[n + lag];
            let older = &self.history[n + lag + 1];
            for k in 3..=6 {
                // Half-wave spectral difference. Give nearby old pitches
                // 30% credit against drift. Full credit would erase a sweep
                // at this resolution. Suppress small ripples below -18 dB.
                let reference = z[k].max(older[k]).max(0.30 * z[k - 1].max(z[k + 1]));
                let attack = y[k] - reference;
                if attack < 0.12 * p {
                    continue;
                }
                // Around 100 Hz, reject a likely second harmonic of a new
                // bass note. Relax this when there was already a bass line.
                if k == 3 && y[k] < 0.70 * max(&y[..3]) && max(&z[..3]) < 0.35 * p {
                    continue;
                }
                // Limit whitening to 2.5x. Split the evidence roughly in
                // half between change and strength relative to the snare region.
                let scale = self.peak[k].max(0.40 * p);
                let upper = y[7].max(y[8]);
                let dominance = y[k] - 0.70 * upper;
                let front = 0.45 * attack / scale + (0.35 * dominance + 0.20 * y[k]) / p;
                if n == 0 {
                    if k > 3 {
                        score = score.max(front);
                    }
                    continue;
                }

                // Otherwise require a falling ridge: a transient lasting
                // about 30 ms in this bin with a body one or two bins lower.
                let body = x[k - 2].max(x[k - 1]);
                let fall = (y[k] - x[k]) / scale;
                if body > x[k].max(top) && y[k] > upper && fall > 0.20 && attack > 0.22 * scale {
                    // Reward the front and the new low body about equally,
                    // with a quarter for the fall and a modest click bonus.
                    let sweep = 0.40 * front + 0.25 * fall + 0.35 * (body - 0.40 * top) / p;
                    score = score.max(sweep * if edge { 1.12 } else { 1.0 });
                }
            }
        }
        score
    }
}

/// Finds kicks that are cut into a sustained bass. In much bass and dance music a side-chain mutes everything for a few
/// hundredths of a second when the kick begins, so that it has the low end for itself. Such a kick reaches only a third
/// of the strength of the bass around it, as it is short and passes through all pitches. [`Detector::kick`] measures it by
/// the loudest of the last seconds, which is that bass, and finds it too weak. What makes the kick obvious is the gap: the
/// lowest notes vanish, and a falling sound is all that there is in their place.
///
/// This only adds hits where the rest has found none, and has no say in its rhythm or references.
#[derive(Clone, Default)]
struct Ducked {
    /// The strongest of the three lowest bins in each of the last 13 blocks, newest first.
    lows: [f32; 13],
    /// Seconds in which a hit from here would only repeat the last one, and in which one from the rest would repeat ours.
    rest: f32,
    again: f32,
}

impl Ducked {
    /// Returns whether there is a hit. `kick`: whether the rest of the detector has found one.
    fn hear(&mut self, history: &[Spectrum; 10], p: f32, dt: f32, kick: bool) -> bool {
        let x = &history[0];
        let low = max(&x[..3]);
        self.lows.rotate_right(1);
        self.lows[0] = low;
        self.rest = (self.rest - dt).max(0.0);
        self.again = (self.again - dt).max(0.0);
        if kick {
            // The same kick often passes the other tests too, once its body has come down to the bass.
            self.rest = 0.14;
            return self.again == 0.0;
        }

        // At least half of the loudest must have been bass, and 12 dB of it gone. The taper needs about 40 ms to let go of
        // the old bass, and some producers leave a gap of 50 ms before the kick.
        let before = max(&self.lows[3..]);
        let least = self.lows[..4].iter().copied().fold(f32::MAX, f32::min);
        if self.rest > 0.0 || before < 0.5 * p || least > 0.25 * before {
            return false;
        }
        // The strength of what sounds from 100 Hz up, and the bin around which it lies.
        let gather = |x: &Spectrum| {
            let (sum, moment) = (3..9).fold((1e-12, 0.0), |(sum, moment), k| {
                let power = x[k] * x[k];
                (sum + power, moment + k as f32 * power)
            });
            (sum.sqrt(), moment / sum)
        };
        let (body, place) = gather(x);
        // It must be new, and the bass not yet back. Otherwise, beating tones and the echo of a bass line pass.
        if body < FLOOR.max(0.3 * p) || body < 1.5 * low || gather(&history[3]).0 > 0.7 * body {
            return false;
        }
        // A kick falls by 35 Hz or more in 20 to 30 ms here. That is too fast for a voice or a slide, and the body of a snare
        // has nowhere to fall from, as the bins end at 225 Hz. Any note seems to fall for a moment while the click of its
        // beginning gives way to its pitch, but that click is weak.
        let hit =
            history[2..4].iter().map(gather).any(|(strength, higher)| strength > 0.6 * body && higher - place > 1.4);
        if hit {
            (self.rest, self.again) = (0.14, 0.1);
        }
        hit
    }
}

// Each recent strong hit proposes a period ending now. Check for echoes
// over five periods. Ages avoid loss of precision after hours of playback.
#[derive(Clone, Default)]
struct Pulse {
    ages: [f32; 20],
    used: usize,
}

impl Pulse {
    fn tick(&mut self, dt: f32) {
        for age in &mut self.ages[..self.used] {
            *age += dt;
        }
    }

    /// From 0 to 1: how well a beat at this moment would continue a rhythm.
    fn prior(&self) -> f32 {
        let ages = &self.ages[..self.used];
        let mut best = 0.0_f32;
        for (i, &period) in ages.iter().enumerate() {
            // About 52..214 BPM. A vote needs two additional hits: even
            // the nearest match contributes only half a point. Allow
            // one missed callback plus a frame of attack-time variation.
            if !(0.28..=1.15).contains(&period) {
                continue;
            }
            let mut support = 0.0;
            for &older in &ages[i + 1..] {
                let n = (older / period).round();
                if n > 5.0 {
                    break;
                }
                if n >= 2.0 && (older - period * n).abs() < 0.055 {
                    support += 1.0 / n;
                }
            }
            if support > 0.6 {
                best = best.max(support);
            }
        }
        best.min(1.0)
    }

    fn hear(&mut self) {
        self.ages.rotate_right(1);
        self.ages[0] = 0.0;
        self.used = (self.used + 1).min(self.ages.len());
    }
}
