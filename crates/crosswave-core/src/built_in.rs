//! The presets that come with Crosswave.

use crate::looks::*;
use crate::settings::{MUSIC_MANUAL, Settings};

// Indices of the settings' options.
const RIGHT: usize = 0;
const OUT: usize = 2;

const CHANGES: usize = 0;
const CLOUDS: usize = 1;
const SWIRL: usize = 2;
const ROUNDS: usize = 3;
const BANDS: usize = 4;

const WAVE_LIKE: usize = 0;
const SMOOTH: usize = 1;
const SOUND: usize = 2;

/// Strength cannot go further.
pub(crate) const STRONGEST: f32 = 2.0;

macro_rules! presets {
    ($( { $( $key:ident: $value:expr ),* $(,)? } )*) => {
        /// In the order of the setting's options, from calm to wild.
        const PRESETS: &[Settings] = &[$( Settings { $( $key: $value, )* ..Settings::DEFAULT } ),*];
        #[cfg(test)]
        const KEYS: &[&[&str]] = &[$( &[$( stringify!($key) ),*] ),*];
    };
}

// Each has to name everything that it decides. So whoever adds a setting to the visualizer gives each of them a thought.
presets! {
    // Gentle pulse: the console's own wave, which breathes with the music.
    {
        music_strength: 1.0, music_dynamics: 1.2, music_settle: 2.5,
        music_form: WAVE, music_wave: 0.9, music_wave_range: ALL, music_smoothness: 0.7,
        music_ripples: 0.7, music_ripple_way: RIGHT, music_riffs: 0.7, music_spin: 1.0,
        music_ribbons: 0.0, music_ribbon_form: SMOOTH,
        music_flow: AURORA, music_afterglow: 0.0, music_afterglow_colors: BACKGROUND, music_shimmer: 0.3,
        music_light: 0.8, music_color_range: ALL, music_colors: 0.9, music_color_shape: CLOUDS, music_darkness: 0.7,
        music_sparkles: 0.6, music_sparkle_range: ALL, music_births: 0.3,
        music_sizes: 0.4, music_spread: 0.3, music_speed: 0.3, music_dance: 0.0,
    }
    // Silk: three calm threads, and colours like mother-of-pearl over their folds.
    {
        music_strength: 1.0, music_dynamics: 1.1, music_settle: 2.5,
        music_form: VOICES, music_wave: 0.8, music_wave_range: ALL, music_smoothness: 0.8,
        music_ripples: 0.6, music_ripple_way: RIGHT, music_riffs: 0.8, music_spin: 1.0,
        music_ribbons: 1.0, music_ribbon_form: WAVE_LIKE,
        music_flow: AURORA, music_afterglow: 0.8, music_afterglow_colors: BACKGROUND, music_shimmer: 2.0,
        music_light: 0.5, music_color_range: MIDDLE, music_colors: 1.0, music_color_shape: CLOUDS, music_darkness: 0.8,
        music_sparkles: 0.6, music_sparkle_range: AUTO, music_births: 0.4,
        music_sizes: 0.8, music_spread: 0.6, music_speed: 0.4, music_dance: 1.0,
    }
    // Northern lights: curtains of cold light that hang over the wave, in a dark sky.
    {
        music_strength: 1.0, music_dynamics: 1.1, music_settle: 3.0,
        music_form: WAVEFORM, music_wave: 0.8, music_wave_range: MIDDLE, music_smoothness: 0.7,
        music_ripples: 0.5, music_ripple_way: RIGHT, music_riffs: 1.2, music_spin: 1.0,
        music_ribbons: 3.0, music_ribbon_form: SOUND,
        music_flow: AURORA, music_afterglow: 2.0, music_afterglow_colors: ICE, music_shimmer: 0.9,
        music_light: 0.6, music_color_range: MIDDLE, music_colors: 1.0, music_color_shape: BANDS, music_darkness: 1.4,
        music_sparkles: 0.6, music_sparkle_range: HIGH, music_births: 0.5,
        music_sizes: 0.9, music_spread: 1.0, music_speed: 0.4, music_dance: 1.0,
    }
    // Stardust: the sparkles play the music in the dark, and the wave only rocks.
    {
        music_strength: 1.0, music_dynamics: 1.0, music_settle: 2.0,
        music_form: WAVE, music_wave: 0.6, music_wave_range: ALL, music_smoothness: 0.4,
        music_ripples: 0.5, music_ripple_way: OUT, music_riffs: 0.6, music_spin: 1.0,
        music_ribbons: 0.0, music_ribbon_form: SMOOTH,
        music_flow: WINGS, music_afterglow: 1.1, music_afterglow_colors: DRIFT, music_shimmer: 1.0,
        music_light: 0.6, music_color_range: HIGH, music_colors: 0.9, music_color_shape: CLOUDS, music_darkness: 1.4,
        music_sparkles: 2.0, music_sparkle_range: ALL, music_births: 3.0,
        music_sizes: 3.0, music_spread: 2.8, music_speed: 1.5, music_dance: 1.6,
    }
    // Oscilloscope: one sharp line on a dark screen, and nothing that distracts from it.
    {
        music_strength: 1.0, music_dynamics: 0.9, music_settle: 1.2,
        music_form: WAVEFORM, music_wave: 1.5, music_wave_range: ALL, music_smoothness: 0.1,
        music_ripples: 0.0, music_ripple_way: RIGHT, music_riffs: 0.5, music_spin: 1.0,
        music_ribbons: 0.0, music_ribbon_form: SOUND,
        music_flow: AURORA, music_afterglow: 0.25, music_afterglow_colors: BACKGROUND, music_shimmer: 0.0,
        music_light: 0.7, music_color_range: ALL, music_colors: 0.8, music_color_shape: ROUNDS, music_darkness: 1.5,
        music_sparkles: 0.5, music_sparkle_range: ALL, music_births: 0.2,
        music_sizes: 0.4, music_spread: 0.3, music_speed: 0.4, music_dance: 0.0,
    }
    // Skyline: the spectrum as a row of towers whose light rises from them, with the bass in the middle.
    {
        music_strength: 1.0, music_dynamics: 1.0, music_settle: 1.5,
        music_form: SPECTRUM, music_wave: 1.3, music_wave_range: ALL, music_smoothness: 0.3,
        music_ripples: 0.4, music_ripple_way: OUT, music_riffs: 1.0, music_spin: 1.0,
        music_ribbons: 0.0, music_ribbon_form: SOUND,
        music_flow: RISING, music_afterglow: 1.2, music_afterglow_colors: VIOLET, music_shimmer: 0.6,
        music_light: 0.8, music_color_range: BASS, music_colors: 1.0, music_color_shape: BANDS, music_darkness: 1.3,
        music_sparkles: 1.0, music_sparkle_range: HIGH, music_births: 1.0,
        music_sizes: 0.8, music_spread: 0.6, music_speed: 0.9, music_dance: 1.2,
    }
    // Embers: smoke and glowing sparks over a fire.
    {
        music_strength: 1.0, music_dynamics: 1.1, music_settle: 2.5,
        music_form: WAVEFORM, music_wave: 1.0, music_wave_range: BASS, music_smoothness: 0.45,
        music_ripples: 0.9, music_ripple_way: RIGHT, music_riffs: 1.2, music_spin: 1.0,
        music_ribbons: 1.0, music_ribbon_form: SOUND,
        music_flow: RISING, music_afterglow: 1.7, music_afterglow_colors: EMBERS, music_shimmer: 0.3,
        music_light: 1.0, music_color_range: BASS, music_colors: 1.0, music_color_shape: ROUNDS, music_darkness: 1.4,
        music_sparkles: 1.5, music_sparkle_range: HIGH, music_births: 2.4,
        music_sizes: 0.9, music_spread: 1.6, music_speed: 1.3, music_dance: 0.5,
    }
    // Choir: bass, voices and high notes, each with a ribbon and wings of light. The melody leads.
    {
        music_strength: 1.0, music_dynamics: 1.1, music_settle: 2.5,
        music_form: VOICES, music_wave: 1.3, music_wave_range: ALL, music_smoothness: 0.5,
        music_ripples: 0.5, music_ripple_way: OUT, music_riffs: 1.5, music_spin: 1.0,
        music_ribbons: 2.0, music_ribbon_form: SOUND,
        music_flow: WINGS, music_afterglow: 1.3, music_afterglow_colors: DRIFT, music_shimmer: 0.9,
        music_light: 0.8, music_color_range: MIDDLE, music_colors: 1.0, music_color_shape: CLOUDS, music_darkness: 0.8,
        music_sparkles: 0.9, music_sparkle_range: MIDDLE, music_births: 0.9,
        music_sizes: 1.0, music_spread: 0.9, music_speed: 0.7, music_dance: 1.3,
    }
    // Echoes: each beat throws off another ribbon and runs outwards through wave and colours.
    {
        music_strength: 1.0, music_dynamics: 1.0, music_settle: 2.0,
        music_form: WAVEFORM, music_wave: 1.1, music_wave_range: ALL, music_smoothness: 0.5,
        music_ripples: 1.6, music_ripple_way: OUT, music_riffs: 1.0, music_spin: 1.0,
        music_ribbons: 4.0, music_ribbon_form: SOUND,
        music_flow: BLOOM, music_afterglow: 1.5, music_afterglow_colors: ICE, music_shimmer: 1.2,
        music_light: 0.9, music_color_range: BASS, music_colors: 1.1, music_color_shape: ROUNDS, music_darkness: 1.1,
        music_sparkles: 0.9, music_sparkle_range: BASS, music_births: 1.0,
        music_sizes: 1.2, music_spread: 1.1, music_speed: 0.8, music_dance: 0.8,
    }
    // Carousel: the whole ribbon turns and paints circles, and the colours turn with it.
    {
        music_strength: 1.0, music_dynamics: 1.0, music_settle: 2.0,
        music_form: WAVEFORM, music_wave: 1.0, music_wave_range: ALL, music_smoothness: 0.4,
        music_ripples: 1.0, music_ripple_way: RIGHT, music_riffs: 1.0, music_spin: 1.25,
        music_ribbons: 3.0, music_ribbon_form: SOUND,
        music_flow: SPIN, music_afterglow: 1.4, music_afterglow_colors: DRIFT, music_shimmer: 1.0,
        music_light: 1.0, music_color_range: AUTO, music_colors: 1.1, music_color_shape: SWIRL, music_darkness: 1.0,
        music_sparkles: 1.1, music_sparkle_range: BASS, music_births: 1.6,
        music_sizes: 1.1, music_spread: 1.5, music_speed: 1.3, music_dance: 0.7,
    }
    // Subwoofer: only the bass counts, and it hits hard.
    {
        music_strength: 1.0, music_dynamics: 0.9, music_settle: 1.5,
        music_form: WAVEFORM, music_wave: 1.9, music_wave_range: BASS, music_smoothness: 0.25,
        music_ripples: 2.0, music_ripple_way: OUT, music_riffs: 0.0, music_spin: 1.0,
        music_ribbons: 1.0, music_ribbon_form: SOUND,
        music_flow: BLOOM, music_afterglow: 1.6, music_afterglow_colors: BACKGROUND, music_shimmer: 0.0,
        music_light: 2.0, music_color_range: BASS, music_colors: 1.0, music_color_shape: ROUNDS, music_darkness: 1.3,
        music_sparkles: 1.6, music_sparkle_range: BASS, music_births: 2.0,
        music_sizes: 2.0, music_spread: 2.6, music_speed: 1.6, music_dance: 0.4,
    }
    // Ultraviolet: the console's own wave, as strong as it gets but smooth, in clouds of violet light.
    {
        music_strength: 2.0, music_dynamics: 1.55, music_settle: 1.2,
        music_form: WAVE, music_wave: 2.0, music_wave_range: ALL, music_smoothness: 1.0,
        music_ripples: 1.6, music_ripple_way: OUT, music_riffs: 1.0, music_spin: 1.0,
        music_ribbons: 0.0, music_ribbon_form: SOUND,
        music_flow: AURORA, music_afterglow: 2.0, music_afterglow_colors: VIOLET, music_shimmer: 1.15,
        music_light: 2.0, music_color_range: ALL, music_colors: 1.0, music_color_shape: CHANGES, music_darkness: 1.0,
        music_sparkles: 2.0, music_sparkle_range: BASS, music_births: 0.05,
        music_sizes: 3.0, music_spread: 3.0, music_speed: 2.05, music_dance: 0.1,
    }
    // Supernova: everything at once.
    {
        music_strength: 1.25, music_dynamics: 0.9, music_settle: 1.5,
        music_form: SPECTRUM, music_wave: 1.5, music_wave_range: ALL, music_smoothness: 0.25,
        music_ripples: 1.5, music_ripple_way: OUT, music_riffs: 1.5, music_spin: 1.0,
        music_ribbons: 4.0, music_ribbon_form: SOUND,
        music_flow: BLOOM, music_afterglow: 1.6, music_afterglow_colors: RAINBOW, music_shimmer: 1.5,
        music_light: 1.5, music_color_range: BASS, music_colors: 1.6, music_color_shape: CHANGES, music_darkness: 1.2,
        music_sparkles: 1.8, music_sparkle_range: HIGH, music_births: 3.0,
        music_sizes: 1.6, music_spread: 2.4, music_speed: 2.2, music_dance: 1.0,
    }
}

/// The preset that the settings name. Nothing if they are on Auto or the user's own.
fn preset(settings: &Settings) -> Option<&'static Settings> {
    PRESETS.get(settings.music_mode.checked_sub(1)?)
}

impl Settings {
    /// Whether the visualizer shows one of the presets.
    pub fn has_preset(&self) -> bool {
        preset(self).is_some()
    }

    /// Makes the preset the user's own, so that each part of it can be changed. Everything that draws does this to its copy
    /// of the settings first, and then knows no presets.
    ///
    /// Two things stay as the user has chosen them: how strong the whole show is, and whether it may use the album cover.
    pub fn adopt_preset(&mut self) {
        let Some(look) = preset(self) else { return };
        *self = Settings {
            music_enabled: self.music_enabled,
            music_mode: MUSIC_MANUAL,
            music_strength: (self.music_strength * look.music_strength).min(STRONGEST),
            music_color_source: self.music_color_source,
            ..self.with_music_from(look)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{DESCRIPTORS, Kind, fits};

    #[test]
    fn there_is_a_preset_for_each_name_and_each_is_a_valid_choice_of_settings() {
        assert_eq!(MUSIC_MANUAL, PRESETS.len() + 1);
        for (i, look) in PRESETS.iter().enumerate() {
            let mut settings = Settings { music_mode: i + 1, ..Settings::default() };
            assert!(settings.has_preset());
            settings.adopt_preset();
            assert!(!settings.has_preset() && settings.music_form == look.music_form);
            // The settings refuse what they do not offer, and round to their steps.
            let (read, problems) = Settings::from_text(&settings.to_text());
            assert!(problems.is_empty(), "{i}: {problems:?}");
            assert_eq!(read, settings, "{i}");
        }
        assert!(!Settings::default().has_preset());
    }

    #[test]
    fn no_two_presets_are_alike() {
        let choices = |s: &Settings| [s.music_form, s.music_flow, s.music_afterglow_colors, s.music_wave_range];
        for (i, a) in PRESETS.iter().enumerate() {
            for (j, b) in PRESETS.iter().enumerate().skip(i + 1) {
                let differ = choices(a).iter().zip(choices(b)).filter(|(a, b)| **a != *b).count();
                let (mut a, mut b) = (a.clone(), b.clone());
                let far = amounts(&mut a).iter().zip(amounts(&mut b)).map(|(a, b)| (**a - *b).abs()).sum::<f32>();
                // Another shape alone is enough to tell them apart.
                assert!(a.music_form != b.music_form || differ >= 2 || far > 3.0, "{i} {j}");
            }
        }
    }

    #[test]
    fn a_preset_names_and_decides_everything_that_disappears_from_the_settings() {
        let stays = ["music_enabled", "music_mode", "music_strength", "music_color_source"];
        let music = || DESCRIPTORS.iter().filter(|d| d.key.starts_with("music_"));
        for keys in KEYS {
            for d in music().filter(|d| d.key == "music_strength" || !stays.contains(&d.key)) {
                assert!(keys.contains(&d.key), "{}", d.key);
            }
        }
        // Otherwise a hidden setting would change what a preset looks like.
        let mut odd = Settings { music_mode: 1, ..Settings::default() };
        for d in music().filter(|d| !stays.contains(&d.key)) {
            assert!(d.visible_if.is_some_and(|(key, mode)| key == "music_mode" && !fits(mode, "pulse")), "{}", d.key);
            let value = match d.kind {
                Kind::Slider { min, .. } => min.to_string(),
                Kind::Choice { options, .. } => options[0].0.to_owned(),
                _ => unreachable!(),
            };
            odd.set(d.key, &value).unwrap();
        }
        let mut plain = Settings { music_mode: 1, ..Settings::default() };
        odd.adopt_preset();
        plain.adopt_preset();
        assert_eq!(odd, plain);
    }

    #[test]
    fn strength_and_the_album_cover_stay_with_the_user() {
        let strength = |strength, mode| {
            let mut settings =
                Settings { music_mode: mode, music_strength: strength, music_color_source: 2, ..Settings::default() };
            settings.adopt_preset();
            assert_eq!(settings.music_color_source, 2);
            settings.music_strength
        };
        for mode in 1..=PRESETS.len() {
            assert_eq!(strength(0.0, mode), 0.0);
            assert!(strength(1.0, mode) >= 1.0 && strength(2.0, mode) == 2.0);
        }
    }
}
