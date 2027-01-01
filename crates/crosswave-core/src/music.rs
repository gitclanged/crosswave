//! A short queue of band levels separates the audio clock from the display clock.
//! The beat detectors keep short histories of band energies and attack times. Nothing is allocated for a packet.

use std::f32::consts::{PI, SQRT_2};

use crate::cast::Cast;
use crate::clock::smoothstep;
use crate::director::Director;
use crate::harmony::Harmony;
use crate::looks;
use crate::settings::Settings;
use crate::trace::{CROSSOVERS, Follow, Range, Trace};

mod accents;
mod bands;
mod onset;
mod riff;
use accents::Accents;
use bands::Bands;
use onset::{Bass, Beat, Detector};
use riff::Riff;

#[cfg(test)]
mod tests;

/// Smoothed amounts in 0..=1. Zero means leave the picture alone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Levels {
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub level: f32,
    /// Swells with every beat.
    pub beat: f32,
    /// The strength of a beat that has just begun, and 0 in all images after that.
    pub hit: f32,
    /// Fraction of the beat (including its release) led by a higher attack. 0 for a kick, 1 for a clap or a picked note.
    pub beat_high: f32,
    /// How much of a guitar riff or another leading melody there is.
    pub riff: f32,
    /// Rises when one of its notes or chords is picked.
    pub pick: f32,
    /// Its present note: 0 is the low E of a guitar, and each octave adds a quarter.
    pub pitch: f32,
    /// The present chord as a place on the circle of fifths, where related chords are neighbours. C is to the right, and
    /// each fifth up a twelfth of a turn further. The length, from 0 to 1, tells how clear the chord is.
    pub harmony: [f32; 2],
}

impl Levels {
    /// What something feels that only listens to a part of the sound.
    pub fn heard(self, range: Range) -> Self {
        let only =
            |part: f32, beat: f32| Self { bass: part, mid: part, treble: part, level: part, beat, ..Self::default() };
        match range {
            Range::All => self,
            Range::Bass => {
                let kick = 1.0 - self.beat_high;
                Self { hit: self.hit * kick, ..only(self.bass, self.beat * kick) }
            }
            // Claps and picked notes. Which of the two they are does not matter here.
            Range::Middle => Self {
                hit: self.hit * self.beat_high,
                riff: self.riff,
                pick: self.pick,
                pitch: self.pitch,
                ..only(self.mid, self.beat * self.beat_high)
            },
            Range::High => Self { hit: self.hit * self.beat_high, ..only(self.treble, self.beat * self.beat_high) },
        }
    }

    fn approach(&mut self, target: Self, seconds: f32, softness: f32) {
        if seconds <= 0.0 || (*self == Self::default() && target == *self) {
            return;
        }
        let attack = 1.0 - (-seconds / (0.018 + 0.054 * softness)).exp();
        let release = 1.0 - (-seconds / (0.090 + 0.145 * softness)).exp();
        let follow = |value: &mut f32, to: f32, attack: f32, release: f32| {
            *value += (to - *value) * if to > *value { attack } else { release };
            if to == 0.0 && *value < 0.001 {
                *value = 0.0;
            }
        };
        follow(&mut self.bass, target.bass, attack, release);
        follow(&mut self.mid, target.mid, attack, release);
        follow(&mut self.treble, target.treble, attack, release);
        follow(&mut self.level, target.level, attack, release);
        // The accent gets in and out more quickly than the swell underneath it.
        follow(
            &mut self.beat,
            target.beat,
            1.0 - (-seconds / (0.004 + 0.008 * softness)).exp(),
            1.0 - (-seconds / (0.055 + 0.045 * softness)).exp(),
        );
        // Keep the source with the whole pulse. Crossfading it would leak the tail of a clap into the bass.
        if target.beat > 0.0 || self.beat == 0.0 {
            self.beat_high = target.beat_high;
        }
        // These already rise and fall as they should. Smoothing would swallow fast notes.
        (self.riff, self.pick, self.pitch) = (target.riff, target.pick, target.pitch);
    }
}

#[derive(Default, Clone, Copy)]
struct Block {
    levels: Levels,
    seconds: f32,
}

/// The loudness of most music today, in the measure of [`Analyser::block`]: about -14 LUFS.
const STANDARD: f32 = 0.18;
/// Wallpaper Engine's bands are about this much stronger than the sound that they come from.
const BINS_TO_STRENGTH: f32 = 0.35;
/// Seconds that the memory of loud music takes to get used to quieter music. That is long enough for a quiet passage to
/// stay quiet, and short enough to adapt to a player whose own volume is low.
const MEMORY: f32 = 100.0;

/// Seconds that the form of the sound may take to leave the wave when another look has no use for it.
const LEAVES: f32 = 1.2;

/// How loud the music is, compared with what came before and with music in general.
#[derive(Clone)]
struct Loudness {
    /// Powers: of this moment, of the last half second, and the highest of these in the last minutes.
    now: f32,
    lately: f32,
    highest: f32,
}

impl Default for Loudness {
    fn default() -> Self {
        Self { now: 0.0, lately: 0.0, highest: STANDARD * STANDARD }
    }
}

impl Loudness {
    /// Forgets the moment, but not how loud the music was.
    fn pause(&mut self) {
        (self.now, self.lately) = (0.0, 0.0);
    }

    /// From 0 to 1. `dynamics` is the setting: with 0, all music counts as equally loud.
    fn hear(&mut self, strength: f32, seconds: f32, dynamics: f32) -> f32 {
        // Nothing is louder than full scale, no matter what a broken source says. The memory would keep it for minutes.
        let power = (strength * strength).min(1.0);
        let pace = |takes: f32| 1.0 - (-seconds / takes).exp();
        self.now += (power - self.now) * pace(if power > self.now { 0.04 } else { 0.25 });
        self.lately += (power - self.lately) * pace(0.5);
        // Equal steps of loudness are equal factors, so the memory fades by a share of the difference in those.
        let gap = (self.lately.max(1e-8) / self.highest).ln();
        self.highest *= if gap > 0.0 { gap.exp() } else { (gap * pace(MEMORY)).exp() };
        // Neither alone would do: music in general says nothing about the player's own volume, and the memory knows
        // nothing of a song that has just begun.
        let usual = self.highest.sqrt() * STANDARD;
        // The loudest half second is louder than most of a loud song.
        (1.3 * (self.now / usual).sqrt()).min(1.0).powf(dynamics)
    }
}

/// Finds out whether the picture has fallen behind the sound. After a stall, packets wait in the queue, and as both go on
/// at the same pace, they would wait for ever.
#[derive(Clone, Default)]
struct Late {
    /// The least that has waited after an image, and for how long this has been watched.
    least: f32,
    watched: f32,
    /// What still has to be caught up.
    behind: f32,
}

impl Late {
    /// How many seconds more than usual to play now. `queued`: seconds of sound that wait.
    fn catch_up(&mut self, queued: f32, seconds: f32) -> f32 {
        let more = self.behind.min(0.5 * seconds);
        self.behind -= more;
        let waits = (queued - seconds - more).max(0.0);
        self.least = if self.watched == 0.0 { waits } else { self.least.min(waits) };
        self.watched += seconds;
        // Packets that come in clumps must wait now and then. What always waits is only late.
        if self.watched > 0.4 {
            self.behind = (self.least - 0.004).max(0.0);
            self.watched = 0.0;
        }
        more
    }
}

#[derive(Clone, Default)]
pub struct Analyser {
    pcm: Pcm,
    /// Only while something takes its colours from it.
    harmony: Option<Box<Harmony>>,
    /// Only while the picture shows riffs.
    riff: Option<Box<Riff>>,
    peak: f32,
    detector: Detector,
    /// Finds the beats in Wallpaper Engine's bands, which are too coarse for the detector.
    bands: Option<Box<(Bands, Accents)>>,
    loudness: Loudness,
    /// Seconds that the present beat still counts, and how strong it is.
    accent: f32,
    source: Beat,
    strength: f32,
    // About a tenth of a second of PCM envelopes. Discard old ones after a long stall.
    queue: [Block; 12],
    head: usize,
    len: usize,
    /// Seconds of sound that were thrown away unseen.
    skipped: f32,
    late: Late,
    last: Levels,
    gap: f32,
    /// Whether sound has come since the last image.
    fresh: bool,
    shown: Levels,
    /// Only while something shows it.
    trace: Option<Box<Trace>>,
    director: Director,
    cast: Cast,
    /// What the user has chosen, or the director.
    settings: Settings,
    /// The parts of these that change gradually.
    amounts: Option<[f32; looks::GRADUAL + 1 + looks::STRENGTHS]>,
    /// For how long nothing has needed the trace.
    leaving: f32,
}

impl Analyser {
    /// Moves on by one image and finds out what these settings need. Returns what was heard.
    pub fn follow(&mut self, seconds: f32, settings: &Settings) -> Levels {
        self.settings.clone_from(settings);
        self.settings.adopt_preset();
        if settings.music_mode == 0 {
            self.director.direct(&mut self.settings);
        }
        let chosen =
            [self.settings.music_wave_range, self.settings.music_sparkle_range, self.settings.music_color_range];
        self.cast.direct(&mut self.settings, settings.music_mode != 0);
        self.director.tint(&mut self.settings);
        self.ease(seconds);
        let follow = Follow::from_settings(&self.settings);
        // The form of the sound can only leave the wave while it is still known.
        let leaves = self.settings.music_enabled && self.trace.as_ref().is_some_and(|trace| trace.turned() > 0.0);
        self.leaving = if follow.is_none() && leaves { self.leaving + seconds } else { 0.0 };
        if follow.is_some() || self.leaving == 0.0 || self.leaving > LEAVES {
            self.set_follow(follow);
        }
        let levels = self.advance(seconds, self.settings.music_smoothness);
        self.cast.advance(seconds, &levels, chosen);
        if settings.music_mode == 0 {
            self.director.advance(seconds, &levels);
        } else {
            self.director.rest(seconds);
        }
        levels
    }

    /// Moves from one preset to the next instead of jumping there. Without sound nobody can see a jump.
    fn ease(&mut self, seconds: f32) {
        let mut wanted = [0.0; looks::GRADUAL + 1 + looks::STRENGTHS];
        let (first, rest) = wanted.split_at_mut(looks::GRADUAL);
        first.copy_from_slice(&looks::gradual(&mut self.settings).map(|amount| *amount));
        rest.copy_from_slice(&looks::amounts(&mut self.settings).map(|amount| *amount));
        let shown = self.amounts.get_or_insert(wanted);
        if self.shown.level == 0.0 {
            *shown = wanted;
            return;
        }
        for (shown, wanted) in shown.iter_mut().zip(wanted) {
            let most = (wanted - *shown).abs();
            let step = (most * (1.0 - (-seconds / 0.3).exp())).max(0.5 * seconds).min(most);
            *shown += step.copysign(wanted - *shown);
        }
        let (first, rest) = shown.split_at(looks::GRADUAL);
        looks::gradual(&mut self.settings).into_iter().zip(first).for_each(|(amount, shown)| *amount = *shown);
        looks::amounts(&mut self.settings).into_iter().zip(rest).for_each(|(amount, shown)| *amount = *shown);
    }

    /// The settings with the director's choices, if the user leaves them to it.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Forgets the sound of the moment, for a picture that stands still from now on. When it moves again, an old beat would
    /// look wrong, but it is still the same evening: the usual loudness and the director's act remain.
    pub fn pause(&mut self) {
        let Self { mut loudness, director, cast, .. } = std::mem::take(self);
        loudness.pause();
        *self = Self { loudness, director, cast, ..Self::default() };
    }

    /// Chooses what else to find out. Cheap if nothing has changed.
    pub(crate) fn set_follow(&mut self, follow: Option<Follow>) {
        match (follow, &mut self.trace) {
            (Some(follow), Some(trace)) => trace.set_follow(follow),
            (follow, trace) => *trace = follow.map(|follow| Box::new(Trace::new(follow))),
        }
    }

    /// How far the wave has turned into the form of the sound, how much of that form there is at the moment, both from 0
    /// to 1, and the form: a row of
    /// [`COLUMNS`](crate::trace::COLUMNS) heights for each of the last [`ROWS`](crate::trace::ROWS) steps. First for the
    /// wave, or for its bass if each voice has a thread for itself, then for the sparkles, then for middle and high notes.
    pub fn trace(&self) -> Option<([f32; 2], impl Iterator<Item = [f32; 4]> + '_)> {
        self.trace.as_ref().map(|trace| ([trace.turned(), trace.fullness()], trace.sheet()))
    }

    /// Interleaved floating point PCM, with full scale at ±1. Ignore an incomplete final frame.
    pub fn pcm(&mut self, samples: &[f32], rate: u32, channels: usize) {
        self.samples(samples.iter().copied(), rate, channels);
    }

    /// Also accepts a decoder over a borrowed device buffer, so integer formats need no scratch space.
    pub fn samples(&mut self, mut samples: impl Iterator<Item = f32>, rate: u32, channels: usize) {
        if !(8_000..=768_000).contains(&rate) || channels == 0 {
            return;
        }
        if self.pcm.rate != rate {
            self.pcm = Pcm::new(rate);
            self.detector = Detector::default();
            // A restarted device may need several small packets to fill its first window.
            self.gap = 0.0;
            self.harmony = None;
            self.bands = None;
        }
        if let Some(trace) = &mut self.trace {
            trace.set_rate(rate);
        }
        if let Some(riff) = self.hear_riffs() {
            riff.set_rate(rate);
        }
        if self.settings.music_colors == 0.0 {
            self.harmony = None;
        } else if self.harmony.is_none() {
            self.harmony = Some(Box::new(Harmony::new(rate)));
        }
        // Keep stereo energy even when one speaker is out of phase with the other.
        let clean = |x: f32| if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
        let mut next_pair = || {
            if channels == 2 {
                return Some([clean(samples.next()?), clean(samples.next()?)]);
            }
            let mut pair = [0.0; 2];
            for channel in 0..channels {
                pair[channel % 2] += clean(samples.next()?);
            }
            Some(pair)
        };
        while let Some(pair) = next_pair() {
            let parts = self.pcm.push(pair);
            if let Some(trace) = &mut self.trace {
                trace.sample(pair, parts);
            }
            if let Some(harmony) = &mut self.harmony {
                harmony.push(0.6 * pair[0] + 0.4 * pair[1]);
            }
            if let Some(riff) = &mut self.riff {
                riff.sample(pair);
            }
            if let Some((bands, seconds)) = self.pcm.block() {
                if let Some(riff) = &mut self.riff {
                    riff.listen(seconds);
                }
                let spectrum = self.pcm.bank.measure();
                let hit = self.detector.hit(spectrum, seconds, bands);
                self.block(bands, seconds, 1.0, hit);
            }
        }
    }

    fn hear_riffs(&mut self) -> Option<&mut Riff> {
        if self.settings.music_riffs == 0.0 {
            self.riff = None;
            return None;
        }
        Some(self.riff.get_or_insert_default())
    }

    /// Wallpaper Engine supplies 64 bands per speaker, in ascending frequency order.
    pub fn spectrum(&mut self, bins: &[f32], seconds: f32) {
        if bins.len() != 128 || !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        let mut stereo = [0.0_f32; 64];
        for (i, &bin) in bins.iter().enumerate() {
            if bin.is_finite() {
                stereo[i % 64] = stereo[i % 64].max(bin.min(4.0));
            }
        }
        if let Some(trace) = &mut self.trace {
            trace.bins(bins);
        }
        // What the picture shows goes by the same bands as its form in `Trace`.
        let peak = |slice: &[f32]| slice.iter().copied().fold(0.0, f32::max);
        let bands = [peak(&stereo[..6]), peak(&stereo[6..28]), peak(&stereo[28..])];
        let (beats, accents) = &mut **self.bands.get_or_insert_default();
        let heard = beats.hear(bins, seconds);
        let seconds = seconds.clamp(0.005, 0.065);
        // Weighted so that claps and quick notes are found as often as in PCM, and a piano alone makes no beats.
        let parts = [0.6 * heard.bass, heard.mid, 1.2 * heard.treble];
        let beat = accents.hear(parts, seconds, heard.beat > 0.0);
        if let Some(riff) = self.hear_riffs() {
            riff.bands(bins, seconds);
        }
        self.block(bands, seconds, BINS_TO_STRENGTH, beat);
    }

    /// The strength of bass, middle and high notes in the next few milliseconds, and what makes it comparable to others.
    fn block(&mut self, [low, middle, high]: [f32; 3], seconds: f32, scale: f32, beat: Beat) {
        // One reference for all bands preserves their balance. The soft gate prevents the
        // automatic gain from making an idle output or a quiet noise floor pump the picture.
        let power = (low * low + middle * middle + high * high).sqrt();
        // The ear is less sensitive to bass than to high notes.
        let heard = (0.5 * low * low + middle * middle + 1.5 * high * high).sqrt();
        let sounds = smoothstep((power - 0.0008) / 0.0022);
        let loud = if sounds > 0.0 {
            sounds * self.loudness.hear(scale * heard, seconds, self.settings.music_dynamics)
        } else {
            // Silence can also arrive as data. It must not wear out the memory.
            self.loudness.pause();
            0.0
        };
        if let Some(trace) = &mut self.trace {
            trace.loudness(loud, seconds);
        }
        self.director.hear(loud);
        self.peak = power.max(self.peak * (-seconds / 3.0).exp()).max(0.003);
        let gain = sounds / self.peak;
        let bass = (low * gain).min(1.0);
        if !matches!(beat, Beat::None) {
            // About two images at 60 Hz. For a kick, only the loudness says how strong it is.
            self.accent = 0.03;
            self.source = beat;
            self.strength = 0.0;
        }
        self.strength = self.strength.max(match self.source {
            Beat::Accent(amount) => amount * (0.5 + 0.5 * loud),
            _ => 0.1 + 0.9 * loud,
        });
        let riff = self.riff.as_ref().map_or([0.0; 3], |riff| [riff.confidence, riff.pick, riff.pitch]);
        let levels = Levels {
            bass: loud * bass,
            mid: loud * (middle * gain * 1.15).min(1.0),
            treble: loud * (high * gain * 1.8).min(1.0),
            level: loud * (power * gain).min(1.0),
            beat: if self.accent > 0.0 { self.strength } else { 0.0 },
            hit: match beat {
                Beat::Kick { begins: true } | Beat::Accent(_) => self.strength,
                _ => 0.0,
            },
            beat_high: if self.accent > 0.0 && matches!(self.source, Beat::Accent(_)) { 1.0 } else { 0.0 },
            riff: riff[0],
            pick: riff[1],
            pitch: riff[2],
            ..Levels::default()
        };
        self.accent = (self.accent - seconds).max(0.0);
        if self.len == self.queue.len() {
            self.skipped += self.queue[self.head].seconds;
            self.pop();
        }
        self.queue[(self.head + self.len) % self.queue.len()] = Block { levels, seconds };
        self.len += 1;
        self.gap = 0.0;
        self.fresh = true;
    }

    fn pop(&mut self) {
        self.head = (self.head + 1) % self.queue.len();
        self.len -= 1;
    }

    /// Read once per image, including between packets and when the loopback device goes quiet.
    pub fn advance(&mut self, seconds: f32, smoothness: f32) -> Levels {
        if !seconds.is_finite() || seconds <= 0.0 {
            return self.shown;
        }
        let softness = if smoothness.is_finite() { smoothness.clamp(0.0, 1.0) } else { 0.5 };
        if let Some(trace) = &mut self.trace {
            trace.advance(seconds, softness);
        }
        let queued = (0..self.len).map(|i| self.queue[(self.head + i) % self.queue.len()].seconds).sum();
        let mut hit = 0.0_f32;
        let mut left = seconds + self.late.catch_up(queued, seconds);
        while self.len > 0 && left > 0.0 {
            let block = &mut self.queue[self.head];
            let dt = block.seconds.min(left);
            hit = hit.max(std::mem::take(&mut block.levels.hit));
            self.last = block.levels;
            self.shown.approach(self.last, dt, softness);
            left -= dt;
            block.seconds -= dt;
            if block.seconds <= 0.0 {
                self.pop();
            }
        }
        // After a slow image, the start of the time that it took may already have been thrown away.
        left = (left - std::mem::take(&mut self.skipped)).max(0.0);
        // Bridge a late callback. On a longer gap WASAPI can stop sending packets altogether. But an image that itself takes
        // longer than the queue lasts is no gap.
        let slow = std::mem::take(&mut self.fresh) && left <= 1.0;
        if left > 0.0 {
            let hold = if slow { left } else { (0.05 - self.gap).max(0.0).min(left) };
            self.gap = (self.gap + left).min(if slow { 0.05 } else { 1.0 });
            self.shown.approach(self.last, hold, softness);
            if self.gap > 0.05 {
                self.shown.approach(Levels::default(), left - hold, softness);
                if self.pcm.rate != 0 {
                    self.pcm = Pcm::default();
                    self.harmony = None;
                }
                self.loudness.pause();
                if let Some(riff) = &mut self.riff {
                    riff.reset();
                }
                self.bands = None;
                self.detector = Detector::default();
                self.accent = 0.0;
                self.peak = 0.0;
                self.last = Levels::default();
            }
        }
        let chord = self.harmony.as_ref().filter(|_| self.shown.level > 0.0);
        self.shown.hit = if self.shown.level > 0.0 { hit } else { 0.0 };
        self.shown.harmony = chord.map_or([0.0; 2], |harmony| harmony.place());
        self.shown
    }
}

// Two state-variable filters give complementary low and high outputs with stable
// cutoffs even at high sample rates. Measure power over 10 ms, independent of packet size.
#[derive(Clone, Default)]
struct Pcm {
    rate: u32,
    bass: Crossover,
    treble: Crossover,
    dc: [f32; 2],
    dc_step: f32,
    sums: [[f32; 2]; 3],
    frames: u32,
    bank: Bass,
    phase: u32,
    taps: u32,
}

impl Pcm {
    fn new(rate: u32) -> Self {
        Self {
            rate,
            bank: Bass::new(),
            bass: Crossover::new(CROSSOVERS[0], rate),
            treble: Crossover::new(CROSSOVERS[1], rate),
            dc_step: 1.0 - (-2.0 * PI * 18.0 / rate as f32).exp(),
            ..Self::default()
        }
    }

    /// Returns bass, middle and high notes of both speakers together.
    #[inline(always)]
    fn push(&mut self, pair: [f32; 2]) -> [f32; 3] {
        let [left, right] = pair;
        let (a, b) = (left - self.dc[0], right - self.dc[1]);
        self.dc[0] += a * self.dc_step;
        self.dc[1] += b * self.dc_step;
        let (low_l, rest_l) = self.bass.split(0, a);
        let (low_r, rest_r) = self.bass.split(1, b);
        let (mid_l, high_l) = self.treble.split(0, rest_l);
        let (mid_r, high_r) = self.treble.split(1, rest_r);
        let lows = [low_l, low_r];
        let bands = [lows, [mid_l, mid_r], [high_l, high_r]];
        for (sums, [l, r]) in self.sums.iter_mut().zip(bands) {
            sums[0] += l * l;
            sums[1] += r * r;
        }
        // The crossover leaves too little above 400 Hz to fold back. The remainder carries on, as most rates are no multiple.
        self.phase += 800;
        if self.phase >= self.rate {
            self.phase -= self.rate;
            self.bank.push(lows);
            self.taps += 1;
        }
        self.frames += 1;
        // Not quite equal, so that speakers out of phase do not silence each other.
        bands.map(|[l, r]| 0.6 * l + 0.4 * r)
    }

    /// The strength of each part, and the seconds that it covers.
    fn block(&mut self) -> Option<([f32; 3], f32)> {
        if self.taps < 8 {
            return None;
        }
        let n = self.frames as f32;
        self.frames = 0;
        self.taps = 0;
        let sums = std::mem::take(&mut self.sums);
        Some((sums.map(|[l, r]| ((l + r) / n).sqrt()), n / self.rate as f32))
    }
}

#[derive(Clone, Default)]
struct Crossover {
    g: f32,
    scale: f32,
    first: [f32; 2],
    second: [f32; 2],
}

impl Crossover {
    fn new(hz: f32, rate: u32) -> Self {
        let g = (PI * hz / rate as f32).tan();
        Self { g, scale: 1.0 / (1.0 + g * (g + SQRT_2)), ..Self::default() }
    }

    fn split(&mut self, i: usize, input: f32) -> (f32, f32) {
        let band = (self.first[i] + self.g * (input - self.second[i])) * self.scale;
        let low = self.second[i] + self.g * band;
        self.first[i] = 2.0 * band - self.first[i];
        self.second[i] = 2.0 * low - self.second[i];
        (low, input - SQRT_2 * band - low)
    }
}
