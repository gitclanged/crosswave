//! Causal pick and melody tracker on the audio clock.
//!
//! The attack test uses the upper partials so drums and a booming fundamental
//! don't dictate the timing. Pitch gets the lower partials too. History is
//! bounded and all magnitudes share one scale, including for unknown band gain.

use std::f32::consts::TAU;

// 32 ms covers 2.6 periods of the low E. The 8 kHz stream retains the
// useful guitar partials up to about 3 kHz and fits in a 256-point FFT.
const RATE: u32 = 8_000;
const N: usize = 256;
const BINS: usize = N / 2;
const E2: f32 = 82.406_89;
// Quarter-semitones, with headroom for fifths and detuning at both edges.
const NOTES: usize = 240;
// At E2 even the 32nd partial is below 2.7 kHz. Higher multiples
// contribute many accidental matches in a short window.
const HARMONICS: usize = 32;
const ORIGIN: f32 = 10.0; // Quarter-semitone grid index of E2, 2.5 semitones above its start.
const SPAN: f32 = 192.0; // Four octaves at four bins per semitone.
type Spectrum = [f32; BINS];

#[derive(Clone)]
pub struct Riff {
    pub pick: f32,
    pub pitch: f32,
    pub confidence: f32,
    // Zero means spectral input. Analyser validates the device rate.
    rate: u32,
    scale: f32,
    phase: u32,
    area: f32,
    square: f32,
    recent: f32,
    residual: f32,
    hiss: [f32; 2],
    cursor: usize,
    history: [f32; N],
    roots: [[f32; 2]; BINS],
    window: [f32; N],
    // Latest four spectra, the peak over recent music, and last frame's levels.
    past: [Spectrum; 4],
    continuous: f32,
    surge: f32,
    reference: f32,
    low: f32,
    body: f32,
    hiss_level: f32,
    since: f32,
    // Salience across several frames and the most recent candidate.
    support: [f32; NOTES],
    partials: [[f32; 2]; HARMONICS],
    pending: Option<(f32, u8)>,
    sounding: bool,
    locked: bool,
    retry: f32,
    hold: f32,
    fast_run: bool,
    interval: f32,
    density: f32,
    candidate: Option<f32>,
    log_bands: bool,
}

impl Default for Riff {
    fn default() -> Self {
        let angle = |i: usize| TAU * i as f32 / N as f32;
        Self {
            pick: 0.0,
            pitch: 0.0,
            confidence: 0.0,
            rate: 0,
            scale: 0.0,
            phase: 0,
            area: 0.0,
            square: 0.0,
            recent: 0.0,
            residual: 0.0,
            hiss: [0.0; 2],
            cursor: 0,
            history: [0.0; N],
            roots: std::array::from_fn(|i| [angle(i).cos(), -angle(i).sin()]),
            // A Hann taper with coherent gain corrected for a one-sided spectrum.
            window: std::array::from_fn(|i| (1.0 - angle(i).cos()) * (2.0 / N as f32)),
            past: [[0.0; BINS]; 4],
            continuous: 0.0,
            surge: 0.0,
            reference: 0.0,
            since: 1.0,
            low: 0.0,
            body: 0.0,
            hiss_level: 0.0,
            support: [0.0; NOTES],
            pending: None,
            sounding: false,
            locked: false,
            retry: 0.0,
            hold: 0.0,
            fast_run: false,
            interval: 0.5,
            density: 0.0,
            candidate: None,
            log_bands: false,
            // A gentle rolloff avoids giving every subharmonic of a strong
            // partial equal credit. Distortion can bury the fundamental.
            partials: std::array::from_fn(|i| {
                let h = (i + 1) as f32;
                [48.0 * h.log2(), h.powf(-0.30)]
            }),
        }
    }
}

impl Riff {
    pub fn reset(&mut self) {
        if self.rate != 0 || self.reference != 0.0 {
            *self = Self::default();
        }
    }

    pub fn set_rate(&mut self, rate: u32) {
        if rate != self.rate {
            self.reset();
            self.rate = rate;
            self.scale = RATE as f32 / rate.max(1) as f32;
        }
    }

    /// Integrate exactly one 8 kHz interval per entry even at e.g. 44100 Hz.
    /// A roughly 5:2 mix retains antiphase content and attenuates combing from
    /// delayed doubles. The variance inside each interval measures hiss.
    #[inline]
    pub fn sample(&mut self, [l, r]: [f32; 2]) {
        let x = 0.72 * l + 0.28 * r;
        self.phase += RATE;
        self.area += x;
        self.square += x * x;
        if self.phase >= self.rate {
            self.phase -= self.rate;
            let tail = x * (self.phase as f32 / RATE as f32);
            let scale = self.scale;
            let mean = (self.area - tail) * scale;
            self.recent += mean * mean;
            self.residual += (self.square - tail * x) * scale - mean * mean;
            self.area = tail;
            self.square = tail * x;
            self.history[self.cursor] = mean;
            self.cursor = (self.cursor + 1) % N;
        }
    }

    /// Pack the even samples into the real part and the odd into the imaginary
    /// part. One half-size complex FFT supplies both real transforms.
    fn spectrum(&self) -> Spectrum {
        let mut z = [[0.0; 2]; BINS];
        for (i, pair) in z.iter_mut().enumerate() {
            // Seven reversed index bits, shifted left one for sample pairs.
            let j = i.reverse_bits() >> (usize::BITS - N.ilog2());
            let at = |k: usize| self.history[(self.cursor + k) % N] * self.window[k];
            *pair = [at(j), at(j + 1)];
        }
        // Fixed strides let the compiler unroll the small butterflies.
        #[inline(always)]
        fn stage<const SIZE: usize>(z: &mut [[f32; 2]; BINS], roots: &[[f32; 2]; BINS]) {
            let stride = N / SIZE;
            for group in z.as_chunks_mut::<SIZE>().0 {
                let (first, last) = group.split_at_mut(SIZE / 2);
                for (i, (a, b)) in first.iter_mut().zip(last).enumerate() {
                    let [c, s] = roots[i * stride];
                    let x = b[0] * c - b[1] * s;
                    let y = b[0] * s + b[1] * c;
                    *b = [a[0] - x, a[1] - y];
                    a[0] += x;
                    a[1] += y;
                }
            }
        }
        stage::<2>(&mut z, &self.roots);
        stage::<4>(&mut z, &self.roots);
        stage::<8>(&mut z, &self.roots);
        stage::<16>(&mut z, &self.roots);
        stage::<32>(&mut z, &self.roots);
        stage::<64>(&mut z, &self.roots);
        stage::<128>(&mut z, &self.roots);
        std::array::from_fn(|i| {
            let [a, b] = z[i];
            let [c, d] = z[(BINS - i) % BINS];
            let [u, v] = self.roots[i];
            // Separate the even and odd transforms by conjugate symmetry,
            // then delay the odd samples by one sample before adding.
            let x = a + c + u * (b + d) + v * (a - c);
            let y = b - d + v * (b + d) - u * (a - c);
            0.5 * (x * x + y * y).sqrt()
        })
    }

    pub fn listen(&mut self, dt: f32) {
        let mag = self.spectrum();
        // Squared Hann window, approximately integrated over the last three
        // packets. Spectral energy is three times time-domain mean square.
        let power = self.residual.max(0.0) * 3.0 / (RATE as f32 * dt);
        self.residual = 0.0;
        let mut hiss = (0.1 * power + 0.73 * self.hiss[0] + 0.17 * self.hiss[1]).sqrt();
        if self.rate < 36_000 {
            // Below common 44.1/48 kHz device rates the discarded power
            // underestimates hiss. Use the top 750 Hz too. Three-bin spacing
            // steps outside a Hann peak. Mix mean magnitude with the minimum
            // of three samples so a few harmonics don't look like a noise bed.
            // 24 bins plus 18 minima at roughly half height times 3.5 gives
            // about 55 times the mean, before the 0.38 noise gate below.
            let floor: f32 = mag[104..].windows(7).map(|v| v[0].min(v[3]).min(v[6])).sum();
            hiss = hiss.max(floor * 3.5 + mag[104..].iter().sum::<f32>());
        }
        self.hiss = [power, self.hiss[0]];
        let recent = (self.recent / (RATE as f32 * dt)).sqrt();
        self.recent = 0.0;
        self.frame(mag, hiss, recent, dt);
    }

    pub fn bands(&mut self, bins: &[f32], dt: f32) {
        self.set_rate(0);
        // Leave headroom for summing squares even with a broken source.
        let clean = |x: f32| if x.is_finite() { x.clamp(0.0, 1e6) } else { 0.0 };
        let mut mag = [0.0; BINS];
        for i in 0..64 {
            mag[i] = clean(bins[i]).max(clean(bins[64 + i]));
        }
        // Repeated nonzero values low down suggest several bands draw from
        // the same FFT bin (log spacing). Require a majority of those pairs.
        // Otherwise allow nearly uniform steps across the bass.
        if mag[..10].windows(2).filter(|p| p[0] > 0.0 && p[0] == p[1]).count() >= 5 {
            self.log_bands = true;
        }
        // The final sixth is mostly cymbals and breath in either layout.
        let hiss = energy(&mag[54..64]);
        self.frame(mag, hiss, 0.0, dt);
    }

    /// Compare with roughly 20 ms ago (one callback for sparse spectra).
    /// Positive flux uses a three-bin maximum to let partials drift. For much
    /// wider bands let a neighbour mask only 60% to preserve adjacent notes.
    /// Also measure raw one-hop and two-hop rises for the attack shape.
    fn flux(&self, mag: &Spectrum, range: std::ops::Range<usize>, dt: f32) -> [f32; 3] {
        let old = &self.past[usize::from(dt < 0.018)];
        let neighbour = if self.rate == 0 { 0.6 } else { 1.0 };
        let mut flux = [0.0; 3];
        for i in range {
            let nearby = old[i - 1].max(old[i + 1]);
            let before = old[i].max(neighbour * nearby);
            for (sum, v) in flux.iter_mut().zip([before, self.past[0][i], self.past[1][i]]) {
                let up = (mag[i] - v).max(0.0);
                *sum += up * up;
            }
        }
        flux.map(f32::sqrt)
    }

    // Repeated saturated strums can exchange partials with almost no change
    // in level. Compare the shape of two spectra by cosine distance. Sum pairs
    // 30 ms apart to average out beating of unresolved partials. One band
    // callback already spans 33 ms. Compute mid and upper distances together.
    fn changed(&self, mag: &Spectrum, lo: usize, mid: usize, hi: usize) -> (f32, f32) {
        let moments = |range: std::ops::Range<usize>| {
            let (mut a, mut b, mut ab) = (0., 0., 0.);
            for i in range {
                let (x, y) = if self.rate == 0 {
                    (mag[i], self.past[0][i])
                } else {
                    (mag[i] + self.past[0][i], self.past[2][i] + self.past[3][i])
                };
                a += x * x;
                b += y * y;
                ab += x * y;
            }
            (a, b, ab)
        };
        // Take roots separately to avoid underflow with small band gains.
        let distance = |a: f32, b: f32, ab: f32| 1.0 - ab / (a.sqrt() * b.sqrt()).max(1e-35);
        let (a, b, ab) = moments(mid..hi);
        let (c, d, cd) = moments(lo..mid);
        (distance(a + c, b + d, ab + cd), distance(a, b, ab))
    }

    /// Resolve a power chord where the fifth is louder than the root.
    /// Root, fifth and octave repeat together every two root cycles.
    /// At 8 kHz the longest lag below covers even a slightly flat low E.
    fn chord_root(&self) -> Option<f32> {
        // Two short differences accent the string harmonics over bass,
        // vocal and alias noise, with a zero at both DC and Nyquist.
        let mut diff = [0.; N];
        for (i, x) in diff.iter_mut().enumerate() {
            let at = (self.cursor + i) % N;
            let back = |n: usize| self.history[(at + N - n) % N];
            *x = (back(0) - back(1)) - (back(2) - back(3));
        }
        // Normalized correlation against the latest 5 ms. Process eight
        // lags together so the inner loop can use independent vector lanes.
        let mut best = 0.;
        let mut lag = 0.;
        let mut previous = 0.;
        for start in (16..216).step_by(8) {
            let mut dot = [0.; 8];
            let mut power = [0.; 8];
            for i in 216..N {
                let x = diff[i];
                let other = &diff[i - start - 7..=i - start];
                for j in 0..8 {
                    let y = other[j];
                    dot[j] += x * y;
                    power[j] += x * x + y * y;
                }
            }
            for j in (0..8).rev() {
                let tau = (start + 7 - j) as f32;
                let score = 2. * dot[j] / (power[j] + 1e-16);
                // At the passband centre a half-sample offset reduces
                // correlation to about 0.63. Also test between samples.
                let half = 0.79 * (score + previous);
                let value = score.max(half);
                // Prefer the first strong period over its later multiples.
                if value > 1.2 * best || (tau - lag < 2.0 && value > best) {
                    best = value;
                    lag = tau - if half > score { 0.5 } else { 0.0 };
                }
                previous = score;
            }
        }
        // The score includes the half-sample compensation. Only trust
        // clear repetitions. Keep higher melodies on the spectral tracker.
        if best < 0.85 || lag < 35.0 {
            return None;
        }
        let note = 12.0 * (RATE as f32 / E2 / lag).log2();
        Some((if note < -0.6 { note + 12.0 } else { note }).max(0.0) / 48.0)
    }

    fn frame(&mut self, mag: Spectrum, hiss: f32, recent: f32, dt: f32) {
        let bands = self.rate == 0;
        // 500..3125 Hz puts most of the bass below the attack detector.
        // Test for brightness above 2 kHz too. Use similarly broad regions
        // for bands, extending higher as fewer bins cover the upper octaves.
        let (lo, split, hi) = if !bands {
            (16, 64, 100)
        } else if self.log_bands {
            (31, 43, 53)
        } else {
            (19, 36, 46)
        };
        let low = energy(&mag[..lo]);
        let body = energy(&mag[lo..hi]);
        let bright = energy(&mag[split..hi]);
        let peak = mag[lo..hi].iter().copied().fold(0.0, f32::max);
        let [rise, edge, change] =
            if bands || self.since + dt > 0.070 { self.flux(&mag, lo..hi, dt) } else { [0.0; 3] };

        // A one-second falling peak spans several plucks. The PCM floor
        // rejects idle noise. Unknown band gain needs only a numerical floor.
        let floor = if bands { 1e-14 } else { 0.001 };
        let silent = low + body + hiss < floor;
        self.reference = body.max(self.reference * (-dt).exp()).max(floor);
        self.since += dt;
        self.hold = (self.hold - dt).max(0.0);
        // Estimate how consistently partials fill the midrange. Require
        // at least 16 distinct peaks within about 25 dB of the body. Isolated
        // hits and most clean leads only cross this threshold briefly.
        if !bands {
            let broad = body > 0.40 * self.reference
                && bright > 0.175 * body
                && low < 5.0 * body
                && hiss < 1.75 * body
                && mag[15..112]
                    .windows(3)
                    .map(|v| usize::from((v[1] > v[0]) & (v[1] >= v[2]) & (v[1] > 0.055 * body)))
                    .sum::<usize>()
                    >= 16;
            self.density += 0.035 * (if broad { 1.0 } else { 0.0 } - self.density);
        }
        self.pick *= (-dt / 0.045).exp(); // 3.6% remains at 150 ms
        self.confidence *= (-dt / 0.55).exp(); // bridge a beat at about 110 bpm

        // Onsets closer than 160 ms can overlap, leaving less new energy.
        // Otherwise raise the bar while bass jumps by about 5 dB. This
        // rejects the click before a kick has reached its full strength.
        let fast = self.since < 0.16;
        let bass_attack = low > 1.7 * self.low && !fast;
        let bass_limit = match (bands, bass_attack) {
            (false, false) => 0.12,
            (false, true) => 0.30,
            // A 20 dB noise jump over heavy bass is often a hat or snare.
            (true, false) if hiss > 10.0 * self.hiss_level => 0.10,
            (true, false) => 0.05,
            (true, true) => 0.10,
        };
        // More bins cover the bass on a pitch scale. Fewer cover the hiss,
        // so require a larger mid/hiss ratio. These and the flux fractions
        // below are empirical margins from clean plucks, voices and drums.
        let enough_mid = body > low * bass_limit && body > hiss * if bands { 1.6 } else { 0.38 };
        // A clean note can be dark if one peak carries a quarter of the energy
        // and the attack is clear (about 8 dB up, within 7 dB of the bass).
        let clean = body > 0.45 * low && peak > 0.5 * body && body > 2.5 * self.body;
        let bright_enough = bright > body * if bands { 0.21 } else { 0.105 };
        // If the Hann window has barely caught the leading edge, the last
        // block can dwarf the spectrum. Wait for usable energy (within 23 dB).
        let string = enough_mid && (clean || bright_enough) && body > 0.07 * recent;

        let sharp = if bands {
            // A level recovery that simply restores the same bands as two
            // frames ago is often pumping. Allow it in an already rapid run.
            fast || body <= self.body || change > 0.22 * body
        } else {
            // A fast attack should be visible in a single 10 ms hop. Ease
            // this for strong new energy or a rapid run partly under noise.
            let threshold = if fast || rise > 0.45 * self.reference { 0.25 } else { 0.47 };
            edge > threshold * body || (fast && rise > 0.5 * body)
        };
        let relative = if fast { 0.21 } else { 0.34 };
        let pluck = sharp && string && rise > relative * body && rise > 0.16 * self.reference;
        // At 30 Hz a short scratch can fit entirely beneath a fading chord.
        // Look for a treble burst (>6 dB) against falling but still bright
        // mids. Demand substantial mids over hiss to veto cymbals.
        let scratch = bands
            && fast
            && body < 0.75 * self.body
            && body > 0.12 * self.reference
            && hiss > 2.0 * self.hiss_level
            && hiss > 0.02 * self.reference
            && body > 4.0 * hiss
            && bright > 0.4 * body;

        // Demand a continuously bright bed for most of a second before
        // relaxing the onset test. A gap, a distinct attack in coarse bands
        // or a cymbal-dominated frame ends that evidence.
        let sustained = body > 0.30 * self.reference
            && bright > 0.09 * self.reference
            && if bands { hiss < 0.55 * body && rise < 0.62 * body } else { hiss < 2.6 * body };
        self.continuous = if sustained { (self.continuous + dt).min(2.0) } else { 0.0 };
        let dense = self.continuous > 0.80;
        // The upper partials must change substantially, backed by either
        // movement in the whole spectrum or a short burst of pick noise.
        let surge = hiss > self.hiss_level * if bands { 1.25 } else { 1.10 };
        let spaced = self.since > if bands { 0.115 } else { 0.095 };
        let stroke = if dense
            && spaced
            && bright > 0.18 * body
            && hiss < 1.95 * body
            && (bands || self.density > 0.18)
            && low < body * if bands { 8.0 } else { 6.0 }
        {
            let (all, upper) =
                if bands { self.changed(&mag, lo, split - 5, hi) } else { self.changed(&mag, lo, 40, 112) };
            let noise = surge || self.surge > 0.0;
            if bands {
                0.6 * all + 0.4 * upper > 0.04 && (noise || all > 0.09)
            } else {
                upper > 0.11 && (noise || all > 0.13)
            }
        } else {
            false
        };
        self.surge = if surge { 0.04 - dt * 0.5 } else { (self.surge - dt).max(0.0) };
        if !bands {
            self.past[3] = self.past[2];
            self.past[2] = self.past[1];
        }
        self.past[1] = self.past[0];
        self.past[0] = mag;
        self.body = body;
        self.low = low;
        self.hiss_level = hiss;
        // Cover a strum and its early reflections, leaving room for 10 Hz.
        if !silent
            && self.since > 0.070
            && (pluck || scratch || stroke)
            && (!dense || bands || spaced || rise > 0.50 * body)
        {
            self.fast_run = self.since < 0.135;
            self.interval += 0.25 * (self.since.min(0.5) - self.interval);
            self.since = 0.0;
            // Compress the visible range. A masked scratch gets half credit.
            let strength = if scratch {
                0.5 * body
            } else if stroke {
                rise.max(0.32 * body)
            } else {
                rise
            };
            self.pick = (strength / self.reference).sqrt().min(1.0);
            // A lone pick earns partial trust. A phrase tops it up to one.
            self.confidence = (self.confidence + 0.65 * self.pick + 0.25).min(1.0);
            self.support.fill(0.0);
            self.pending = None;
            self.locked = false;
            self.retry = 0.0;
        }
        // Remove invisible tails. Don't estimate pitch from a dying note
        // over 21 dB down or from the noise that outlasts it.
        if self.pick < 0.025 {
            self.pick = 0.0;
        }
        if self.confidence < 0.005 || silent {
            self.confidence = 0.0;
            self.pitch = 0.0;
            self.sounding = false;
            self.hold = 0.0;
            self.locked = false;
        } else if body > 0.085 * self.reference && body > hiss * if bands { 1.4 } else { 0.45 } {
            // Long isolated chords give the harmonic tracker ample time.
            // Use waveform evidence on repeated strokes and dense passages.
            let chord = !bands && ((self.interval < 0.32 && self.density > 0.62) || (dense && self.density > 0.19));
            // Give the pick transient 20 ms to clear. A new estimate at
            // most every other hop is enough to confirm a stable root.
            if chord && !self.locked && self.since >= 0.019 && self.since < 0.095 && self.since >= self.retry {
                self.retry = self.since + 0.019;
                if let Some(root) = self.chord_root() {
                    let matches = self.candidate.is_some_and(|p| (p - root).abs() < 0.025);
                    self.candidate = Some(root);
                    // Allow rapid note changes. Over a sustained chord ask
                    // for two estimates within 1.2 semitones before moving.
                    if (!dense && self.fast_run) || self.hold <= 0.0 || (self.pitch - root).abs() < 0.025 || matches {
                        self.pitch = root;
                        self.sounding = true;
                        self.locked = true;
                        self.hold = 0.45;
                    }
                }
            }
            let held = chord && self.hold > 0.0 && (dense || !self.fast_run);
            if !(held || self.locked && self.since < 0.19) {
                self.track(&mag);
            }
        }
    }

    /// Approximate quarter-semitones above E2. The two band mappings are
    /// hypotheses only. Neither enters the timing test as an exact frequency.
    fn note(&self, bin: f32) -> f32 {
        if self.rate != 0 {
            48.0 * (bin * (RATE as f32 / N as f32 / E2)).log2()
        } else if self.log_bands {
            // 20 Hz to 16 kHz. Place a peak slightly below the interval
            // centre since magnitudes usually fall with frequency.
            48.0 * (20.0 / E2).log2() + (bin + 0.4) * (48.0 * 800f32.log2() / 64.0)
        } else if bin < 15.0 {
            // Roughly 40 Hz at the bottom, then 23 Hz steps to 380 Hz.
            48.0 * ((bin + 1.5) * (23.0 / E2)).log2()
        } else {
            // Widen to roughly 14 kHz by band 63.
            48.0 * (380.0 / E2).log2() + (bin - 15.0) * 5.2
        }
    }

    fn track(&mut self, mag: &Spectrum) {
        let bands = self.rate == 0;
        // Include low harmonics for pitch but avoid the kick and the top
        // of the decimated spectrum. Drop peaks >24 dB below the strongest.
        let (start, end) = if !bands {
            (5, 112)
        } else if self.log_bands {
            (19, 50)
        } else {
            (5, 45)
        };
        let floor = mag[start..end].iter().copied().fold(0.0, f32::max) * 0.065;
        let mut bins = [0.0; NOTES];
        let mut total = 0.0;
        let mut strongest = 0.0f32;
        for i in start..end {
            let (a, b, c) = (mag[i - 1], mag[i], mag[i + 1]);
            if b <= a || b < c || b < floor {
                continue;
            }
            // Vertex of the parabola through three magnitudes. Splitting
            // the denominator this way keeps it positive on a flat shoulder.
            let k = i as f32 + 0.5 * (c - a) / ((b - a) + (b - c));
            let note = self.note(k);
            // Diminish bass bleed below about 300 Hz. On coarse bands
            // several harmonics merge above 1.3 kHz, so reduce their votes.
            let separation = if bands { ((240.0 - note) / 96.0).clamp(0.35, 1.0) } else { 1.0 };
            let weight = b * ((note - 46.0) * 0.0225).clamp(0.12, 1.0) * separation;
            total += weight;
            strongest = strongest.max(weight);
            // Each peak supports all fundamentals f/h. Distribute between
            // grid points so even a detuned string gets a consistent vote.
            for &[step, factor] in &self.partials {
                let vote = note + ORIGIN - step;
                if vote < 0.0 {
                    break;
                }
                let j = vote as usize;
                if j < NOTES - 1 {
                    let height = weight * factor;
                    let right = height * (vote - j as f32);
                    bins[j] += height - right;
                    bins[j + 1] += right;
                }
            }
        }
        if total == 0.0 {
            return;
        }

        // Smooth over half a semitone either way. Low fundamentals attract
        // more accidental votes, so subtract a floor tapering from 12% to 1%.
        let mut scores = [0.0; NOTES];
        for i in 4..NOTES - 4 {
            let sum = bins[i] + 0.78 * (bins[i - 1] + bins[i + 1]) + 0.35 * (bins[i - 2] + bins[i + 2]);
            scores[i] = (sum - total * (0.12 - 0.0006 * i as f32).max(0.01)).max(0.0);
        }
        // When many peaks compete (5 to 9 full-strength equivalents),
        // reward a root supported by a fifth, 7 semitones above. Cap the
        // bonus at 38% so the fifth cannot invent a missing root. Coarse
        // bands merge too many partials to support this inference.
        let dense = if bands { 0.0 } else { ((total / strongest - 5.0) * 0.25).clamp(0.0, 1.0) };
        let mut best = 0.0;
        let mut index = 0;
        let previous = self.pitch * SPAN + ORIGIN;
        // Keep about 20 ms of salience. Allow slightly flat notes below
        // E2, and favour the current semitone much more after the attack.
        for i in 4..=202 {
            let extra = 0.38 * dense * scores[i + 28].min(scores[i]);
            self.support[i] = self.support[i] * if bands { 0.22 } else { 0.6 } + scores[i] + extra;
            let close = (previous - i as f32).abs() <= 4.0;
            let value = if self.sounding && close {
                self.support[i] * if self.since > 0.045 { 1.55 } else { 1.12 }
            } else {
                self.support[i]
            };
            if value > best {
                best = value;
                index = i;
            }
        }
        if best >= total * 0.08 {
            self.follow_pitch(((index as f32 - ORIGIN) / SPAN).max(0.0));
        }
    }

    fn follow_pitch(&mut self, candidate: f32) {
        let distance = (self.pitch - candidate).abs();
        // Agreement within about two semitones covers bends and coarse bins.
        let repeats = match self.pending {
            Some((note, n)) if (note - candidate).abs() < 0.04 => n.saturating_add(1),
            _ => 1,
        };
        // Allow 45 ms to settle. For PCM check a second frame or take the
        // integrated estimate by 20 ms. One band update already spans 33 ms.
        let attack = self.since < 0.045 && (self.rate == 0 || repeats >= 2 || self.since >= 0.02);
        // Without an attack, require roughly 40 ms confirmation and avoid
        // jumping an octave to a harmonic or backing part.
        let confirmed = repeats >= if self.rate == 0 { 2 } else { 4 };
        if self.sounding && distance < 0.045 {
            self.pitch += 0.55 * (candidate - self.pitch);
        } else if attack || (confirmed && (distance < 0.22 || !self.sounding)) {
            self.pitch = candidate;
            self.sounding = true;
        }
        self.pending = Some((candidate, repeats));
    }
}

fn energy(s: &[f32]) -> f32 {
    s.iter().map(|v| v * v).sum::<f32>().sqrt()
}

#[cfg(test)]
mod tests {
    use super::super::{Analyser, Levels};
    use super::*;

    #[test]
    fn silence_is_exact_even_after_an_attack() {
        let mut a = Analyser::default();
        let mut heard = false;
        for i in 0..80 {
            if i == 10 {
                a.samples((0..480).map(|j| (TAU * 700.0 * j as f32 / 48_000.0).sin() * 0.4), 48_000, 1);
            } else {
                a.pcm(&[0.0; 480], 48_000, 1);
            }
            let l = a.advance(0.01, 0.0);
            heard |= l.pick > 0.0;
            if !(10..35).contains(&i) {
                assert_eq!((l.pick, l.pitch, l.riff), (0., 0., 0.));
            }
        }
        assert!(heard);
        a.spectrum(&[0.0; 128], 0.033);
        assert_eq!(a.advance(2.0, 0.5), Levels::default());
    }

    #[test]
    fn ignores_non_finite_audio_and_invalid_formats() {
        let mut a = Analyser::default();
        let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        for rate in [0, 1, 7999, 8000, 11025, 48001, 768000, 768001, u32::MAX] {
            for channels in [0, 1, 3, usize::MAX] {
                a.samples(bad.into_iter().cycle().take(24_000), rate, channels);
                assert_eq!(a.advance(0.1, 0.5), Levels::default());
            }
            a.spectrum(&[f32::NAN; 128], 0.033);
            a.spectrum(&[1.0; 128], f32::NAN);
            assert_eq!(a.advance(0.1, 0.5), Levels::default());
        }
    }

    #[test]
    fn real_transform_and_fractional_sample_clock() {
        for rate in [8000, 8001, 11025, 44100, 96000, 767999, 768000] {
            let mut r = Riff::default();
            r.set_rate(rate);
            for i in 0..rate / 20 {
                let x = 0.5 * (TAU * 625.0 * i as f32 / rate as f32).sin();
                r.sample([x, x]);
            }
            let bins = r.spectrum();
            assert!((bins[20] - 0.5).abs() < 0.02, "{rate} {}", bins[20]);
            assert!((bins[19] - 0.25).abs() < 0.02);
            assert!(bins[18] < 0.01);
        }
    }

    #[test]
    fn follows_four_fast_plucks_over_bass() {
        for rate in [8000, 44100, 48000, 768000] {
            let mut a = Analyser::default();
            let hop = rate / 100;
            let mut last = 0.0;
            for hz in [220.0, 329.63, 293.66, 392.0] {
                let mut attacks = 0;
                for block in 0..11 {
                    let signal = (0..hop).map(|i| {
                        let t = (i + block * hop) as f32 / rate as f32;
                        let phase = TAU * t * hz;
                        let pluck = (1..=11).map(|k| (phase * k as f32).sin() / (k as f32).sqrt()).sum::<f32>();
                        0.12 * pluck * (-22.0 * t).exp() + 0.13 * (TAU * 55.0 * t).sin()
                    });
                    a.samples(signal, rate, 1);
                    let l = a.advance(0.01, 0.5);
                    attacks += usize::from(l.pick > last + 0.06);
                    last = l.pick;
                    if block == 6 {
                        assert!(l.riff > 0.3, "{rate} {hz} {l:?}");
                        assert!((l.pitch * 48.0 - 12.0 * (hz / E2).log2()).abs() < 1.5, "{rate} {hz} {l:?}");
                    }
                }
                assert_eq!(attacks, 1, "{rate} {hz}");
            }
        }
    }

    #[test]
    fn bands_work_without_repeated_bins_and_with_unknown_gain() {
        for gain in [1e-6, 0.1, 100.0] {
            let mut a = Analyser::default();
            let mut bins = [0.0; 128];
            for (i, amplitude) in [(15, 1.0), (24, 0.8), (30, 0.7), (33, 0.6), (37, 0.5)] {
                bins[64 + i] = amplitude * gain;
            }
            a.spectrum(&bins, 1.0 / 30.0);
            let l = a.advance(1.0 / 30.0, 0.5);
            assert!(l.pick > 0.5 && l.riff > 0.5 && l.pitch > 0.1, "{l:?}");
            for _ in 0..6 {
                a.spectrum(&bins, 1.0 / 30.0);
                a.advance(1.0 / 30.0, 0.5);
            }
            assert_eq!(a.advance(0.001, 0.5).pick, 0.0);
        }
    }
}
