//! Follow a run of sharp attacks above the bass. A regular pulse can make a weaker note count, but can never
//! produce a beat by itself.
use super::onset::Beat;

// Fast enough for eighth notes at 190 BPM. Leave double kicks to the bass detector.
const MIN_GAP: f32 = 0.155;

#[derive(Clone, Default)]
pub(super) struct Accents {
    past: [[f32; 2]; 6],
    level: f32,
    bass: f32,
    peak: f32,
    changes: f32,
    pending: f32,
    rhythm: Rhythm,
    kick_age: f32,
    kick_gap: f32,
    cooldown: f32,
}

impl Accents {
    pub fn hear(&mut self, [low, mid, high]: [f32; 3], dt: f32, kick: bool) -> Beat {
        // Neither the device opening nor the end of a pause counts as an attack.
        if self.level == 0.0 {
            self.rhythm.gap = 3.0;
            self.kick_age = 3.0;
        }
        // An attack can straddle two PCM blocks. Compare each band to its own loudest moment 20..60 ms ago,
        // so a receding voice cannot cancel a new clap. Shorten the history for slower spectrum callbacks.
        let lag = (0.02 / dt).round().clamp(1.0, 3.0) as usize;
        let window = (0.06 / dt).round().clamp(1.0, 6.0) as usize;
        let mut old = [0.0f32; 2];
        for &[m, h] in &self.past[lag - 1..window] {
            old[0] = old[0].max(m);
            old[1] = old[1].max(h);
        }
        let previous = self.past[0][0] + 1.5 * self.past[0][1];
        self.past.rotate_right(1);
        self.past[0] = [mid, high];
        let rise = (mid - old[0]).max(0.0) + 1.5 * (high - old[1]).max(0.0);
        let top = mid + 1.5 * high;

        // Remember the size of attacks longer than the mix. The bass must make room quickly when a kick drops out.
        self.level = top.max(self.level * (-dt / 1.5).exp()).max(0.003);
        self.bass = low.max(self.bass * (-dt / 0.55).exp());
        self.peak = rise.max(self.peak * (-dt / 2.6).exp()).max(0.003);
        // In applause there are so many separate rises that some are bound to fit a rhythm by chance.
        self.changes *= 1.0 - dt / 0.65;
        if top - previous > self.level * 0.18 {
            self.changes += 1.0;
        }
        self.rhythm.tick(dt, top);
        self.cooldown = (self.cooldown - dt).max(0.0);
        self.kick_age = (self.kick_age + dt).min(3.0);
        let pending = std::mem::take(&mut self.pending);
        if kick {
            self.kick_gap = self.kick_age;
            self.kick_age = 0.0;
            self.rhythm.record(true);
            // A bright click can lead the falling pitch. Give the body to the bass without a second flash.
            let begins = self.cooldown < MIN_GAP - 0.075;
            self.cooldown = 0.0;
            return Beat::Kick { begins };
        }

        if self.changes > 8.0 || self.rhythm.gap < 0.065 || self.bass > self.level * 0.55 || low > 0.48 * top {
            return Beat::None;
        }
        if pending == 0.0 {
            if rise < self.level * 0.18 || rise < self.peak * 0.34 || rise < 0.25 * top || top < 0.002 {
                return Beat::None;
            }
            // Allow one more 10 ms block to measure the attack and check for bass. Bands already cover that long.
            if dt < 0.015 {
                self.pending = rise;
                return Beat::None;
            }
        }

        let power = (rise.max(pending) / self.peak).min(1.0);
        let contrast = rise.max(pending) / self.level;
        let clear = contrast > 0.58 && power > 0.60;
        let (steady, on_time) = self.rhythm.attack(dt, self.level, contrast, clear);
        if self.cooldown > 0.0 || self.kick_age < MIN_GAP {
            return Beat::None;
        }
        // Leave space for the next widely spaced kick, but allow a distinct, weaker backbeat halfway between.
        if (1.25..2.2).contains(&self.kick_gap) {
            if (self.kick_age - self.kick_gap).abs() < 0.08 && self.bass > 0.25 * self.level {
                return Beat::None;
            }
            if (self.kick_age - 0.5 * self.kick_gap).abs() < 0.055
                && contrast > 0.30
                && top > 0.72 * self.level
                && power > 0.60
            {
                self.cooldown = MIN_GAP;
                return Beat::Accent(0.18 + 0.48 * power);
            }
        }
        // Only a strong continuation can take over immediately from the kick.
        let takeover = steady && clear && self.bass < 0.40 * self.level;
        if self.kick_age < 0.8 && !takeover || power < 0.40 || self.bass > 0.35 * self.level && contrast < 0.5 {
            return Beat::None;
        }
        if on_time {
            self.rhythm.age = 0.0;
        } else if !clear || self.rhythm.age >= 0.7 || self.rhythm.period == 0.0 {
            return Beat::None;
        }
        self.cooldown = MIN_GAP;
        Beat::Accent(0.08 + 0.8 * power)
    }
}

#[derive(Clone, Default)]
struct Rhythm {
    gap: f32,
    previous: [f32; 2],
    clear: bool,
    tail: f32,
    period: f32,
    age: f32,
}

impl Rhythm {
    fn tick(&mut self, dt: f32, level: f32) {
        self.age = (self.age + dt).min(3.0);
        self.gap = (self.gap + dt).min(3.0);
        // Long ringing notes (slow piano in particular) can have very sharp beginnings.
        if (0.15..0.21).contains(&self.gap) {
            self.tail = self.tail.max(level);
        }
    }

    fn record(&mut self, clear: bool) {
        self.previous = [self.gap, self.previous[0]];
        self.gap = 0.0;
        self.clear = clear;
        self.tail = 0.0;
    }

    // Has a steady run formed, and is this attack on the pulse or one of its subdivisions?
    fn attack(&mut self, dt: f32, level: f32, contrast: f32, clear: bool) -> (bool, bool) {
        let [prev, older] = self.previous;
        let tolerance = (dt * 1.4).max(0.021);
        let separated = self.gap < 0.48 || self.tail < 0.48 * level;
        let steady = (MIN_GAP..0.65).contains(&self.gap) && prev > 0.15 && (self.gap - prev).abs() < tolerance;
        // Two matching intervals for pronounced attacks, three for softer ones.
        let enough = clear && self.clear || older > 0.15 && (older - prev).abs() < tolerance && contrast > 0.47;
        if steady && separated && enough {
            self.period = (self.gap + prev) * 0.5;
            self.age = 0.0;
        }
        self.record(clear);
        if self.period == 0.0 || self.age >= 2.6 {
            return (steady, false);
        }
        let half = 0.5 * self.period;
        let error = (self.age - (self.age / half).round() * half).abs();
        (steady, error < tolerance * 1.5 + self.age * 0.02)
    }
}
