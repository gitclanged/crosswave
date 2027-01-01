//! The console's own tuning values, read from the firmware's settings files.
//!
//! The firmware keeps one base file per subsystem and one set of overrides per *mode* (night, dawn, day, dusk and the
//! two start-up modes). [`Library`] holds them all; [`Look::mix`] blends two of them.

/// Returns a number from a firmware settings file: `lookup(file, key)`.
pub type Lookup<'a> = &'a dyn Fn(&str, &str) -> Option<f32>;

/// The firmware lacks a value the animation needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingValue {
    pub file: String,
    pub key: &'static str,
}

impl std::fmt::Display for MissingValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}` has no value for `{}`", self.file, self.key)
    }
}

impl std::error::Error for MissingValue {}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Declares a group of numbers stored under firmware keys.
macro_rules! group {
    ($(#[$doc:meta])* $name:ident in $file:literal { $( $field:ident = $key:literal, )* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub struct $name { $( pub $field: f32, )* }

        impl $name {
            pub const ZERO: Self = Self { $( $field: 0.0, )* };

            fn load(mode: &str, lookup: Lookup<'_>) -> Result<Self, MissingValue> {
                let own = format!("override/{mode}/{}", $file);
                Ok(Self { $(
                    $field: lookup(&own, $key)
                        .or_else(|| lookup($file, $key))
                        .ok_or_else(|| MissingValue { file: $file.to_owned(), key: $key })?,
                )* })
            }

            fn mix(a: &Self, b: &Self, t: f32) -> Self {
                Self { $( $field: mix(a.$field, b.$field, t), )* }
            }
        }
    };
}

group! {
    /// The wave: cloth physics, placement, deformation and shading.
    Line in "LINE1.mnu" {
        damping = "DAMPING",
        length = "LENGTH",
        tension = "TENSION",
        spacing = "SPACING",
        thinness = "THINNESS",
        brightness = "BRIGHTNESS",
        mipmap_bias = "MIPMAP BIAS",
        fresnel = "FRESNEL",
        falloff = "FALLOFF",
        timestep = "TIMESTEP",
        perturbation = "PERTURBATION",
        pos_x = "POS X",
        pos_y = "POS Y",
        pos_z = "POS Z",
        ang_x = "ANG X",
        ang_y = "ANG Y",
        ang_z = "ANG Z",
        ang_rot = "ANG ROT",
        end_x = "END X",
        end_y = "END Y",
        end_z = "END Z",
        scale1_x = "FFD SCALE1 X",
        scale1_y = "FFD SCALE1 Y",
        scale1_z = "FFD SCALE1 Z",
        scale2_x = "FFD SCALE2 X",
        scale2_y = "FFD SCALE2 Y",
        scale2_z = "FFD SCALE2 Z",
        offset_x = "FFD OFFSET X",
        offset_y = "FFD OFFSET Y",
        offset_z = "FFD OFFSET Z",
        ffd_param = "FFD PARAM 1",
    }
}

group! {
    /// Exposure and the glow around bright areas.
    Hdr in "HDR.mnu" {
        exposure = "EXPOSURE",
        white_level = "WHITE LEVEL",
        glare_level = "GLARE LEVEL",
        glare_threshold = "GLARE THRESH",
        radius_r = "GAUSSIAN RAD R",
        radius_g = "GAUSSIAN RAD G",
        radius_b = "GAUSSIAN RAD B",
        glare_sum_power = "GLARE SUM POW",
    }
}

group! {
    /// Colours and day/night rhythm of the background.
    Sky in "BACKGROUND.mnu" {
        r1 = "1 RED", g1 = "1 GREEN", b1 = "1 BLUE",
        r2 = "2 RED", g2 = "2 GREEN", b2 = "2 BLUE",
        r3 = "3 RED", g3 = "3 GREEN", b3 = "3 BLUE",
        r4 = "4 RED", g4 = "4 GREEN", b4 = "4 BLUE",
        night_blend = "NIGHT BLEND",
        night_brightness = "NIGHT WHIT BIAS",
        dawn_begin = "NIGHT2DAY BEGIN",
        dawn_end = "NIGHT2DAY END",
        dusk_begin = "DAY2NIGHT BEGIN",
        dusk_end = "DAY2NIGHT END",
        day_spread = "DAYSPREAD",
    }
}

group! {
    /// The sparkles: emission, motion and appearance.
    Dust in "PARTICLES.mnu" {
        emit_vel_min = "emit vel min",
        emit_vel_mul = "emit vel mul",
        emit_vel_var = "emit vel var",
        emit_cone_angle = "emit cone angle",
        emit_neg_prob = "emit neg prob",
        emit_vel_zscale = "emit vel zscale",
        emit_per_frame = "emit per frame",
        emit_prob = "emit prob",
        aging_speed = "aging speed",
        aging_variance = "aging variance",
        friction = "friction",
        spin_time_scale = "spin time scale",
        delta_time = "delta time",
        gravity = "gravity",
        wind_x = "wind dir x",
        wind_y = "wind dir y",
        wind_z = "wind dir z",
        wind_scale = "wind scale",
        brownian_scale = "brownian scale",
        spot_x = "spot pos x",
        spot_y = "spot pos y",
        spot_z = "spot pos z",
        attn_x = "spot attn x",
        attn_y = "spot attn y",
        attn_z = "spot attn z",
        specular_power = "specular power",
        specular_coeff = "specular coeff",
        lambert_coeff = "lambert coeff",
        exposure = "exposure",
        fresnel = "fresnel",
        color_control = "color_control",
        iridescent_exp = "iridescent exp",
        global_alpha = "global alpha",
        size_middle = "size middle",
        size_near = "size near",
        size_far = "size far",
        near_focus = "near focus",
        near_focus_dist = "near focus_dist",
        near_focus_pow = "near focus_pow",
        near_darkness = "near darkness",
        near_fuzziness = "near fuzziness",
        far_focus = "far focus",
        far_focus_dist = "far focus_dist",
        far_focus_pow = "far focus_pow",
        far_darkness = "far darkness",
        near_align = "near align",
        size_align = "size align",
        glare = "glare",
        glare_scale = "glare scale",
        glare_p1 = "glare p1",
        glare_p2 = "glare p2",
    }
}

/// Everything that depends on the mode.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub line: Line,
    pub hdr: Hdr,
    pub sky: Sky,
    pub dust: Dust,
}

impl Look {
    fn load(mode: &str, lookup: Lookup<'_>) -> Result<Self, MissingValue> {
        Ok(Self {
            line: Line::load(mode, lookup)?,
            hdr: Hdr::load(mode, lookup)?,
            sky: Sky::load(mode, lookup)?,
            dust: Dust::load(mode, lookup)?,
        })
    }

    pub fn mix(a: &Self, b: &Self, t: f32) -> Self {
        Self {
            line: Line::mix(&a.line, &b.line, t),
            hdr: Hdr::mix(&a.hdr, &b.hdr, t),
            sky: Sky::mix(&a.sky, &b.sky, t),
            dust: Dust::mix(&a.dust, &b.dust, t),
        }
    }
}

/// A named set of overrides in the firmware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Night,
    Dawn,
    Day,
    Dusk,
    /// Dark first stage of the console's start-up.
    ColdBoot1,
    /// Bright second stage of the console's start-up.
    ColdBoot2,
}

impl Mode {
    const ALL: [Self; 6] = [Self::Night, Self::Dawn, Self::Day, Self::Dusk, Self::ColdBoot1, Self::ColdBoot2];

    fn folder(self) -> &'static str {
        match self {
            Self::Night => "night",
            Self::Dawn => "yoake",
            Self::Day => "day",
            Self::Dusk => "higure",
            Self::ColdBoot1 => "coldboot1",
            Self::ColdBoot2 => "coldboot2",
        }
    }
}

/// All modes, loaded once at start-up.
#[derive(Clone, Debug)]
pub struct Library {
    looks: [Look; Mode::ALL.len()],
}

impl Library {
    pub fn load(lookup: Lookup<'_>) -> Result<Self, MissingValue> {
        let mut looks = [Look::default(); Mode::ALL.len()];
        for mode in Mode::ALL {
            looks[mode as usize] = Look::load(mode.folder(), lookup)?;
        }
        Ok(Self { looks })
    }

    pub fn look(&self, mode: Mode) -> &Look {
        &self.looks[mode as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_win_and_base_values_fill_the_gaps() {
        let library = Library::load(&|file, key| match (file, key) {
            ("override/night/LINE1.mnu", "BRIGHTNESS") => Some(7.0),
            (file, _) if file.starts_with("override/") => None,
            _ => Some(1.0),
        })
        .unwrap();
        assert_eq!(library.look(Mode::Night).line.brightness, 7.0);
        assert_eq!(library.look(Mode::Night).line.fresnel, 1.0);
        assert_eq!(library.look(Mode::Day).line.brightness, 1.0);
        let half = Look::mix(library.look(Mode::Night), library.look(Mode::Day), 0.5);
        assert_eq!(half.line.brightness, 4.0);
    }

    #[test]
    fn a_missing_value_is_named() {
        let error = Library::load(&|_, key| (key != "EXPOSURE").then_some(1.0)).unwrap_err();
        assert_eq!(error, MissingValue { file: "HDR.mnu".to_owned(), key: "EXPOSURE" });
    }
}
