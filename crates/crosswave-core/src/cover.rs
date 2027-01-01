//! A small, fixed histogram in OKLab. Keep a real colour from each cluster, so that a red and a blue
//! beside one another cannot turn into a purple that was never on the cover.

use crate::settings::Rgb;

pub const SIDE: usize = 64;
const COUNT: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swatch {
    pub colour: Rgb,
    pub weight: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette([Swatch; COUNT]);

impl Palette {
    pub fn swatches(&self) -> &[Swatch] {
        &self.0[..self.0.partition_point(|s| s.weight > 0.0)]
    }
}

#[derive(Clone, Copy, Default)]
struct Bin {
    lab: [f32; 3],
    rgb: [u8; 3],
    area: f32,
}

impl Bin {
    fn chroma(&self) -> f32 {
        let [_, a, b] = self.lab;
        (a * a + b * b).sqrt()
    }

    fn near(&self, other: &Self) -> bool {
        // Lightness matters less here, as the picture will lend the dye its own.
        let [l, a, b] = self.lab;
        let [x, y, z] = other.lab;
        (0.42 * (l - x)).powi(2) + (a - y).powi(2) + (b - z).powi(2) < 0.085 * 0.085
    }

    fn score(&self) -> f32 {
        // A small area of strong colour on black can carry the whole design.
        self.area.sqrt() * (0.024 + self.chroma())
    }
}

fn oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Straight sRGB and alpha, in rows. Both decoders make small thumbnails before calling this.
pub fn extract(rgba: &[u8], width: usize, height: usize) -> Option<Palette> {
    if !(1..=SIDE).contains(&width) || !(1..=SIDE).contains(&height) || rgba.len() != width * height * 4 {
        return None;
    }
    let linear: [f32; 256] = std::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    let mut bins = [Bin::default(); 8 * 12 * 12];
    // Players can frame the art or attach a strip of their own. Taper all four edges equally.
    let middle = |i: usize, n: usize| {
        // Not a picture, but a row of colours that the player has chosen.
        if n < 8 {
            return 1.0;
        }
        let edge = (i.min(n - 1 - i) as f32 + 0.5) / n as f32;
        ((edge - 0.08) * 5.0).clamp(0.0, 1.0).powi(2)
    };
    let mut total = 0.0;
    for (y, row) in rgba.chunks_exact(width * 4).enumerate() {
        let down = middle(y, height);
        for (x, &[r, g, b, alpha]) in row.as_chunks::<4>().0.iter().enumerate() {
            let area = down * middle(x, width) * (f32::from(alpha) / 255.0);
            if area == 0.0 {
                continue;
            }
            let rgb = [r, g, b];
            let lab = oklab(rgb.map(|v| linear[usize::from(v)]));
            let [l, a, b] = lab;
            let axis = |v: f32| ((6.5 + v * 18.0) as usize).min(11);
            let i = ((l * 8.0) as usize).min(7) * 144 + axis(a) * 12 + axis(b);
            let bin = &mut bins[i];
            // Choose the most colourful member of each small cell. Tiny encoding differences on
            // neutral surfaces must not decide a hue.
            let candidate = Bin { lab, rgb, area: 0.0 };
            if bin.area == 0.0 || candidate.chroma() > bin.chroma() {
                bin.lab = lab;
                bin.rgb = rgb;
            }
            bin.area += area;
            total += area;
        }
    }
    if total == 0.0 {
        return None;
    }
    let mut out = [Swatch { colour: Rgb::WHITE, weight: 0.0 }; COUNT];
    let mut sum = 0.0;
    for swatch in &mut out {
        let Some(mut best) =
            bins.iter().copied().filter(|b| b.area > 0.0).max_by(|a, b| a.score().total_cmp(&b.score()))
        else {
            break;
        };
        best.area = 0.0;
        for bin in &mut bins {
            if bin.area > 0.0 && best.near(bin) {
                best.area += bin.area;
                bin.area = 0.0;
            }
        }
        if best.area < total * 0.003 {
            continue;
        }
        let weight = best.score();
        let colour = Rgb(best.rgb.map(|v| f32::from(v) / 255.0));
        *swatch = Swatch { colour, weight };
        sum += weight;
    }
    out.sort_unstable_by(|a, b| b.weight.total_cmp(&a.weight));
    if sum == 0.0 {
        return None;
    }
    for s in &mut out {
        s.weight /= sum;
    }
    Some(Palette(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(mut pixel: impl FnMut(usize, usize) -> [u8; 4]) -> Palette {
        let rgba: [[u8; 4]; SIDE * SIDE] = std::array::from_fn(|i| pixel(i % SIDE, i / SIDE));
        extract(rgba.as_flattened(), SIDE, SIDE).unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn two_colours_and_near_duplicates() {
        let p = picture(|x, y| if x < 32 { RED } else { [y as u8 / 4, 0, 255, 255] });
        assert_eq!(p.swatches().len(), 2);
        assert!(p.swatches().iter().all(|s| (0.4..0.6).contains(&s.weight)));
    }

    #[test]
    fn rainbow_keeps_five_distinct_colours_from_the_picture() {
        let rainbow = [
            RED,
            [255, 140, 0, 255],
            [255, 255, 0, 255],
            [0, 255, 0, 255],
            [0, 255, 255, 255],
            BLUE,
            [255, 0, 255, 255],
        ];
        let p = picture(|x, _| rainbow[x % rainbow.len()]);
        assert_eq!(p.swatches().len(), 5);
        for (i, s) in p.swatches().iter().enumerate() {
            assert!(rainbow.iter().any(|c| c[..3].iter().zip(s.colour.0).all(|(&v, f)| f32::from(v) == f * 255.0)));
            assert!(!p.swatches()[..i].iter().any(|other| other.colour == s.colour));
        }
    }

    #[test]
    fn a_row_of_colours_from_the_player_counts_all_of_them_alike() {
        let row = [[255, 0, 0, 255], [0, 160, 0, 255], [0, 0, 255, 255]];
        let palette = extract(row.as_flattened(), 3, 1).unwrap();
        assert_eq!(palette.swatches().len(), 3);
        assert!(palette.swatches().iter().all(|s| (0.2..0.5).contains(&s.weight)));
    }

    #[test]
    fn grey_black_and_white_are_neutral() {
        for v in [0, 137, 255] {
            let p = picture(|_, _| [v, v, v, 255]);
            assert_eq!(p.swatches(), &[Swatch { colour: Rgb([f32::from(v) / 255.0; 3]), weight: 1.0 }]);
        }
    }

    #[test]
    fn a_small_accent_outweighs_black_and_a_footer() {
        let p = picture(|x, y| {
            if y >= 57 {
                BLUE
            } else if (28..36).contains(&x) && (28..36).contains(&y) {
                RED
            } else {
                [0, 0, 0, 255]
            }
        });
        assert_eq!(p.swatches()[0].colour, Rgb::hex(0xff0000));
        assert!(p.swatches()[0].weight > 0.5);
        assert_eq!(p.swatches().len(), 2);
    }

    #[test]
    fn transparent_pixels_have_no_vote() {
        let p = picture(|x, y| if (16..48).contains(&x) && (16..48).contains(&y) { BLUE } else { [255, 0, 0, 0] });
        assert_eq!(p.swatches(), &[Swatch { colour: Rgb::hex(0x0000ff), weight: 1.0 }]);
    }

    #[test]
    fn empty_or_malformed_input_has_no_palette() {
        for (data, w, h) in [(&[][..], 0, 0), (&[0; 4], 1, 1), (&[0; 5], 1, 1), (&[], usize::MAX, 2)] {
            assert_eq!(extract(data, w, h), None);
        }
    }

    #[test]
    fn noise_is_repeatable_and_bounded() {
        let noise = || {
            let mut state = 1u32;
            picture(|_, _| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                state.to_le_bytes()
            })
        };
        let p = noise();
        assert_eq!(p, noise());
        assert_eq!(p.swatches().len(), 5);
        assert!((p.swatches().iter().map(|s| s.weight).sum::<f32>() - 1.0).abs() < 1e-5);
    }
}
