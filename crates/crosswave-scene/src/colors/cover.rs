//! Lay the cover over the circle that the chords already travel. Fixed places let us change albums
//! mid-fade by starting at the colours on screen, even if the next cover has fewer colours.

use crosswave_core::{clock::smoothstep, cover::Palette, surface::spline};

use crate::pass::Vec4;

// Also in glue/colors.glsl. Repeated colours give larger areas more of the circle.
pub(super) const STOPS: usize = 12;
/// Three inks and the strength of the colours around. Grey between two strong colours should look as bright as they do, or a
/// dark line would part them. The grey of the cover itself has no strength.
type Wheel = [Vec4; STOPS];

fn wheel(palette: Palette) -> Wheel {
    let swatches = palette.swatches();
    let ink = |swatch: &crosswave_core::cover::Swatch| {
        let rgb = swatch.colour.0;
        let peak = rgb.into_iter().fold(0.0_f32, f32::max);
        // Take the lightness from the picture. Do not inflate a hint of colour in the shadows.
        rgb.map(|v| (peak - v) / peak.max(0.32))
    };
    let depth = |rgb: [f32; 3]| rgb.into_iter().fold(0.0_f32, f32::max);
    // A black field around a vivid accent should bring a softer shade of that same accent.
    // With a dull cover there is no such colour to borrow.
    let accent = swatches.iter().map(ink).find(|&rgb| depth(rgb) > 0.55);
    let dyes: Vec<Vec4> = swatches
        .iter()
        .map(|swatch| {
            let own = ink(swatch);
            let borrows = accent.map_or(0.0, |_| 1.0 - smoothstep((depth(own) - 0.1) / 0.25));
            let [r, g, b] = std::array::from_fn(|i| own[i] + borrows * (0.64 * accent.unwrap_or(own)[i] - own[i]));
            [r, g, b, depth([r, g, b])]
        })
        .collect();
    // Each colour needs room to come and go. What the small ones lack comes from the others.
    let spans = swatches.iter().map(|swatch| swatch.weight * STOPS as f32);
    let (missing, spare) = spans.clone().fold((0.0, 0.0), |(missing, spare), span| {
        (missing + (LEAST - span).max(0.0), spare + (span - LEAST).max(0.0))
    });
    let spans: Vec<f32> = spans.map(|span| LEAST + (span - LEAST).max(0.0) * (1.0 - missing / spare)).collect();
    std::array::from_fn(|stop| {
        let mut at = stop as f32 + 0.5;
        let mut i = 0;
        while at >= spans[i] && i + 1 < spans.len() {
            at -= spans[i];
            i += 1;
        }
        // The nearer end, and the colour behind it.
        let (next, way) = if at < 0.5 * spans[i] { (i + spans.len() - 1, at) } else { (i + 1, spans[i] - at) };
        let next = next % spans.len();
        let half = (0.5 * spans[i].min(spans[next])).min(HALFWAY);
        blend(dyes[i], dyes[next], smoothstep(0.5 - 0.5 * way / half))
    })
}

/// The least room of a colour, and half of the most that the way from one to the next takes. Short ways look like edges in the
/// picture, above all between the two colours of a plain cover.
const LEAST: f32 = 2.0;
const HALFWAY: f32 = 2.5;

/// Each channel is a distance from white. Between red and blue go through neutral instead of stopping at a third hue. Red and
/// orange, or yellow and green, have nothing foreign between them, and grey there would look like a stain.
fn separation(a: Vec4, b: Vec4) -> f32 {
    let dot = |x: Vec4, y: Vec4| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    // Squared sine of the angle, so two strengths of one colour need no dip.
    let lengths = dot(a, a) * dot(b, b);
    let apart = (lengths - dot(a, b).powi(2)) / lengths.max(0.0001);
    // An ink on its way through neutral turns around in no time. Much weaker than the other, it cannot make a third hue.
    let (weak, strong) = (dot(a, a).min(dot(b, b)), dot(a, a).max(dot(b, b)));
    let weaker = smoothstep(3.0 * weak / strong.max(0.0001));
    smoothstep(5.0 * apart - 2.5) * weaker
}

fn blend(a: Vec4, b: Vec4, t: f32) -> Vec4 {
    let dip = separation(a, b) * t.min(1.0 - t);
    let [r, g, blue, _] = std::array::from_fn(|i| a[i] * (1.0 - t - dip) + b[i] * (t - dip));
    [r, g, blue, a[3] + t * (b[3] - a[3])]
}

#[derive(Clone)]
pub(crate) struct Cover {
    from: Wheel,
    to: Wheel,
    now: Wheel,
    /// How far the cover has taken the place of the music's own colours, in the same order.
    amounts: [f32; 3],
    elapsed: f32,
}

impl Cover {
    pub fn change(slot: &mut Option<Box<Self>>, palette: Option<Palette>, quiet: bool) {
        if slot.is_none() && palette.is_none() {
            return;
        }
        let wanted = f32::from(u8::from(palette.is_some()));
        let new = palette.map(wheel);
        let cover = slot.get_or_insert_with(|| {
            let from = new.unwrap_or_default();
            Box::new(Self { from, to: from, now: from, amounts: [0.0; 3], elapsed: 0.0 })
        });
        // Missing art fades to the moving music, not to white.
        let to = new.unwrap_or(cover.to);
        let [_, last, amount] = cover.amounts;
        if (to, wanted) != (cover.to, last) {
            cover.from = cover.now;
            cover.to = to;
            cover.amounts = [amount, wanted, amount];
            cover.elapsed = 0.0;
            if quiet {
                cover.now = to;
                cover.amounts[2] = wanted;
                cover.elapsed = 1.0;
            }
        }
    }

    pub fn advance(slot: &mut Option<Box<Self>>, seconds: f32) {
        let Some(cover) = slot else { return };
        if cover.elapsed < 1.0 {
            cover.elapsed = (cover.elapsed + seconds / 1.5).min(1.0);
            let t = smoothstep(cover.elapsed);
            for ((now, &a), &b) in cover.now.iter_mut().zip(&cover.from).zip(&cover.to) {
                *now = blend(a, b, t);
            }
            let [from, to, now] = &mut cover.amounts;
            *now = *from + t * (*to - *from);
        }
        if cover.elapsed == 1.0 && cover.amount() == 0.0 {
            *slot = None;
        }
    }

    pub fn uniforms(&self) -> &Wheel {
        &self.now
    }

    pub fn amount(&self) -> f32 {
        self.amounts[2]
    }

    /// The stops are so close together that a curve between them needs no rule of its own. As in glue/colors.glsl.
    fn ink(&self, hue: f32) -> Vec4 {
        let at = hue.rem_euclid(1.0) * STOPS as f32;
        let first = at as usize + STOPS - 1;
        let weights = spline(at.fract());
        std::array::from_fn(|c| (0..4).map(|i| weights[i] * self.now[(first + i) % STOPS][c]).sum())
    }

    #[cfg(test)]
    fn tint(&self, hue: f32) -> [f32; 3] {
        tint(self.ink(hue))
    }

    /// `light` in a colour of the cover. It has to take the place of the user's colour: orange times their cyan would be grey.
    pub fn dye(&self, [r, g, b, last]: Vec4, hue: f32) -> Vec4 {
        let shown = [r, g, b];
        let lightness = |v: [f32; 3]| (0.2126 * v[0] * v[0] + 0.7152 * v[1] * v[1] + 0.0722 * v[2] * v[2]).sqrt();
        let peak = |v: [f32; 3]| v.into_iter().fold(0.0_f32, f32::max);
        let [c, m, y, strength] = self.ink(hue);
        let art = [c, m, y].map(|v| (1.0 - 0.85 * v).max(0.04));
        // As in glue/colors.glsl: at the same lightness, orange would be brown.
        let same = lightness(shown) / lightness(art);
        let pure = (peak([c, m, y]) - c.min(m).min(y)) / strength.max(0.0001);
        let strong = peak(shown) / peak(art) * (0.65 + 0.35 * smoothstep(pure));
        let scale = same + 0.6 * 0.85 * strength * (strong - same).max(0.0);
        let [r, g, b] = art.map(|v| v * scale);
        [r, g, b, last]
    }

    pub fn afterglow(&self, places: [f32; 2]) -> ([[f32; 3]; 2], f32) {
        let inks = places.map(|p| self.ink(p));
        (inks.map(tint), separation(inks[0], inks[1]))
    }
}

/// A light tint centred on zero so neutral art does not brighten or darken the wave.
fn tint([r, g, b, _]: Vec4) -> [f32; 3] {
    let mean = (r + g + b) / 3.0;
    [r, g, b].map(|v| 1.5 * (mean - v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crosswave_core::cover::extract;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn a_held_chord_between_red_and_blue_never_stays_purple() {
        let mut slot = None;
        Cover::change(&mut slot, extract([RED, BLUE].as_flattened(), 2, 1), true);
        let art = slot.unwrap();
        let mut last = art.tint(0.0);
        let (mut seen, mut worst) = ([false; 2], 0.0_f32);
        for i in 1..=3000 {
            let tint @ [r, g, b] = art.tint(i as f32 / 3000.0);
            worst = worst.max((r - g).min(b - g));
            // A third of a turn from one to the other, so that no edge shows.
            assert!(last.iter().zip(tint).all(|(a, b)| (b - a).abs() < 0.0035), "{last:?} {tint:?}");
            last = tint;
            seen[0] |= r > 0.9;
            seen[1] |= b > 0.9;
        }
        assert_eq!(seen, [true, true]);
        // A trace of purple on the way, far from the strength of either.
        assert!(worst < 0.25, "{worst}");
    }

    #[test]
    fn a_small_accent_keeps_its_place_and_nothing_between_is_weak() {
        let mut row = [[16, 60, 190, 255]; 40];
        row[18] = [250, 170, 20, 255];
        row[19] = row[18];
        let art = wheel(extract(row.as_flattened(), 40, 1).unwrap());
        // No colour is weaker where it meets the other.
        assert!(art.iter().all(|stop| stop[3] > 0.85), "{art:?}");
        let yellow = art.iter().filter(|[r, _, b, _]| b - r > 0.3).count();
        assert!((1..=4).contains(&yellow), "{art:?}");
    }

    #[test]
    fn the_dark_edge_of_a_red_shape_is_no_grey() {
        let row = [[2, 2, 4, 255], [20, 6, 10, 255], [38, 12, 16, 255], [217, 20, 26, 255]];
        let art = wheel(extract(row.as_flattened(), 4, 1).unwrap());
        assert!(art.iter().all(|[r, g, b, _]| *r < 0.2 && g.min(*b) > 0.25), "{art:?}");
    }

    #[test]
    fn no_colour_jumps_while_an_ink_passes_through_neutral() {
        const GREEN: [u8; 4] = [20, 200, 60, 255];
        let close = |a: [f32; 3], b: [f32; 3], most: f32| a.iter().zip(b).all(|(a, b)| (a - b).abs() < most);
        let mut slot = None;
        Cover::change(&mut slot, extract([RED, BLUE, GREEN].as_flattened(), 3, 1), true);
        // The middle of the afterglow, as in picture.frag.glsl, while the chord moves on.
        let middle = |cover: &Cover, hue: f32| {
            let ([a, b], apart) = cover.afterglow([hue, hue + 0.17]);
            std::array::from_fn(|i| 0.5 * (1.0 - apart) * (a[i] + b[i]))
        };
        let art = slot.as_ref().unwrap();
        let mut last: [f32; 3] = middle(art, 0.0);
        for i in 1..=4000 {
            let now = middle(art, i as f32 / 4000.0);
            assert!(close(now, last, 0.025), "{i}: {last:?} {now:?}");
            last = now;
        }
        // The next album has one of the colours as well.
        Cover::change(&mut slot, extract(&RED, 1, 1), false);
        let mut before: Vec<_> = (0..240).map(|i| slot.as_ref().unwrap().tint(i as f32 / 240.0)).collect();
        for image in 0..800 {
            Cover::advance(&mut slot, 1.0 / 480.0);
            for (i, before) in before.iter_mut().enumerate() {
                let now = slot.as_ref().unwrap().tint(i as f32 / 240.0);
                assert!(close(now, *before, 0.03), "{image} {i}: {before:?} {now:?}");
                *before = now;
            }
        }
    }

    #[test]
    fn album_changes_and_interruptions_start_at_the_picture_on_screen() {
        let mut slot = None;
        let red = extract(&RED, 1, 1);
        let blue = extract(&BLUE, 1, 1);
        Cover::change(&mut slot, red, true);
        let red_tint = slot.as_ref().unwrap().tint(0.4);
        Cover::change(&mut slot, blue, false);
        assert_eq!(slot.as_ref().unwrap().tint(0.4), red_tint);
        Cover::advance(&mut slot, 0.75);
        assert_eq!(slot.as_ref().unwrap().tint(0.4), [0.0; 3]);
        Cover::advance(&mut slot, 0.75);
        assert!(slot.as_ref().unwrap().tint(0.4)[2] > 0.9);
        Cover::change(&mut slot, None, false);
        Cover::advance(&mut slot, 0.75);
        assert_eq!(slot.as_ref().unwrap().amount(), 0.5);
        let held = slot.as_ref().unwrap().now;
        Cover::change(&mut slot, red, false);
        assert_eq!(slot.as_ref().unwrap().now, held);
        Cover::advance(&mut slot, 0.75);
        Cover::change(&mut slot, red, false);
        Cover::advance(&mut slot, 0.75);
        assert_eq!(slot.as_ref().unwrap().tint(0.4), red_tint);
        Cover::change(&mut slot, None, false);
        Cover::advance(&mut slot, 1.5);
        assert!(slot.is_none());
    }
}
