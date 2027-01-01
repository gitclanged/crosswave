//! Numbers for the glow around bright areas. The passes are described in `docs/reverse-engineering/frame-pipeline.md`.

use crosswave_core::params::Hdr;

use crate::pass::Vec4;

/// Size of the picture that the glow starts from.
pub(crate) const SIZE: (u32, u32) = (128, 64);
/// Samples per texel of that picture, across and down. Each covers 2 x 2 pixels at up to 4K.
pub(crate) const SAMPLES: (u32, u32) = (15, 17);
// These numbers are also in `glue/glare.frag.glsl`.
const _: () = assert!(SAMPLES.0 == 15 && SAMPLES.1 == 17);
/// How many sizes of it are blurred, each half as large as the one before.
pub(crate) const LEVELS: usize = 6;
/// Texels on each side of the centre that the blur uses.
const REACH: usize = 3;

/// Weight of the texels at each distance, for red, green and blue.
pub(crate) fn blur(hdr: &Hdr) -> [Vec4; REACH + 1] {
    let mut out = [[0.0; 4]; REACH + 1];
    for (channel, radius) in [hdr.radius_r, hdr.radius_g, hdr.radius_b].into_iter().enumerate() {
        let reach = ((2.0 * radius + 0.5) as usize).min(REACH);
        let weight = |i: usize| (-((i * i) as f32) / (2.0 * radius * radius)).exp();
        let sum = 1.0 + 2.0 * (1..=reach).map(weight).sum::<f32>();
        for (i, row) in out.iter_mut().enumerate().take(reach + 1) {
            row[channel] = weight(i) / sum;
        }
    }
    out
}

/// Weight of each level in the sum.
pub(crate) fn levels(hdr: &Hdr) -> [Vec4; LEVELS] {
    // Written out, because the last bit of `powi` depends on how well the compiler optimises.
    let power = hdr.glare_sum_power;
    let (square, fourth) = (power * power, power * power * power * power);
    let weights: [f32; LEVELS] = [1.0, power, square, power * square, fourth, power * fourth];
    let scale = hdr.glare_level * hdr.glare_level / weights.iter().sum::<f32>();
    weights.map(|weight| [weight * scale, 0.0, 0.0, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up, none is the console's. As with its settings, red reaches two texels and the others reach three.
    const SOFT: Hdr =
        Hdr { glare_level: 1.25, radius_r: 1.07, radius_g: 1.45, radius_b: 1.65, glare_sum_power: 0.6, ..Hdr::ZERO };

    /// The expected values were calculated separately, in double precision, from the formulas under "Glare" in
    /// `docs/reverse-engineering/frame-pipeline.md`.
    #[test]
    fn weights_match_the_formulas() {
        let want = [
            [0.378653, 0.278982, 0.249575],
            [0.244668, 0.219936, 0.207702],
            [0.066006, 0.107759, 0.119718],
            [0.0, 0.032814, 0.047792],
        ];
        for (got, want) in blur(&SOFT).iter().zip(want) {
            assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 2e-6), "{got:?} not {want:?}");
        }
        let want = [0.655587, 0.393352, 0.236011, 0.141607, 0.084964, 0.050979];
        for (got, want) in levels(&SOFT).iter().zip(want) {
            assert!((got[0] - want).abs() < 2e-5, "{} not {want}", got[0]);
        }
    }
}
