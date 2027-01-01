//! The form that the wave takes while it follows sound: a live trace of the sound, or its spectrum.
//!
//! It moves in steps of 1/60 s like everything else. The last steps are kept, because the ribbon shows them from its
//! front edge to its back: what is heard now rolls away over the cloth.

use std::f32::consts::TAU;

use crate::clock::smoothstep;
use crate::settings::Settings;

#[cfg(test)]
mod tests;

/// Points across the screen.
pub const COLUMNS: usize = 128;
/// Steps that the ribbon shows at once.
pub const ROWS: usize = 16;
const STEP: f32 = 1.0 / 60.0;
/// Wallpaper Engine's bands per speaker.
const BINS: usize = COLUMNS / 2;
/// Where bass and high notes begin and end, in hertz.
pub(crate) const CROSSOVERS: [f32; 2] = [180.0, 2600.0];

type Line = [f32; COLUMNS];
/// Heights for each point and step: see [`Trace::sheet`].
const LANES: usize = 4;
const SPARKLES: usize = 1;
/// Seconds that sparkles take to follow.
const FLOATING: f32 = 0.18;
/// Seconds that one form takes to melt into another.
const MELTING: f32 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Waveform,
    Spectrum,
    /// A waveform for each of bass, middle and high notes.
    Voices,
}

/// The part of the sound that something listens to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    All,
    Bass,
    Middle,
    High,
}

impl Range {
    /// In the order of the setting's options. The analyser replaces "Auto", the last one, before anything listens.
    pub fn from_index(index: usize) -> Self {
        [Self::All, Self::Bass, Self::Middle, Self::High].get(index).copied().unwrap_or(Self::All)
    }

    /// Shares of bass, middle and high notes.
    fn shares(self) -> [f32; 3] {
        match self {
            Self::All => [1.0, 0.8, 0.5],
            Self::Bass => [1.0, 0.0, 0.0],
            Self::Middle => [0.0, 1.0, 0.0],
            Self::High => [0.0, 0.0, 1.0],
        }
    }

    /// Pitches in hertz from the middle of the screen to its edges, for a spectrum of this part alone. Music has little
    /// above these.
    fn hertz(self) -> [f32; 2] {
        match self {
            Self::All => [42.0, 9000.0],
            Self::Bass => [32.0, 230.0],
            Self::Middle => [190.0, 3000.0],
            Self::High => [2500.0, 14_000.0],
        }
    }

    /// The same as positions among Wallpaper Engine's bands.
    fn bins(self) -> [f32; 2] {
        match self {
            Self::All => [0.0, (BINS - 1) as f32],
            Self::Bass => [0.0, 6.0],
            Self::Middle => [5.0, 29.0],
            Self::High => [27.0, (BINS - 1) as f32],
        }
    }

    /// Small folds look as strong as large ones when they are lower.
    fn height(self) -> f32 {
        match self {
            Self::All | Self::Bass => 1.0,
            Self::Middle => 0.8,
            Self::High => 0.55,
        }
    }
}

/// What the trace is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    pub form: Form,
    pub wave: Range,
    pub sparkles: Range,
    /// Whether something shows middle and high notes on their own.
    pub voices: bool,
    /// Seconds until the wave is back to normal after the music.
    pub settle: f32,
}

impl Follow {
    /// Nothing if neither the wave nor the sparkles need a trace.
    pub fn from_settings(settings: &Settings) -> Option<Self> {
        let ribbons = settings.music_ribbons > 0.0 && settings.ribbons_sound();
        let form = match settings.music_form {
            0 if settings.music_dance == 0.0 && !ribbons => return None,
            2 => Form::Spectrum,
            3 => Form::Voices,
            _ => Form::Waveform,
        };
        settings.music_enabled.then(|| Self {
            form,
            wave: Range::from_index(settings.music_wave_range),
            sparkles: Range::from_index(settings.music_sparkle_range),
            voices: form == Form::Voices || ribbons,
            settle: settings.music_settle,
        })
    }

    /// What each lane of the [sheet](Trace::sheet) listens to.
    fn lanes(self) -> [Option<Range>; LANES] {
        let wave = match (self.form, self.wave) {
            (Form::Voices, Range::All | Range::Bass) => Some(Range::Bass),
            (Form::Voices, _) => None,
            (_, range) => Some(range),
        };
        let voice = |range| {
            let wanted = self.form != Form::Voices || self.wave == Range::All || self.wave == range;
            (self.voices && wanted).then_some(range)
        };
        [wave, Some(self.sparkles), voice(Range::Middle), voice(Range::High)]
    }
}

/// How quickly a value gets closer to another in one step.
fn pace(seconds: f32) -> f32 {
    1.0 - (-STEP / seconds).exp()
}

fn root_mean_square(line: &[f32]) -> f32 {
    (line.iter().map(|v| v * v).sum::<f32>() / line.len() as f32).sqrt()
}

const RING: usize = 256;
/// Candidates for the beginning of the next picture. They cover one period of the deepest tones.
const SEARCH: usize = 72;

/// One part of the sound, stretched so that a handful of its swings fill the screen.
#[derive(Clone)]
struct Band {
    /// Samples that make one point.
    stretch: f32,
    due: f32,
    sum: f32,
    count: f32,
    /// The latest points, twice in a row so that any stretch of them is one slice.
    ring: [f32; 2 * RING],
    at: usize,
    line: Line,
    loudness: f32,
}

impl Band {
    const SILENT: Self = Self {
        stretch: 1.0,
        due: 1.0,
        sum: 0.0,
        count: 0.0,
        ring: [0.0; 2 * RING],
        at: 0,
        line: [0.0; COLUMNS],
        loudness: 0.0,
    };

    fn push(&mut self, sample: f32) {
        self.sum += sample;
        self.count += 1.0;
        self.due -= 1.0;
        if self.due <= 0.0 {
            self.due += self.stretch;
            let point = self.sum / self.count;
            (self.sum, self.count) = (0.0, 0.0);
            self.ring[self.at] = point;
            self.ring[self.at + RING] = point;
            self.at = (self.at + 1) % RING;
        }
    }

    /// Like the trigger of an oscilloscope, this looks for the moment that continues the last picture best. So steady
    /// tones glide instead of flickering. `glide` is their speed in points per step.
    fn step(&mut self, glide: f32, keep: f32) {
        let mut last = self.line[0];
        for value in &mut self.line {
            let now = *value;
            *value += (last - now) * glide;
            last = now;
        }
        let end = self.at + RING;
        let window = |lag: usize| &self.ring[end - COLUMNS - lag..end - lag];
        let score =
            |lag: usize| -> f32 { self.line.iter().zip(window(lag)).skip(8).step_by(3).map(|(a, b)| a * b).sum() };
        let mut scores = [0.0; SEARCH];
        for (lag, value) in scores.iter_mut().enumerate() {
            *value = score(lag);
        }
        let best = (1..SEARCH - 1).max_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap_or(1);
        // The true maximum lies between the candidates, at the top of a parabola.
        let [before, top, after] = [scores[best - 1], scores[best], scores[best + 1]];
        let curve = before - 2.0 * top + after;
        let offset = if curve < -1e-12 { (0.5 * (before - after) / curve).clamp(-0.5, 0.5) } else { 0.0 };
        let (lag, part) = if offset < 0.0 { (best - 1, 1.0 + offset) } else { (best, offset) };
        let mut line = self.line;
        let mut energy = 0.0;
        for ((value, a), b) in line.iter_mut().zip(window(lag)).zip(window(lag + 1)) {
            let point = a + (b - a) * part;
            energy += point * point;
            *value = point + (*value - point) * keep;
        }
        self.line = line;
        self.follow((energy / COLUMNS as f32).sqrt());
    }

    fn follow(&mut self, loudness: f32) {
        let pace = if loudness > self.loudness { pace(0.02) } else { pace(0.14) };
        self.loudness += (loudness - self.loudness) * pace;
    }

    /// Pictures that do not match cancel each other out, so the loudness is kept apart from the form.
    fn scale(&self) -> f32 {
        (self.loudness / root_mean_square(&self.line).max(1e-6)).min(4.0)
    }
}

/// Tones of the trace that is made up from a spectrum: waves across the screen, and waves per second.
const TONES: usize = 22;

fn tone(i: usize) -> (usize, f32, f32) {
    let (band, first, count, low, high) = match i {
        0..=5 => (0, 0, 6, 1.2, 3.8),
        6..=13 => (1, 6, 8, 4.6, 10.5),
        _ => (2, 14, 8, 11.5, 20.0),
    };
    let share = (i - first) as f32 / (count - 1) as f32;
    // Uneven steps, so that the tones do not meet again and again in the same places.
    let uneven = (i as f32 * 0.618_034).fract();
    (band, low + (high - low) * share + 0.3 * uneven, 0.35 + 0.5 * uneven + 0.25 * band as f32)
}

/// A spectrum as it is shown.
#[derive(Clone)]
struct Spectrum {
    line: Line,
    /// The loudest moments of each point lately.
    tops: Line,
}

impl Spectrum {
    const SILENT: Self = Self { line: [0.0; COLUMNS], tops: [0.0; COLUMNS] };

    fn step(&mut self, heights: &Line, rise: f32, fall: f32) {
        // Each tone is measured against its own loudest moments, or the bass would always tower over the rest.
        // But what is hardly there does not become a tower either.
        let least = 0.4 * self.tops.iter().copied().fold(0.25, f32::max);
        for ((value, top), height) in self.line.iter_mut().zip(&mut self.tops).zip(heights) {
            *top = height.max(*top * (-STEP / 6.0).exp());
            let height = (height / top.max(least)).powi(2);
            *value += (height - *value) * if height > *value { rise } else { fall };
        }
    }
}

/// A trace together with everything that it is made from.
#[derive(Clone)]
pub(crate) struct Trace {
    follow: Follow,
    rate: u32,
    bands: [Band; 3],
    fourier: Option<Box<Fourier>>,
    /// The spectrum that Wallpaper Engine gives instead of samples, as it is now and on its way there. It only comes at
    /// every other step, which would be visible as pairs of equal lines.
    bins: Option<[[f32; 2 * BINS]; 2]>,
    phases: [f32; TONES],
    strengths: [f32; TONES],
    /// The highest points lately, for the wave and for the sparkles.
    peaks: [f32; LANES],
    spectra: [Spectrum; LANES],
    /// The sparkles are light, but they still have some weight.
    floating: Line,
    /// Newest at `newest`, older ones before it.
    history: [[Line; LANES]; ROWS + 1],
    newest: usize,
    pending: f32,
    /// Seconds without sound.
    gap: f32,
    /// From 0 to 1, as it was last heard and on its way there.
    heard: f32,
    loud: f32,
    hold: f32,
    turned: f32,
    /// How much of the wave's form there is at the moment.
    fullness: f32,
    /// From 1 to 0 while one form melts into another.
    change: [f32; LANES],
}

impl Trace {
    pub fn new(follow: Follow) -> Self {
        Self {
            follow,
            rate: 0,
            bands: [const { Band::SILENT }; 3],
            fourier: None,
            bins: None,
            phases: std::array::from_fn(|i| (i as f32 * 0.754_877).fract()),
            strengths: [0.0; TONES],
            peaks: [0.0; LANES],
            spectra: [const { Spectrum::SILENT }; LANES],
            floating: [0.0; COLUMNS],
            history: [[[0.0; COLUMNS]; LANES]; ROWS + 1],
            newest: 0,
            pending: 0.0,
            gap: 1.0,
            heard: 0.0,
            loud: 0.0,
            hold: 0.0,
            turned: 0.0,
            fullness: 0.0,
            change: [0.0; LANES],
        }
    }

    pub fn set_follow(&mut self, follow: Follow) {
        for (lane, (before, now)) in self.follow.lanes().into_iter().zip(follow.lanes()).enumerate() {
            if self.follow.form != follow.form || before != now {
                self.change[lane] = 1.0;
                // The old heights say nothing about the new ones.
                self.peaks[lane] = 0.0;
                if lane == SPARKLES {
                    self.floating = [0.0; COLUMNS];
                }
            }
        }
        self.follow = follow;
    }

    pub fn set_rate(&mut self, rate: u32) {
        if self.rate == rate {
            return;
        }
        self.rate = rate;
        self.fourier = None;
        // Seconds of sound on the screen, and what a point may move per step.
        for (band, seconds) in self.bands.iter_mut().zip([0.045, 0.012, 0.0027]) {
            *band = Band { stretch: (rate as f32 * seconds / COLUMNS as f32).max(1.0), ..Band::SILENT };
        }
    }

    /// The same moment of the whole sound, for both speakers, and split into bass, middle and high notes.
    pub fn sample(&mut self, pair: [f32; 2], parts: [f32; 3]) {
        if self.follow.form == Form::Spectrum {
            let rate = self.rate;
            self.fourier.get_or_insert_with(|| Box::new(Fourier::new(rate))).push(pair);
        } else {
            for (band, part) in self.bands.iter_mut().zip(parts) {
                band.push(part);
            }
        }
    }

    pub fn bins(&mut self, bins: &[f32]) {
        let clean = |i: usize| if bins[i].is_finite() { bins[i].clamp(0.0, 4.0) } else { 0.0 };
        let now = std::array::from_fn(clean);
        let on_its_way = self.bins.map_or(now, |[_, on_its_way]| on_its_way);
        self.bins = Some([now, on_its_way]);
    }

    /// Loudness of the next few milliseconds, from 0 to 1.
    pub fn loudness(&mut self, loud: f32, seconds: f32) {
        self.gap = 0.0;
        self.heard += (loud - self.heard) * (1.0 - (-seconds / 0.04).exp());
    }

    pub fn advance(&mut self, seconds: f32, softness: f32) {
        // Without the seconds of this image, or there would be no sound at all at a low frame rate.
        let silent = self.gap > 0.08;
        self.gap = (self.gap + seconds).min(1.0);
        if silent {
            (self.heard, self.loud) = (0.0, 0.0);
        }
        // Quiet parts keep a little of the form, and the wave's own folds make up for the rest.
        let active = smoothstep((self.loud - 0.02) / 0.05);
        if active >= self.turned {
            self.turned = active.min(self.turned + seconds / 0.6);
            self.hold = 0.35;
        } else if self.hold > 0.0 {
            self.hold -= seconds;
        } else {
            self.turned = active.max(self.turned - seconds / self.follow.settle.max(0.05));
        }
        // More steps than the history holds are of no use.
        self.pending = (self.pending + seconds / STEP).min(ROWS as f32 + 2.0);
        while self.pending >= 1.0 {
            self.pending -= 1.0;
            self.step(softness, silent);
        }
    }

    /// From 0 for the normal wave to 1 for the form of the sound.
    pub fn turned(&self) -> f32 {
        smoothstep(self.turned)
    }

    /// How much of the wave's form there is at the moment, from 0 when the sound has died away to 1. While there is
    /// little of it, the wave should show more of its own folds, or it would be a flat stick.
    pub fn fullness(&self) -> f32 {
        self.fullness
    }

    /// One row per step, from the present into the past, with heights that are mostly between -1 and 1. First for the
    /// wave, or for its bass if each voice has a thread for itself, then for the sparkles, then the other two voices.
    pub fn sheet(&self) -> impl Iterator<Item = [f32; LANES]> + '_ {
        let row = |age: usize| &self.history[(self.newest + ROWS + 1 - age) % (ROWS + 1)];
        (0..ROWS).flat_map(move |age| {
            let (now, before) = (row(age), row(age + 1));
            (0..COLUMNS).map(move |i| {
                std::array::from_fn(|lane| before[lane][i] + (now[lane][i] - before[lane][i]) * self.pending)
            })
        })
    }

    fn step(&mut self, softness: f32, silent: bool) {
        let keep = 1.0 - pace(0.012 + 0.07 * softness);
        self.loud += (self.heard - self.loud) * pace(0.03);
        if let Some([now, on_its_way]) = &mut self.bins {
            for (value, now) in on_its_way.iter_mut().zip(now) {
                *value += (*now - *value) * 0.6;
            }
        }
        let mut parts = [[0.0; COLUMNS]; 3];
        match (self.follow.form, self.bins) {
            (Form::Waveform | Form::Voices, None) => {
                for ((band, part), glide) in self.bands.iter_mut().zip(&mut parts).zip([0.5, 0.35, 0.6]) {
                    if silent {
                        band.follow(0.0);
                    } else {
                        band.step(glide, keep);
                    }
                    let scale = band.scale();
                    *part = band.line.map(|v| v * scale);
                }
                parts[2] = softened(&softened(&parts[2]));
            }
            (Form::Waveform | Form::Voices, Some([_, bins])) => {
                self.made_up(if silent { [0.0; 2 * BINS] } else { bins }, &mut parts)
            }
            (Form::Spectrum, _) => {}
        }
        let before = self.newest;
        self.newest = (self.newest + 1) % (ROWS + 1);
        self.change = self.change.map(|change| (change - STEP / MELTING).max(0.0));
        let lanes = self.follow.lanes();
        let spectrum = self.follow.form == Form::Spectrum;
        if spectrum {
            let (rise, fall) = (pace(0.012 + 0.03 * softness), pace(0.06 + 0.16 * softness));
            let heights = self.heights(&lanes, silent);
            for (spectrum, heights) in self.spectra.iter_mut().zip(&heights) {
                spectrum.step(heights, rise, fall);
            }
        }
        let mut fullest = 0.0_f32;
        for (lane, range) in lanes.into_iter().enumerate() {
            let mut line = range.map_or([0.0; COLUMNS], |range| self.lane(lane, range, &parts));
            if self.change[lane] > 0.0 {
                for (value, before) in line.iter_mut().zip(&self.history[before][lane]) {
                    *value += (before - *value) * self.change[lane];
                }
            }
            self.history[self.newest][lane] = line;
            if lane != SPARKLES {
                fullest = fullest.max(root_mean_square(&self.history[self.newest][lane]));
            }
        }
        let full = (3.0 * fullest).min(1.0);
        self.fullness += (full - self.fullness) * pace(if full > self.fullness { 0.08 } else { 0.35 });
    }

    /// The newest line of one lane.
    fn lane(&mut self, lane: usize, range: Range, parts: &[Line; 3]) -> Line {
        let spectrum = self.follow.form == Form::Spectrum;
        let mut line: Line = if spectrum {
            self.spectra[lane].line
        } else {
            let shares = range.shares();
            std::array::from_fn(|i| (0..3).map(|band| parts[band][i] * shares[band]).sum())
        };
        if lane == SPARKLES {
            let pace = pace(FLOATING);
            for (floating, value) in self.floating.iter_mut().zip(&mut line) {
                *floating += (*value - *floating) * pace;
                *value = *floating;
            }
        }
        let top = line.iter().fold(0.0_f32, |top, v| top.max(v.abs()));
        self.peaks[lane] = top.max(self.peaks[lane] * (-STEP / 1.5).exp()).max(0.0005);
        // Over the whole width, even high notes have large folds. And a spectrum only goes up: around its middle it
        // fills the screen better.
        let (height, middle) = if spectrum {
            (0.5 + 0.5 * range.height(), 0.45 * line.iter().sum::<f32>() / COLUMNS as f32)
        } else {
            (range.height(), 0.0)
        };
        let scale = height * self.loud / self.peaks[lane];
        line.map(|v| (v - middle) * scale)
    }

    /// The spectrum for each lane that needs one, as it is right now.
    fn heights(&self, lanes: &[Option<Range>; LANES], silent: bool) -> [Line; LANES] {
        let lines = |of: &dyn Fn(Range) -> Line| {
            lanes.map(|range| range.map_or([0.0; COLUMNS], |range| softened(&softened(&of(range)))))
        };
        match (self.bins, &self.fourier) {
            _ if silent => lines(&|_| [0.0; COLUMNS]),
            (Some([_, bins]), _) => lines(&|range| spread(&bins, range)),
            (None, Some(fourier)) => {
                // Deep tones need a longer look to be told apart, which makes them a little late.
                let of = |wanted: bool, window: usize| {
                    lanes
                        .iter()
                        .flatten()
                        .any(|range| (*range == Range::Bass) == wanted)
                        .then(|| fourier.strengths(window))
                };
                let (long, short) = (of(true, WINDOW), of(false, WINDOW / 2));
                lines(&|range| {
                    let strengths = if range == Range::Bass { &long } else { &short };
                    strengths.as_ref().map_or([0.0; COLUMNS], |strengths| fourier.heights(strengths, range))
                })
            }
            (None, None) => lines(&|_| [0.0; COLUMNS]),
        }
    }

    /// Wallpaper Engine gives no samples. Each group of its bands drives a wave of its own, and together they look like
    /// a trace that has the same spectrum.
    fn made_up(&mut self, bins: [f32; 2 * BINS], parts: &mut [Line; 3]) {
        for i in 0..TONES {
            let (band, waves, speed) = tone(i);
            let range = match i {
                0..=5 => i..i + 1,
                6..=13 => 6 + (i - 6) * 11 / 4..6 + (i - 5) * 11 / 4,
                _ => 28 + (i - 14) * 9 / 2..28 + (i - 13) * 9 / 2,
            };
            let loudest = range.map(|bin| bins[bin].max(bins[BINS + bin])).fold(0.0, f32::max);
            let strength = &mut self.strengths[i];
            *strength += (loudest - *strength) * if loudest > *strength { pace(0.02) } else { pace(0.14) };
            self.phases[i] = (self.phases[i] + speed * STEP).fract();
            if *strength > 1e-5 {
                // Turning a vector is much cheaper than a sine for each point.
                let (turn_sin, turn_cos) = (TAU * waves / (COLUMNS - 1) as f32).sin_cos();
                let (mut sin, mut cos) = (-TAU * self.phases[i]).sin_cos();
                for value in &mut parts[band] {
                    *value += sin * *strength;
                    (sin, cos) = (sin * turn_cos + cos * turn_sin, cos * turn_cos - sin * turn_sin);
                }
            }
        }
    }
}

/// Height of a part of the spectrum from its strength relative to full scale.
fn height(strength: f32) -> f32 {
    let decibels = 20.0 * strength.max(1e-6).log10();
    smoothstep((decibels + 50.0) / 54.0).powf(1.5)
}

/// Evens out neighbours, because the ribbon shows sharp teeth as glaring creases.
fn softened(line: &Line) -> Line {
    let at = |i: usize, by: isize| line[i.saturating_add_signed(by).min(COLUMNS - 1)];
    std::array::from_fn(|i| (at(i, -2) + at(i, 2)) / 16.0 + (at(i, -1) + at(i, 1)) / 4.0 + at(i, 0) * 0.375)
}

/// How much of a tone belongs to bass, middle and high notes.
fn membership(hertz: f32) -> [f32; 3] {
    let above = CROSSOVERS.map(|limit| smoothstep((hertz / limit).log2() + 0.5));
    [1.0 - above[0], above[0] * (1.0 - above[1]), above[0] * above[1]]
}

/// The speaker and the position in its spectrum for a point of the screen. Bass is in the middle, the left speaker to
/// its left and the right speaker to its right.
fn place(column: usize) -> (usize, usize) {
    if column < BINS { (0, BINS - 1 - column) } else { (1, column - BINS) }
}

/// How strongly a tone shows in a spectrum of this range.
fn share(range: Range, hertz: f32) -> f32 {
    if range == Range::All { membership(hertz).iter().zip(range.shares()).map(|(a, b)| a * b).sum() } else { 1.0 }
}

/// Spreads Wallpaper Engine's bands over the screen, or those of one range.
fn spread(bins: &[f32; 2 * BINS], range: Range) -> Line {
    let [first, last] = range.bins();
    std::array::from_fn(|column| {
        let (speaker, position) = place(column);
        // Some more room for the bass, which has few bands.
        let bend = if range == Range::All { 1.4 } else { 1.0 };
        let at = first + (last - first) * (position as f32 / (BINS - 1) as f32).powf(bend);
        let (bin, part) = (at as usize, smoothstep(at.fract()));
        let value = |bin: usize| bins[speaker * BINS + bin.min(BINS - 1)];
        let strength = value(bin) + (value(bin + 1) - value(bin)) * part;
        // Roughly the pitch of this band.
        let share = share(range, 42.0 * 340.0_f32.powf(at / (BINS - 1) as f32));
        strength.min(1.0).sqrt() * share
    })
}

const WINDOW: usize = 4096;

/// The spectrum of the last samples.
#[derive(Clone)]
struct Fourier {
    /// Both speakers, as real and imaginary part.
    ring: [[f32; 2]; WINDOW],
    at: usize,
    /// Samples that make one entry, so that high sample rates do not narrow the spectrum.
    every: u32,
    sum: [f32; 2],
    count: u32,
    rate: f32,
    /// Points of half a circle.
    circle: [[f32; 2]; WINDOW / 2],
}

impl Fourier {
    fn new(rate: u32) -> Self {
        let every = (rate / 32_000).max(1);
        Self {
            ring: [[0.0; 2]; WINDOW],
            at: 0,
            every,
            sum: [0.0; 2],
            count: 0,
            rate: rate as f32 / every as f32,
            circle: std::array::from_fn(|i| {
                let (sin, cos) = (TAU * i as f32 / WINDOW as f32).sin_cos();
                [cos, -sin]
            }),
        }
    }

    fn push(&mut self, pair: [f32; 2]) {
        self.sum = [self.sum[0] + pair[0], self.sum[1] + pair[1]];
        self.count += 1;
        if self.count == self.every {
            self.ring[self.at] = self.sum.map(|v| v / self.every as f32);
            self.at = (self.at + 1) % WINDOW;
            (self.sum, self.count) = ([0.0; 2], 0);
        }
    }

    /// Strength of each tone in the last `window` samples for both speakers, up to half the sample rate.
    fn strengths(&self, window: usize) -> Vec<[f32; 2]> {
        let mut data: Vec<[f32; 2]> = vec![[0.0; 2]; window];
        for i in 0..window {
            // A raised cosine keeps the ends of the window from sounding like a click.
            let fade = 0.5 - 0.5 * (TAU * i as f32 / window as f32).cos();
            let target = (i as u32).reverse_bits() >> (u32::BITS - window.ilog2());
            data[target as usize] = self.ring[(self.at + WINDOW - window + i) % WINDOW].map(|v| v * fade);
        }
        let mut half = 1;
        while half < window {
            for start in (0..window).step_by(2 * half) {
                for i in 0..half {
                    let [c, s] = self.circle[i * (WINDOW / 2 / half)];
                    let [re, im] = data[start + half + i];
                    let (re, im) = (re * c - im * s, re * s + im * c);
                    let [a, b] = data[start + i];
                    data[start + i] = [a + re, b + im];
                    data[start + half + i] = [a - re, b - im];
                }
            }
            half *= 2;
        }
        // Two real signals went through as one complex signal. A full-scale tone comes to 1.
        let scale = 2.0 / window as f32;
        (0..window / 2)
            .map(|i| {
                let ([a, b], [c, d]) = (data[i], data[(window - i) % window]);
                [(a + c).hypot(b - d) * scale, (b + d).hypot(c - a) * scale]
            })
            .collect()
    }

    /// The tones of a range over the screen, from what [`strengths`](Self::strengths) found.
    fn heights(&self, strengths: &[[f32; 2]], range: Range) -> Line {
        let half = strengths.len();
        let [lowest, highest] = range.hertz();
        let hertz = |position: f32| lowest * (highest / lowest).powf(position / (BINS - 1) as f32);
        std::array::from_fn(|column| {
            let (speaker, position) = place(column);
            let middle = hertz(position as f32);
            let bin = |hz: f32| (hz / self.rate * (2 * half) as f32).min((half - 2) as f32);
            let (first, last) = (bin(hertz(position as f32 - 0.5)), bin(hertz(position as f32 + 0.5)));
            let between = |at: f32| {
                let (i, part) = (at as usize, smoothstep(at.fract()));
                strengths[i][speaker] + (strengths[i + 1][speaker] - strengths[i][speaker]) * part
            };
            let inside = (first.ceil() as usize..=last as usize).map(|i| strengths[i][speaker]);
            let strongest = inside.fold(between(bin(middle)), f32::max);
            // Music gets weaker towards high notes. Lift them by the same amount.
            let lifted = strongest * (middle / 100.0).max(0.5).powf(0.6);
            height(lifted) * share(range, middle)
        })
    }
}

const _: () = assert!(WINDOW.is_power_of_two() && RING >= COLUMNS + SEARCH);
