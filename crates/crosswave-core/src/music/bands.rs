//! Layout-invariant audio analysis for Wallpaper Engine's 128-band spectrum input.
//!
//! Wallpaper Engine supplies 64 linear magnitudes per speaker (~25..60 Hz) with an unknown volume
//! scale and an unspecified frequency layout. This module infers independent frequency steps online,
//! resamples the spectrum into 32 canonical bands, and runs a causal log-compressed SuperFlux kick
//! detector with zero look-ahead, zero heap allocation, and no `unsafe`.

#![allow(clippy::needless_range_loop, reason = "most loops walk several arrays side by side")]

use crate::clock::smoothstep;

/// Number of bands per speaker supplied by Wallpaper Engine.
const RAW_BINS: usize = 64;
/// Number of canonical physical bands: 12 low (~23..281 Hz), 12 mid (~281..2600 Hz), 8 treble.
const CANON_BINS: usize = 32;
const LOW_BINS: usize = 12;
const MID_BINS: usize = 12;
const TREBLE_BINS: usize = 8;

/// Ring buffer depth for causal SuperFlux lag (covers ~100 ms even at 60 Hz).
const FLUX_HIST: usize = 6;
/// Ring buffer depth for causal median/mean ODF thresholding (~0.65..1.0 s).
const ODF_HIST: usize = 25;
/// Ring buffer depth for 30 Hz resampled ODF used by the weak causal tempo expectation (~8.5 s).
/// Power of two so index wrapping compiles to a single bitmask.
const TEMPO_HIST: usize = 256;
const TEMPO_MASK: usize = TEMPO_HIST - 1;
/// Fixed step (30 Hz) for tempo autocorrelation so lag indices are independent of input FPS.
const TEMPO_STEP: f32 = 1.0 / 30.0;
/// Lag range in 30 Hz ticks: 9..=92 covers 0.30..3.07 s (200 BPM beats up to 78 BPM full bars).
const LAG_MIN: usize = 9;
const LAG_MAX: usize = 92;

/// Silence gate thresholds on maximum raw bin amplitude.
/// Quiet noise at 1e-4 (-80 dB) stays exact zero; music at -35 dB (~3e-3..2e-2) passes cleanly.
const GATE_LOW: f32 = 0.0002;
const GATE_SPAN: f32 = 0.0004;

/// Maximum finite raw bin magnitude accepted before clamping (prevents overflow on malformed input).
const MAX_BIN: f32 = 1.0e4;

/// SuperFlux log compression factor `ln(1 + GAMMA * norm)`.
/// Moderate gamma (4.0) keeps crushed/limited and fast mixes responsive while preserving clear
/// amplitude separation between kick drums and softer bass plucks.
const LOG_GAMMA: f32 = 4.0;

/// Minimum time between consecutive beat triggers (seconds). Long enough (~3 frames at 30 Hz)
/// to prevent single-kick double-triggers while tracking fast double kicks and ghost-kick pairs.
const COOLDOWN_S: f32 = 0.095;

/// Analysis result for one 128-bin spectrum frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// Linear strength of bass (~20..180 Hz), comparable with `mid`, `treble`, and `strength`.
    pub bass: f32,
    /// Linear strength of middle notes (~180..2600 Hz).
    pub mid: f32,
    /// Linear strength of high notes (~2600 Hz and up).
    pub treble: f32,
    /// Linear strength of the whole spectrum (`sqrt(bass^2 + mid^2 + treble^2)`).
    pub strength: f32,
    /// Kick-drum / bass-hit onset strength in `0..=1`.
    pub beat: f32,
}

/// Stateful, layout-invariant analyser for Wallpaper Engine's 128-band spectrum stream.
#[derive(Clone)]
pub struct Bands {
    /// Running estimate of adjacent relative difference `|x[b] - x[b-1]| / (x[b] + x[b-1])`.
    adj_diff: [f32; RAW_BINS],
    /// Running estimate of 2nd-difference curvature (near zero on both exact duplicates and
    /// linearly interpolated oversampled low bands).
    adj_curv: [f32; RAW_BINS],
    /// Count of active observations per adjacent bin pair (for fast initial convergence).
    adj_obs: [u16; RAW_BINS],
    /// Slow adaptive reference strength for scale-invariant log compression.
    level_ref: f32,
    /// History of compressed canonical spectra for SuperFlux lag.
    log_hist: [[f32; CANON_BINS]; FLUX_HIST],
    /// Duration (seconds) of each frame stored in `log_hist`.
    dt_hist: [f32; FLUX_HIST],
    hist_head: usize,
    hist_len: usize,
    /// Recent onset detection function values for causal median thresholding.
    odf_hist: [f32; ODF_HIST],
    odf_head: usize,
    odf_len: usize,
    /// Slow-decaying ODF peak scale for separating main kicks from softer bass plucks.
    odf_peak: f32,
    /// Previous frame's ODF value (for rising-edge triggering).
    prev_odf: f32,
    /// ODF strength at the most recent trigger (lets a much stronger kick override a ghost hit).
    last_trig_odf: f32,
    /// Seconds elapsed since the most recent trigger.
    since_trig: f32,
    /// 30 Hz resampled ODF ring buffer for weak causal tempo/groove expectation.
    tempo_buf: [f32; TEMPO_HIST],
    tempo_head: usize,
    tempo_len: usize,
    tempo_acc: f32,
    tempo_pending: f32,
    /// Current best repetition period in 30 Hz ticks (sub-frame refined) and confidence in 0..=1.
    tempo_period: f32,
    tempo_conf: f32,
    /// Counts 30 Hz ticks so lag search runs at ~7.5 Hz instead of every frame.
    tempo_tick: u32,
    /// Continuous silence duration in seconds.
    silent_for: f32,
}

impl Default for Bands {
    fn default() -> Self {
        Self::new()
    }
}

impl Bands {
    /// Creates a fresh listener with a neutral (independent-bin) prior.
    pub fn new() -> Self {
        Self {
            adj_diff: [0.35; RAW_BINS],
            adj_curv: [0.35; RAW_BINS],
            adj_obs: [0; RAW_BINS],
            level_ref: 0.0,
            log_hist: [[0.0; CANON_BINS]; FLUX_HIST],
            dt_hist: [1.0 / 30.0; FLUX_HIST],
            hist_head: 0,
            hist_len: 0,
            odf_hist: [0.0; ODF_HIST],
            odf_head: 0,
            odf_len: 0,
            odf_peak: 0.0,
            prev_odf: 0.0,
            last_trig_odf: 0.0,
            since_trig: 1.0,
            tempo_buf: [0.0; TEMPO_HIST],
            tempo_head: 0,
            tempo_len: 0,
            tempo_acc: 0.0,
            tempo_pending: 0.0,
            tempo_period: 15.0,
            tempo_conf: 0.0,
            tempo_tick: 0,
            silent_for: 0.0,
        }
    }

    /// Processes 128 linear magnitudes (64 left, 64 right) and `seconds` elapsed since the last call.
    pub fn hear(&mut self, bins: &[f32], seconds: f32) -> Reading {
        if bins.len() != RAW_BINS * 2 || !seconds.is_finite() || seconds <= 0.0 {
            return Reading::default();
        }
        // Long stall: clear stale transient buffers while preserving inferred layout.
        if seconds > 0.25 {
            self.clear_transients();
        }
        let dt = seconds.clamp(0.005, 0.100);

        // 1. Sanitize and combine stereo channels via RMS energy (favors centered kicks).
        let mut mag = [0.0_f32; RAW_BINS];
        let mut peak_bin = 0.0_f32;
        for b in 0..RAW_BINS {
            let l = sanitize(bins[b]);
            let r = sanitize(bins[RAW_BINS + b]);
            let m = (0.5 * (l * l + r * r)).sqrt();
            mag[b] = m;
            if m > peak_bin {
                peak_bin = m;
            }
        }

        // 2. Silence gate.
        let gate = smoothstep((peak_bin - GATE_LOW) / GATE_SPAN);
        if gate <= 0.0 {
            self.silent_for += dt;
            self.since_trig = (self.since_trig + dt).min(10.0);
            if self.silent_for > 0.25 {
                self.clear_transients();
            }
            return Reading::default();
        }
        self.silent_for = 0.0;

        // 3. Online layout inference: measure adjacent bin independence and integrate into `u[b]`.
        self.update_layout(&mag, peak_bin);
        let (u, b_u12, b_treble) = self.compute_axis();

        // 4. Resample raw 64 bands into 32 canonical physical bands `c[0..32]`.
        let canon = resample_canonical(&mag, &u, b_u12, b_treble);

        // 5. Compute layout-invariant linear band strengths with smooth 2nd-order crossovers.
        let (bass, mid, treble, strength) = band_strengths(&canon, gate);

        // 6. Scale-invariant log compression relative to recent overall spectral strength.
        let attack = 1.0 - (-dt / 0.05).exp();
        let decay = 1.0 - (-dt / 2.0).exp();
        if self.level_ref <= 0.0 {
            self.level_ref = strength.max(1e-6);
        } else {
            let pace = if strength > self.level_ref { attack } else { decay };
            self.level_ref += (strength - self.level_ref) * pace;
            self.level_ref = self.level_ref.max(1e-6);
        }

        let inv_ref = 1.0 / self.level_ref;
        let mut log_c = [0.0_f32; CANON_BINS];
        for k in 0..CANON_BINS {
            log_c[k] = (1.0 + LOG_GAMMA * canon[k] * inv_ref).ln();
        }

        // 7. Causal SuperFlux over ~33 ms lag (1 frame at 30 Hz, 2 frames at 60 Hz).
        // Low canonical bands (0..8) are 23.4 Hz wide: use temporal max only so a loud bass note
        // cannot mask a kick in the neighbouring bin. Mid/high bands (8..32) use a 3-bin frequency
        // max-filter to suppress vibrato. Also record midrange ducking (`drop_mid`).
        let mut flux = [0.0_f32; CANON_BINS];
        let mut drop_mid_sum = 0.0_f32;
        let mut prev_low1 = 0.0_f32;
        if self.hist_len > 0 {
            let last_idx = (self.hist_head + FLUX_HIST - 1) % FLUX_HIST;
            prev_low1 = self.log_hist[last_idx][1];
            for k in 11..23 {
                drop_mid_sum += (self.log_hist[last_idx][k] - log_c[k]).max(0.0);
            }
            let mut lookback = 0.0_f32;
            let mut frames_used = 0usize;
            let mut ref_spec = [0.0_f32; CANON_BINS];
            for age in 0..self.hist_len {
                let idx = (self.hist_head + FLUX_HIST - 1 - age) % FLUX_HIST;
                let prev = &self.log_hist[idx];
                for k in 0..8 {
                    if prev[k] > ref_spec[k] {
                        ref_spec[k] = prev[k];
                    }
                }
                for k in 8..CANON_BINS {
                    let lo = prev[k - 1];
                    let hi = if k + 1 < CANON_BINS { prev[k + 1] } else { prev[k] };
                    let m = prev[k].max(lo).max(hi);
                    if m > ref_spec[k] {
                        ref_spec[k] = m;
                    }
                }
                lookback += self.dt_hist[idx];
                frames_used += 1;
                if lookback >= 0.030 || frames_used >= 2 {
                    break;
                }
            }
            for k in 0..CANON_BINS {
                flux[k] = (log_c[k] - ref_spec[k]).max(0.0);
            }
        } else {
            // Very first frame after silence: full onset jump from 0.
            flux = log_c;
        }
        let drop_mid = drop_mid_sum / 12.0;

        // Push current compressed spectrum into history ring buffer.
        self.log_hist[self.hist_head] = log_c;
        self.dt_hist[self.hist_head] = dt;
        self.hist_head = (self.hist_head + 1) % FLUX_HIST;
        if self.hist_len < FLUX_HIST {
            self.hist_len += 1;
        }

        // 8. Kick onset detection function anchored on contiguous upper-bass pitch-sweep pairs:
        //    At onset (0..40 ms), kick drums sweep continuously through ~70..188 Hz (canonical
        //    bands 2..8), lifting adjacent bins together. Harmonic bass notes, beating sub-tones,
        //    and cello vibrato peak at 47..70 Hz or leave spectral valleys between harmonics.
        let p2 = (flux[2] * flux[3]).sqrt(); // 70 & 94 Hz (deep / slowed kicks)
        let p3 = (flux[3] * flux[4]).sqrt(); // 94 & 117 Hz
        let p4 = (flux[4] * flux[5]).sqrt(); // 117 & 141 Hz (universal kick punch)
        let p5 = (flux[5] * flux[6]).sqrt(); // 141 & 164 Hz
        let p6 = (flux[6] * flux[7]).sqrt(); // 164 & 188 Hz (upper punch / real kicks)

        // Lower-mid "kick scoop" band (~280..1100 Hz, canonical 11..18): kicks have a natural
        // spectral dip here, whereas voices, bass-guitar harmonics, distorted guitars, and snares
        // jump strongly in this band.
        let mut scoop_sum = 0.0_f32;
        for k in 11..18 {
            scoop_sum += flux[k];
        }
        let scoop_flux = scoop_sum / 7.0;

        let snare_flux = (flux[8] + flux[9] + flux[10]) / 3.0;
        let mut hi_sum = 0.0_f32;
        for k in 24..32 {
            hi_sum += flux[k];
        }
        let hi_flux = hi_sum / 8.0;

        // Snares peak at 170..260 Hz + treble wire noise (~2.6..16 kHz), overlapping p6 (164..188 Hz)
        // across playback speeds. Suppress p6 whenever treble wire burst or snare body is strong;
        // real upper-punch kicks have low treble flux and low snare-body-to-164Hz ratio.
        let p6_hi_gate = 1.0 / (1.0 + 55.0 * (hi_flux - 0.015).max(0.0));
        let p6_sn_gate = 1.0 / (1.0 + 4.5 * (snare_flux / (flux[6] + 0.05) - 0.65).max(0.0));
        let p6_eff = p6 * p6_hi_gate * p6_sn_gate;

        // Keep p2 moderate (0.45 in mean, 0.55 in max) so slowed kicks (SPEED=0.92) stay strong
        // without admitting 55..80 Hz bass-line fundamentals.
        let lower_punch = (0.55 * p2).max(p3).max(p4).max(p5);
        let sweep_mean = (0.40 * p2 + 0.70 * p3 + 0.95 * p4 + 0.95 * p5 + 0.65 * p6_eff) / 3.65;
        let sweep_max = lower_punch.max(0.90 * p6_eff);
        // Pure sub-bass start from silence (handles synthetic single-bin low kicks without firing
        // on ongoing bass lines or beating tones).
        let sub_start = if prev_low1 < 0.08 && flux[1] > 0.65 { 0.45 * flux[1] } else { 0.0 };
        let sweep = (0.45 * sweep_mean + 0.55 * sweep_max).max(sub_start);

        let e_sub47 = canon[1] * inv_ref;

        // Kick-scoop balance gate: suppresses voice syllables, snare rolls, and bright bass/guitar
        // chords whose 280..1100 Hz harmonic flux is high relative to kick sweep, while leaving
        // real kicks (scoop_ratio 0.02..0.11) untouched.
        let scoop_ratio = scoop_flux / (sweep + 0.04);
        let mid_gate = 1.0 / (1.0 + 20.0 * (scoop_ratio - 0.125).max(0.0));

        // Voice-tilt penalty: human speech lacks 47 Hz sub-bass while carrying strong 210..1100 Hz
        // harmonics and no midrange ducking.
        let harm_flux = 0.35 * snare_flux + 0.65 * scoop_flux;
        let harm_ratio = harm_flux / (sweep + 0.03);
        let voice_gate = if e_sub47 < 0.070 && drop_mid < 0.025 && harm_ratio > 0.125 {
            let sub_factor = (e_sub47 / 0.070).clamp(0.0, 1.0);
            let harm_pen = 1.0 / (1.0 + 34.0 * (harm_ratio - 0.125));
            (0.02 + 0.98 * sub_factor * sub_factor) * harm_pen
        } else {
            1.0
        };

        // Speed-invariant snare rejection: pure snares combine treble wire noise (hi_flux > 0.014)
        // with upper snare body (164..258 Hz) exceeding core kick punch (117..141 Hz).
        let core_kick = flux[4].max(flux[5]);
        let snare_body = 0.35 * flux[6] + flux[7] + snare_flux;
        let sn_over_kick = snare_body / (core_kick + 0.04);
        let snare_gate = if hi_flux > 0.014 && sn_over_kick > 1.35 {
            let hi_scale = ((hi_flux - 0.014) / 0.014).clamp(0.3, 3.0);
            1.0 / (1.0 + 6.5 * (sn_over_kick - 1.35) * hi_scale)
        } else if snare_flux > 0.08 && core_kick < 0.06 && hi_flux > 0.010 {
            0.20
        } else {
            1.0
        };

        // Mild confirmation from bus-limiter midrange ducking (occurs on kicks, never on hats/voices).
        let duck_confirm = 1.0 + 2.8 * drop_mid.min(0.14);

        let odf = sweep * mid_gate * voice_gate * snare_gate * duck_confirm;

        // 9. Reconstruct kicks straddling two consecutive Hann windows (split ~50/50 across frames):
        //    Only combine when BOTH frames carry real kick-gated onset, the previous frame did not
        //    already trigger, and the current frame is not decaying (odf >= 0.85 * prev_odf).
        self.since_trig = (self.since_trig + dt).min(10.0);
        let can_combine =
            self.since_trig >= COOLDOWN_S + dt && odf > 0.08 && self.prev_odf > 0.08 && odf >= 0.85 * self.prev_odf;
        let eff_odf = if can_combine { odf + 0.65 * self.prev_odf } else { odf };

        // 10. Causal adaptive thresholding: local median + spread + slow-decaying kick peak scale
        //     (10 s time constant stays steady across 1..4 s half-note gaps & breakdowns, with
        //     zero trigger feedback loop) + scale-invariant noise floor.
        let (med, mean) = if self.odf_len > 0 { median_and_mean(&self.odf_hist, self.odf_len) } else { (0.0, 0.0) };

        let peak_decay = (-dt / 10.0).exp();
        if self.odf_peak <= 0.0 {
            self.odf_peak = eff_odf.max(0.25);
        } else {
            let capped = eff_odf.min(self.odf_peak * 1.25 + 0.07);
            self.odf_peak = (self.odf_peak * peak_decay).max(capped).max(0.25);
        }
        let odf_ref = self.odf_peak;

        let local_thresh = med + 0.095 + 0.82 * (mean - med).max(0.0);
        let peak_thresh = 0.61 * odf_ref;
        let base_thresh = local_thresh.max(peak_thresh).max(0.228);

        // 11. Weak causal tempo/groove expectation: only settles close calls (-25%..+35%)
        //     when recent kicks exhibit clear periodicity. Strong off-grid kicks always fire;
        //     drumless audio has tempo_conf == 0 and is never modulated.
        let echo = self.tempo_echo();
        let tempo_mod = if self.tempo_conf > 0.05 {
            if echo > 0.45 {
                1.0 - 0.25 * self.tempo_conf * ((echo - 0.45) / 0.55).clamp(0.0, 1.0)
            } else {
                1.0 + 0.35 * self.tempo_conf * ((0.35 - echo) / 0.35).clamp(0.0, 1.0)
            }
        } else {
            1.0
        };
        let thresh = base_thresh * tempo_mod;

        let mut beat = 0.0_f32;
        let ready = self.since_trig >= COOLDOWN_S || (self.since_trig >= 0.080 && odf > self.last_trig_odf * 1.50);
        let rising = odf > self.prev_odf || can_combine;
        if ready && eff_odf > thresh && rising {
            let excess = (eff_odf - thresh) / (odf_ref - thresh * 0.5).max(0.12);
            beat = (0.45 + 0.55 * excess).clamp(0.0, 1.0) * gate;
            self.since_trig = 0.0;
            self.last_trig_odf = eff_odf;
        }

        // Feed normalized, saturated candidate kick pulses into the tempo buffer so quieter
        // straddled kicks still anchor the groove while weak offbeat clutter stays zero.
        let pulse = ((eff_odf - base_thresh * 0.74) / (0.28 * odf_ref).max(0.08)).clamp(0.0, 1.0);
        self.push_tempo(pulse, dt);
        self.odf_hist[self.odf_head] = odf;
        self.odf_head = (self.odf_head + 1) % ODF_HIST;
        if self.odf_len < ODF_HIST {
            self.odf_len += 1;
        }
        self.prev_odf = odf;

        Reading { bass, mid, treble, strength, beat }
    }

    fn clear_transients(&mut self) {
        self.level_ref = 0.0;
        self.log_hist = [[0.0; CANON_BINS]; FLUX_HIST];
        self.hist_head = 0;
        self.hist_len = 0;
        self.odf_hist = [0.0; ODF_HIST];
        self.odf_head = 0;
        self.odf_len = 0;
        self.odf_peak = 0.0;
        self.prev_odf = 0.0;
        self.last_trig_odf = 0.0;
        self.since_trig = 1.0;
        self.tempo_buf = [0.0; TEMPO_HIST];
        self.tempo_head = 0;
        self.tempo_len = 0;
        self.tempo_acc = 0.0;
        self.tempo_pending = 0.0;
        self.tempo_period = 15.0;
        self.tempo_conf = 0.0;
        self.tempo_tick = 0;
    }

    /// Reads the causal periodic echo 1, 2, and 3 periods ago using the sub-frame refined period
    /// (prevents drift on non-integer BPMs like 124/134 BPM and arbitrary playback speeds).
    fn tempo_echo(&self) -> f32 {
        let l1 = self.tempo_period.round() as usize;
        if self.tempo_conf <= 0.05 || l1 < LAG_MIN || self.tempo_len <= l1 + 2 {
            return 0.5;
        }
        let sample = |ago: usize| -> f32 {
            if ago == 0 || ago > self.tempo_len {
                return 0.0;
            }
            self.tempo_buf[(self.tempo_head + TEMPO_HIST - ago) & TEMPO_MASK]
        };
        let around = |center: usize| -> f32 {
            let c = sample(center);
            let lo = if center > 1 { 0.70 * sample(center - 1) } else { 0.0 };
            let hi = 0.70 * sample(center + 1);
            c.max(lo).max(hi)
        };
        let e1 = around(l1);
        let l2 = (2.0 * self.tempo_period).round() as usize;
        let e2 = if l2 + 1 < self.tempo_len && l2 + 1 < TEMPO_HIST { 0.90 * around(l2) } else { 0.0 };
        let l3 = (3.0 * self.tempo_period).round() as usize;
        let e3 = if l3 + 1 < self.tempo_len && l3 + 1 < TEMPO_HIST { 0.75 * around(l3) } else { 0.0 };
        e1.max(e2).max(e3).clamp(0.0, 1.0)
    }

    /// Resamples ODF prominence onto a 30 Hz ring buffer and updates causal autocorrelation lag
    /// every 4 ticks (~7.5 Hz) over a contiguous stack slice for fast auto-vectorization.
    fn push_tempo(&mut self, pulse: f32, dt: f32) {
        self.tempo_pending = self.tempo_pending.max(pulse);
        self.tempo_acc += dt;
        if self.tempo_acc < TEMPO_STEP * 0.5 {
            return;
        }
        let mut ticks = 0usize;
        while self.tempo_acc >= TEMPO_STEP * 0.5 && ticks < 4 {
            let val = if ticks == 0 { self.tempo_pending } else { 0.0 };
            self.tempo_buf[self.tempo_head] = val;
            self.tempo_head = (self.tempo_head + 1) & TEMPO_MASK;
            if self.tempo_len < TEMPO_HIST {
                self.tempo_len += 1;
            }
            self.tempo_acc -= TEMPO_STEP;
            self.tempo_tick = self.tempo_tick.wrapping_add(1);
            ticks += 1;
        }
        self.tempo_pending = 0.0;
        if self.tempo_acc < 0.0 {
            self.tempo_acc = 0.0;
        }

        // Need at least ~1.8 s of history before estimating periodicity.
        if self.tempo_len < 54 {
            self.tempo_conf = 0.0;
            return;
        }
        // Re-estimate dominant lag every 4 ticks (~133 ms) to keep CPU cost negligible.
        if !self.tempo_tick.is_multiple_of(4) {
            return;
        }

        // Linearize the most recent <= 192 samples (newest at index 0) for SIMD-friendly dot products.
        let n_copy = self.tempo_len.min(192);
        let mut lin = [0.0_f32; 192];
        for i in 0..n_copy {
            lin[i] = self.tempo_buf[(self.tempo_head + TEMPO_HIST - 1 - i) & TEMPO_MASK];
        }

        let win = (n_copy - LAG_MIN).min(96);
        let mut energy = 0.0_f32;
        for &v in &lin[..win] {
            energy += v * v;
        }
        // Saturated pulses have height ~1 per kick; require at least ~2 kicks of energy.
        if energy < 1.2 {
            self.tempo_conf = 0.0;
            return;
        }

        let max_lag = (n_copy - 18).min(LAG_MAX);
        if max_lag <= LAG_MIN {
            self.tempo_conf = 0.0;
            return;
        }

        let mut acfs = [0.0_f32; LAG_MAX + 1];
        let mut best_lag = LAG_MIN;
        let mut best_score = 0.0_f32;
        let mut best_raw = 0.0_f32;
        let mut sum_acf = 0.0_f32;
        let mut n_lags = 0usize;

        for lag in LAG_MIN..=max_lag {
            let span = (n_copy - lag).min(90);
            let a = &lin[..span];
            let b = &lin[lag..lag + span];
            let mut dot = 0.0_f32;
            for i in 0..span {
                dot += a[i] * b[i];
            }
            let acf = dot / energy;
            acfs[lag] = acf;
            sum_acf += acf;
            n_lags += 1;
            // Gentle preference for the fundamental (shorter) period over 2x/4x multiples.
            let pref = 1.0 - 0.14 * ((lag - LAG_MIN) as f32 / (LAG_MAX - LAG_MIN) as f32);
            let score = acf * pref;
            if score > best_score {
                best_score = score;
                best_raw = acf;
                best_lag = lag;
            }
        }

        // Parabolic sub-frame refinement around `best_lag` so 2x/3x echoes do not drift.
        let refined = if best_lag > LAG_MIN && best_lag < max_lag {
            let y0 = acfs[best_lag - 1];
            let y1 = acfs[best_lag];
            let y2 = acfs[best_lag + 1];
            let denom = y0 - 2.0 * y1 + y2;
            let shift = if denom < -1e-5 { (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5) } else { 0.0 };
            best_lag as f32 + shift
        } else {
            best_lag as f32
        };

        let mean_acf = sum_acf / n_lags.max(1) as f32;
        let prominence = ((best_raw / (mean_acf + 0.02)) - 1.55).clamp(0.0, 2.4) / 2.4;
        let target_conf = (prominence * (best_raw / 0.22).min(1.0)).clamp(0.0, 1.0);
        self.tempo_period = refined;
        self.tempo_conf += (target_conf - self.tempo_conf) * 0.45;
    }

    fn update_layout(&mut self, mag: &[f32; RAW_BINS], peak_bin: f32) {
        let floor = (peak_bin * 1e-4).max(1e-7);
        for b in 1..RAW_BINS {
            let a = mag[b - 1];
            let c = mag[b];
            if a.max(c) > floor {
                let rel = (c - a).abs() / (a + c + 1e-12);
                let curv = if b + 1 < RAW_BINS {
                    let mid = 0.5 * (a + mag[b + 1]);
                    (c - mid).abs() / (c + mid + 1e-12)
                } else {
                    rel
                };
                let obs = self.adj_obs[b];
                // Fast convergence in the first few active frames, then slow drift.
                let alpha = if (rel < 1e-5 || curv < 1e-4) && obs < 8 {
                    0.55
                } else if obs < 8 {
                    0.35
                } else {
                    0.04
                };
                self.adj_diff[b] += (rel - self.adj_diff[b]) * alpha;
                self.adj_curv[b] += (curv - self.adj_curv[b]) * alpha;
                self.adj_obs[b] = obs.saturating_add(1);
            }
        }
    }

    /// Computes cumulative independent bin coordinate `u[0..64]`, the band index where `u == 12`,
    /// and the estimated treble crossover (~2600 Hz).
    fn compute_axis(&self) -> ([f32; RAW_BINS], f32, f32) {
        // Check whether upper-mid bands actually have bin-to-bin curvature (real/textured audio)
        // vs a smooth synthetic curve (like 1/(1 + 0.1*i) where 2nd difference is tiny everywhere).
        let mut curv_vals = [0.0_f32; 24];
        let mut cn = 0usize;
        for b in 28..52 {
            if self.adj_obs[b] > 0 {
                curv_vals[cn] = self.adj_curv[b];
                cn += 1;
            }
        }
        let use_curv = cn >= 4 && median_and_mean(&curv_vals, cn).0 > 0.03;

        // Combine 1st-difference and (when textured) 2nd-difference curvature so both exact
        // duplicates and linearly interpolated low bands collapse onto their true FFT bin count.
        // A factor of 3.0 leaves step plateaus (where curv ~ 0.5 * diff) untouched while zeroing
        // linearly interpolated interior points (where curv ~ 0).
        let eff = |b: usize| {
            if use_curv { self.adj_diff[b].min(3.0 * self.adj_curv[b]) } else { self.adj_diff[b] }
        };

        // Estimate typical adjacent independence from the upper-mid range.
        let mut ref_vals = [0.0_f32; 24];
        let mut n = 0usize;
        for b in 28..52 {
            if self.adj_obs[b] > 0 {
                ref_vals[n] = eff(b);
                n += 1;
            }
        }
        let ref_diff = if n >= 4 {
            let (med, _) = median_and_mean(&ref_vals, n);
            med.clamp(0.08, 0.35)
        } else {
            0.22
        };

        let mut u = [0.0_f32; RAW_BINS];
        u[0] = 1.0;
        let denom = (0.70 * ref_diff).max(0.05);
        for b in 1..RAW_BINS {
            let d = eff(b);
            let step = if d < 0.015 { 0.0 } else { (d / denom).min(1.0) };
            u[b] = u[b - 1] + step;
        }

        // Locate where u crosses 8 (~188 Hz) and 12 (~281 Hz).
        let b_bass = find_crossing(&u, 8.0).clamp(5.0, 26.0);
        let b_u12 = find_crossing(&u, 12.0).clamp(b_bass + 3.0, 34.0);
        // Across log, linear-20+log, and geometric-mean layouts, ~2600 Hz lies ~59% of the way
        // from b_bass (~188 Hz) to the top band (63).
        let b_treble = (b_bass + 0.59 * (63.0 - b_bass)).clamp(b_u12 + 8.0, 52.0);
        (u, b_u12, b_treble)
    }
}

#[inline]
fn sanitize(x: f32) -> f32 {
    if x.is_finite() && x > 0.0 { x.min(MAX_BIN) } else { 0.0 }
}

/// Finds the fractional band index where monotonically non-decreasing `u` reaches `target`.
fn find_crossing(u: &[f32; RAW_BINS], target: f32) -> f32 {
    for b in 1..RAW_BINS {
        if u[b] >= target {
            let span = (u[b] - u[b - 1]).max(1e-6);
            let frac = ((target - u[b - 1]) / span).clamp(0.0, 1.0);
            return (b - 1) as f32 + frac;
        }
    }
    (RAW_BINS - 1) as f32
}

/// Resamples 64 raw bands onto 32 canonical bands:
/// - `0..12`: independent low bins (`u = 1..=12`, ~23..281 Hz)
/// - `12..24`: mid range (`b_u12..b_treble`, ~281..2600 Hz)
/// - `24..32`: treble range (`b_treble..64`, ~2600..18000 Hz)
fn resample_canonical(mag: &[f32; RAW_BINS], u: &[f32; RAW_BINS], b_u12: f32, b_treble: f32) -> [f32; CANON_BINS] {
    let mut out = [0.0_f32; CANON_BINS];

    // Low 12 canonical slots: collapse duplicates belonging to each integer independent bin.
    let mut counts = [0u32; LOW_BINS];
    for b in 0..RAW_BINS {
        let slot = (u[b] - 0.5).floor();
        if slot >= 0.0 && (slot as usize) < LOW_BINS {
            let k = slot as usize;
            out[k] += mag[b];
            counts[k] += 1;
        }
    }
    for k in 0..LOW_BINS {
        if counts[k] > 0 {
            out[k] /= counts[k] as f32;
        } else {
            // Interpolate if a slot was skipped.
            let pos = find_crossing(u, (k + 1) as f32);
            out[k] = sample_linear(mag, pos);
        }
    }

    // Mid 12 canonical slots across [b_u12, b_treble].
    let mid_span = (b_treble - b_u12).max(1.0);
    for m in 0..MID_BINS {
        let a = b_u12 + mid_span * (m as f32 / MID_BINS as f32);
        let z = b_u12 + mid_span * ((m + 1) as f32 / MID_BINS as f32);
        out[LOW_BINS + m] = range_max(mag, a, z);
    }

    // Treble 8 canonical slots across [b_treble, 64.0].
    let hi_span = (RAW_BINS as f32 - b_treble).max(1.0);
    for h in 0..TREBLE_BINS {
        let a = b_treble + hi_span * (h as f32 / TREBLE_BINS as f32);
        let z = b_treble + hi_span * ((h + 1) as f32 / TREBLE_BINS as f32);
        out[LOW_BINS + MID_BINS + h] = range_max(mag, a, z);
    }

    out
}

#[inline]
fn sample_linear(mag: &[f32; RAW_BINS], pos: f32) -> f32 {
    let p = pos.clamp(0.0, (RAW_BINS - 1) as f32);
    let i = p.floor() as usize;
    let f = p - i as f32;
    if i + 1 < RAW_BINS { mag[i] * (1.0 - f) + mag[i + 1] * f } else { mag[RAW_BINS - 1] }
}

/// Peak magnitude over the fractional bin range `[a, z)` (matches FFT bin max aggregation).
fn range_max(mag: &[f32; RAW_BINS], a: f32, z: f32) -> f32 {
    let i0 = (a.floor() as usize).min(RAW_BINS - 1);
    let i1 = (z.ceil() as usize).clamp(i0 + 1, RAW_BINS);
    let mut best = 0.0_f32;
    for b in i0..i1 {
        if mag[b] > best {
            best = mag[b];
        }
    }
    best
}

/// Computes linear `bass`, `mid`, `treble`, and `strength` from the 32 canonical bands using
/// energy-preserving 2nd-order crossover weights (matching the 180 Hz / 2600 Hz PCM crossovers).
fn band_strengths(canon: &[f32; CANON_BINS], gate: f32) -> (f32, f32, f32, f32) {
    let mut e_bass = 0.0_f32;
    let mut e_mid = 0.0_f32;
    let mut e_treble = 0.0_f32;
    for k in 0..CANON_BINS {
        let e = canon[k] * canon[k];
        // Approximate physical center frequency (Hz) of canonical slot `k`.
        let hz = if k < LOW_BINS {
            (k as f32 + 1.0) * 23.4375
        } else if k < LOW_BINS + MID_BINS {
            let t = (k - LOW_BINS) as f32 / MID_BINS as f32;
            281.25 * (2600.0_f32 / 281.25).powf(t)
        } else {
            let t = (k - LOW_BINS - MID_BINS) as f32 / TREBLE_BINS as f32;
            2600.0 * (16000.0_f32 / 2600.0).powf(t)
        };
        // 2nd-order Butterworth power splits at 180 Hz and 2600 Hz: sum of weights == 1.0.
        let r_low = hz / 180.0;
        let w_bass = 1.0 / (1.0 + r_low * r_low * r_low * r_low);
        let r_hi = 2600.0 / hz;
        let w_treble = (1.0 - w_bass) / (1.0 + r_hi * r_hi * r_hi * r_hi);
        let w_mid = (1.0 - w_bass - w_treble).max(0.0);
        e_bass += w_bass * e;
        e_mid += w_mid * e;
        e_treble += w_treble * e;
    }
    let bass = e_bass.sqrt() * gate;
    let mid = e_mid.sqrt() * gate;
    let treble = e_treble.sqrt() * gate;
    let strength = (e_bass + e_mid + e_treble).sqrt() * gate;
    (bass, mid, treble, strength)
}

/// Exact median and mean of the first `len` elements of `buf` (no heap allocation).
fn median_and_mean(buf: &[f32], len: usize) -> (f32, f32) {
    debug_assert!(len > 0 && len <= ODF_HIST);
    let mut tmp = [0.0_f32; ODF_HIST];
    let mut sum = 0.0_f32;
    for i in 0..len {
        let v = buf[i];
        tmp[i] = v;
        sum += v;
    }
    // Insertion sort on <= 25 floats is tiny and branch-predictable.
    for i in 1..len {
        let key = tmp[i];
        let mut j = i;
        while j > 0 && tmp[j - 1] > key {
            tmp[j] = tmp[j - 1];
            j -= 1;
        }
        tmp[j] = key;
    }
    let med = if len % 2 == 1 { tmp[len / 2] } else { 0.5 * (tmp[len / 2 - 1] + tmp[len / 2]) };
    (med, sum / len as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthesizes a 128-bin spectrum for a single frame from an underlying 2048-pt FFT spectrum
    /// (48 kHz -> 23.4375 Hz per bin) under four distinct frequency layouts:
    /// 0: log 20 Hz..16 kHz (repeated low bins)
    /// 1: 20 linear 23.4 Hz bins then log to 20 kHz (EVEN)
    /// 2: geometric mean of layouts 0 and 1 (MID)
    /// 3: linearly interpolated log 20 Hz..16 kHz (no exact duplicate bins)
    fn map_layout(fft_mag: &[f32; 860], layout: usize) -> [f32; 128] {
        const N: f32 = 2048.0;
        const RATE: f32 = 48_000.0;
        let f_even = |b: f32| {
            if b < 20.0 { b + 1.0 } else { 21.0 * (853.0_f32 / 21.0).powf((b - 20.0) / 44.0) }
        };
        let f_log = |b: f32| 20.0 * 800.0_f32.powf(b / 64.0) * N / RATE;
        let mut out = [0.0_f32; 128];
        for b in 0..64 {
            let v = if layout == 3 {
                // Smoothly interpolated log layout (tests resilience without exact duplicates).
                let pos = f_log(b as f32).clamp(1.0, 858.0);
                let i = pos.floor() as usize;
                let frac = pos - i as f32;
                fft_mag[i] * (1.0 - frac) + fft_mag[i + 1] * frac
            } else {
                let f = |x: f32| match layout {
                    0 => f_log(x),
                    1 => f_even(x),
                    _ => (f_even(x) * f_log(x)).sqrt(),
                };
                let (a, z) = (f(b as f32), f(b as f32 + 1.0));
                let i = (a.round() as usize).clamp(1, 858);
                let j = (z.round() as usize).max(i + 1).min(859);
                let mut best = 0.0_f32;
                for &m in &fft_mag[i..j] {
                    if m > best {
                        best = m;
                    }
                }
                best
            };
            out[b] = v;
            out[64 + b] = v;
        }
        out
    }

    #[test]
    fn silence_and_low_noise_return_exact_zero() {
        let mut bands = Bands::new();
        for _ in 0..60 {
            assert_eq!(bands.hear(&[0.0; 128], 1.0 / 30.0), Reading::default());
        }
        for _ in 0..60 {
            assert_eq!(bands.hear(&[0.0001; 128], 1.0 / 30.0), Reading::default());
        }
    }

    #[test]
    fn malformed_inputs_never_panic_or_poison() {
        let mut bands = Bands::new();
        let weird_vals = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -1.0, 0.0];
        let weird_dt = [0.0, -0.03, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-9, 100.0];

        assert_eq!(bands.hear(&[], 0.033), Reading::default());
        assert_eq!(bands.hear(&[1.0; 64], 0.033), Reading::default());
        assert_eq!(bands.hear(&[1.0; 129], 0.033), Reading::default());

        for &v in &weird_vals {
            for &dt in &weird_dt {
                let r = bands.hear(&[v; 128], dt);
                for x in [r.bass, r.mid, r.treble, r.strength, r.beat] {
                    assert!(x.is_finite() && x >= 0.0, "v={v} dt={dt} -> {r:?}");
                }
                assert!(r.beat <= 1.0, "v={v} dt={dt} -> {r:?}");
            }
        }

        // After a silence gap, a clean bass hit still produces finite positive energy and a beat.
        for _ in 0..15 {
            assert_eq!(bands.hear(&[0.0; 128], 1.0 / 30.0), Reading::default());
        }
        let mut bins = [0.0_f32; 128];
        for b in 2..=6 {
            bins[b] = 0.8;
            bins[64 + b] = 0.8;
        }
        let r = bands.hear(&bins, 1.0 / 30.0);
        assert!(r.bass > 0.5 && r.strength > 0.5 && r.beat > 0.4, "{r:?}");
    }

    #[test]
    fn detects_a_simple_kick_and_comparable_levels_in_every_layout() {
        // Warm up layout inference with a gentle broadband floor, then strike a kick sweeping
        // 160 -> 55 Hz (FFT bins 2..7) once every 0.5 s (120 BPM).
        let mut strengths = [0.0_f32; 4];
        for layout in 0..4 {
            let mut bands = Bands::new();
            let mut hits = 0usize;
            for frame in 0..90 {
                let mut fft = [0.0_f32; 860];
                // Subtle textured background so layout differences are visible across bins.
                for k in 1..859 {
                    let wobble = 0.7 + 0.3 * ((frame * 7 + k * 13) % 11) as f32 / 10.0;
                    fft[k] = 0.02 * wobble / (1.0 + k as f32 * 0.04);
                }
                // Kick onset at frames 30, 45, 60, 75 (120 BPM at 30 Hz).
                let phase = frame % 15;
                if frame >= 30 && phase == 0 {
                    for k in 2..=7 {
                        fft[k] += 0.75;
                    }
                } else if frame >= 30 && phase == 1 {
                    fft[2] += 0.45;
                    fft[3] += 0.35;
                }
                let bins = map_layout(&fft, layout);
                let r = bands.hear(&bins, 1.0 / 30.0);
                if frame >= 30 {
                    if phase == 0 {
                        assert!(r.beat > 0.3, "layout {layout} frame {frame} missed kick: {r:?}");
                        hits += 1;
                        strengths[layout] = r.bass;
                    } else if phase >= 2 {
                        assert_eq!(r.beat, 0.0, "layout {layout} frame {frame} false beat: {r:?}");
                    }
                }
            }
            assert_eq!(hits, 4, "layout {layout}: {hits}");
        }
        // Bass strength on the same kick must be comparable across all four layouts.
        let min_s = strengths.iter().copied().fold(f32::MAX, f32::min);
        let max_s = strengths.iter().copied().fold(0.0_f32, f32::max);
        assert!(max_s / min_s < 1.35, "layout strengths diverged: {strengths:?}");
    }

    #[test]
    fn scale_invariance_across_volume_settings() {
        let run = |scale: f32| {
            let mut bands = Bands::new();
            let mut last = Reading::default();
            for frame in 0..46 {
                let mut fft = [0.0_f32; 860];
                for k in 1..859 {
                    fft[k] = scale * 0.08 / (1.0 + k as f32 * 0.05);
                }
                if frame == 30 || frame == 45 {
                    for k in 2..=6 {
                        fft[k] += scale * 0.7;
                    }
                }
                last = bands.hear(&map_layout(&fft, 0), 1.0 / 30.0);
            }
            last
        };
        let loud = run(1.0);
        let quiet = run(0.01778); // -35 dB
        let boosted = run(4.0); // +12 dB
        assert!(loud.beat > 0.4 && quiet.beat > 0.4 && boosted.beat > 0.4);
        assert!((loud.beat - quiet.beat).abs() < 0.02, "{loud:?} vs {quiet:?}");
        assert!((loud.beat - boosted.beat).abs() < 0.02, "{loud:?} vs {boosted:?}");
        assert!((quiet.strength / loud.strength - 0.01778).abs() < 0.001);
        assert!((boosted.strength / loud.strength - 4.0).abs() < 0.02);
    }
}
