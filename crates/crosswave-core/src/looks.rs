//! Looks for the visualizer: everything that an act of the director decides at once.

use crate::settings::Settings;

/// How many strengths a look has: afterglow, light pulse and shimmer, then spawning, size, spread, speed, dance and bursts of
/// the sparkles, and smoothness.
pub(crate) const STRENGTHS: usize = 10;

// Indices of the settings' options.
pub(crate) const WAVE: usize = 0;
pub(crate) const WAVEFORM: usize = 1;
pub(crate) const SPECTRUM: usize = 2;
pub(crate) const VOICES: usize = 3;

pub(crate) const AURORA: usize = 1;
pub(crate) const RISING: usize = 2;
pub(crate) const BLOOM: usize = 3;
pub(crate) const WINGS: usize = 4;
pub(crate) const SPIN: usize = 5;

pub(crate) const BACKGROUND: usize = 0;
pub(crate) const DRIFT: usize = 1;
pub(crate) const EMBERS: usize = 2;
pub(crate) const ICE: usize = 3;
pub(crate) const VIOLET: usize = 4;
pub(crate) const RAINBOW: usize = 5;

pub(crate) const ALL: usize = 0;
pub(crate) const BASS: usize = 1;
pub(crate) const MIDDLE: usize = 2;
pub(crate) const HIGH: usize = 3;
pub(crate) const AUTO: usize = 4;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    /// The shape of the wave, the movement of its light, and the colours of that.
    pub form: usize,
    pub flow: usize,
    pub colors: usize,
    /// What the wave and the sparkles listen to.
    pub hears: [usize; 2],
    pub wave: f32,
    pub ribbons: f32,
    pub strengths: [f32; STRENGTHS],
}

pub(crate) const fn look(
    [form, flow, colors]: [usize; 3],
    hears: [usize; 2],
    [wave, ribbons]: [f32; 2],
    strengths: [f32; STRENGTHS],
) -> Look {
    Look { form, flow, colors, hears, wave, ribbons, strengths }
}

/// How many amounts move gradually from one preset to the next.
pub(crate) const GRADUAL: usize = 7;

/// The amounts that a preset decides and an act leaves to the user.
pub(crate) fn gradual(settings: &mut Settings) -> [&mut f32; GRADUAL] {
    [
        &mut settings.music_strength,
        &mut settings.music_dynamics,
        &mut settings.music_ripples,
        &mut settings.music_riffs,
        &mut settings.music_spin,
        &mut settings.music_colors,
        &mut settings.music_darkness,
    ]
}

/// What an act decides: how far the wave moves, and then the strengths in their order.
pub(crate) fn amounts(settings: &mut Settings) -> [&mut f32; 1 + STRENGTHS] {
    [
        &mut settings.music_wave,
        &mut settings.music_afterglow,
        &mut settings.music_light,
        &mut settings.music_shimmer,
        &mut settings.music_births,
        &mut settings.music_sizes,
        &mut settings.music_spread,
        &mut settings.music_speed,
        &mut settings.music_dance,
        &mut settings.music_sparkles,
        &mut settings.music_smoothness,
    ]
}

impl Look {
    /// Replaces everything that the look decides.
    pub fn apply(&self, settings: &mut Settings) {
        settings.music_form = self.form;
        settings.music_flow = self.flow;
        settings.music_afterglow_colors = self.colors;
        [settings.music_wave_range, settings.music_sparkle_range] = self.hears;
        // A look for the bass alone keeps its light on the bass as well.
        settings.music_color_range = if self.hears == [BASS; 2] { BASS } else { ALL };
        (settings.music_ribbons, settings.music_ribbon_form) = (self.ribbons, 0);
        let [wave, strengths @ ..] = amounts(settings);
        *wave = self.wave;
        for (setting, strength) in strengths.into_iter().zip(self.strengths) {
            *setting = strength;
        }
    }
}
