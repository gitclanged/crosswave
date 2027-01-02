//! Where sparkles begin while the wave twists or music moves it.
//!
//! The graphics card bends the wave, so the cloth in memory does not look like the one in the picture. This finds the place
//! of a single point as `glue/wave.vert.glsl` does for all of them, without how it faces and shines.

use std::f32::consts::PI;

use crosswave_core::clock::smoothstep;
use crosswave_core::cloth::{NODES, Vec3};
use crosswave_core::settings::Settings;
use crosswave_core::surface::{self, MESH, spline};

use crate::camera::{self, Matrix, Placement};
use crate::music::Music;
use crate::pass::Vec4;
use crate::show::{LINKS, MOVES, RIPPLES, Show};
use crate::twist::Twist;

/// The wave as the picture shows it now, before the user's own placement.
pub(crate) struct Bent<'a> {
    /// The cloth as music has bent it: x, y and w in clip space.
    net: [Vec3; NODES],
    music: Option<&'a Music>,
    moves: [Vec4; MOVES],
    twist: Twist,
    /// How far the ribbon has opened into three threads.
    open: f32,
    /// How much of the wave still hangs upside down.
    flipped: f32,
    /// Height of the wave, from -1 to 1. It turns around that.
    middle: f32,
    spun: Placement,
    /// How much sparkles still bounce with the sound while the wave spins.
    level: f32,
    screen: Matrix,
}

impl<'a> Bent<'a> {
    /// `net` is the cloth in the world. `None` if the picture shows just that.
    pub fn new(
        net: &[Vec3; NODES],
        music: Option<&'a Music>,
        show: &Show,
        settings: &Settings,
        (middle, aspect): (f32, f32),
        twist: Twist,
    ) -> Option<Self> {
        if music.is_none() && twist.shape[0] == 0. {
            return None;
        }
        let moves = show.moves(music.map_or(1., Music::plain), settings);
        let (angle, flipped) = (show.angle(), show.flipped());
        if twist.shape[0] == 0.
            && music.is_none_or(Music::rests)
            && moves == [[0.0; 4]; MOVES]
            && angle == 0.0
            && flipped == 0.0
        {
            return None;
        }
        let screen = camera::view_projection();
        let mut bent = net.map(|point| camera::transform(&screen, point));
        if let Some(music) = music {
            music.bend(&mut bent);
        }
        let spun = camera::spun(angle, aspect).around([0.0, middle], [0.0, middle]);
        let net = bent.map(|[x, y, _, w]| [x, y, w]);
        Some(Self { net, music, moves, twist, open: show.open(), flipped, middle, spun, level: show.level(), screen })
    }

    /// Where a point of the mesh is in the picture, as a place in the world. If what begins there `bounces` with the sound,
    /// it has to begin that much lower.
    pub fn place(&self, column: usize, row: usize, bounces: bool) -> Vec3 {
        let mut place = self.formed(column, row);
        if self.flipped > 0.0 {
            // The opposite corner of a cloth that hangs upside down is the nearest one.
            let [x, y, w] = self.formed(MESH - 1 - column, MESH - 1 - row);
            let turned = [-x, 2.0 * self.middle * w - y, w];
            place = std::array::from_fn(|i| place[i] + (turned[i] - place[i]) * self.flipped);
        }
        let [x, y, w] = place;
        let [right, mut top] = self.spun.place([x / w, y / w]);
        if bounces && let Some(music) = self.music {
            top -= self.level * music.bounce_at(0.5 + 0.5 * right, top);
        }
        let [across, up, _, toward] = self.screen;
        let z = (w - toward[3]) / toward[2];
        [(right * w - across[3]) / across[0], (top * w - up[3]) / up[1], z]
    }

    /// The same in clip space, for a cloth that neither spins nor hangs upside down.
    fn formed(&self, column: usize, row: usize) -> Vec3 {
        let [x, y, w] = surface::vertex(&self.net, column, row);
        let (across, depth) = (x / w, row as f32 / (MESH - 1) as f32);
        let lift = self.music.map_or(0., |music| music.lift_at(0.5 + 0.5 * across, depth, self.open))
            + moved(&self.moves, across, depth, self.open);
        self.twist.place([x, y + lift * w, w], column, row)
    }
}

/// How far ripples and riffs lift a point, as a share of half the height of the picture. `across` runs from -1 to 1, and
/// `depth` from the front edge of the cloth to the back. For `moves` see [`Show::moves`].
fn moved(moves: &[Vec4; MOVES], across: f32, depth: f32, open: f32) -> f32 {
    let from_middle = 0.5 * across;
    let [along, out, reach, parts] = moves[2];
    let way = along * from_middle + out * (from_middle * from_middle + 0.002).sqrt();
    let mut lift = 0.0;
    if reach != 0.0 {
        let ripple = |i: usize| {
            let away = (way - moves[0][i]) / reach;
            (1.0 - away * away).max(0.0).powi(3) * moves[1][i]
        };
        let [whole, parted] = [0.045, 0.17 * (PI * (depth - 0.5)).sin()];
        lift += (0..RIPPLES).map(ripple).sum::<f32>() * (whole + (parted - whole) * parts);
    }
    let [links, first, height, _] = moves[3];
    if height != 0.0 {
        let way = way * links + first;
        let (before, weights) = (way.floor(), spline(way - way.floor()));
        // One of the three numbers that each link has.
        let value = |which: usize| -> f32 {
            let link = |i: usize| (before + i as f32 - 1.0).clamp(0.0, (LINKS - 1) as f32) as usize;
            let own = |i: usize| moves[5 + which * LINKS / 4 + link(i) / 4][link(i) % 4];
            weights.iter().enumerate().map(|(i, weight)| weight * own(i)).sum()
        };
        let begins = if along == 0.0 { 1.0 } else { smoothstep((along * from_middle + 0.54) / 0.04) };
        let [middle, top] = threads(depth);
        let plays = 1.0 + (middle - 0.6 * top - 1.0) * open;
        let swings = if moves[4][0] == 0.0 { 0.0 } else { moves[4][0] * value(1).max(0.0) * value(2).sin() };
        lift += height * begins * plays * (value(0) + swings);
    }
    lift
}

/// How much of a place belongs to the middle thread and those above it, and how much to the top one.
pub(crate) fn threads(depth: f32) -> [f32; 2] {
    [0.22, 0.58].map(|begins| smoothstep((depth - begins) / 0.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cloth that lies across the screen, a little higher on the left.
    fn cloth() -> [Vec3; NODES] {
        let strands = NODES / crosswave_core::cloth::POINTS;
        std::array::from_fn(|i| {
            let (column, row) = (i % crosswave_core::cloth::POINTS, i / crosswave_core::cloth::POINTS);
            let along = column as f32 / (crosswave_core::cloth::POINTS - 1) as f32 - 0.5;
            [2.4 * along, 0.1 - 0.05 * along, 0.3 * row as f32 / (strands - 1) as f32]
        })
    }

    /// Where a place in the world is on the screen.
    fn seen(place: Vec3) -> [f32; 2] {
        let [x, y, _, w] = camera::transform(&camera::view_projection(), place);
        [x / w, y / w]
    }

    fn bent(net: &[Vec3; NODES], music: &Music, moves: [Vec4; MOVES], (flipped, angle): (f32, f32)) -> Bent<'static> {
        let music = Box::leak(Box::new(music.clone()));
        let screen = camera::view_projection();
        let mut points = net.map(|point| camera::transform(&screen, point));
        music.bend(&mut points);
        let middle = 0.1;
        Bent {
            net: points.map(|[x, y, _, w]| [x, y, w]),
            music: Some(music),
            moves,
            twist: Twist::default(),
            open: 0.0,
            flipped,
            middle,
            spun: camera::spun(angle, 16.0 / 9.0).around([0.0, middle], [0.0, middle]),
            level: 1.0,
            screen,
        }
    }

    const STILL: [Vec4; MOVES] = [[0.0; 4]; MOVES];

    #[test]
    fn a_birth_turns_with_the_strand_before_the_cloth_spins_or_hangs_upside_down() {
        let net = cloth().map(|[x, y, z]| [x * 6., y, z - 6.]);
        let twist = Twist::new(1., 314.);
        let mut wave = Bent::new(&net, None, &Show::default(), &Settings::DEFAULT, (0., 1.6), twist).unwrap();
        for (column, row) in [(28, 32), (63, 64), (80, 115)] {
            let [x, y, _, w] = camera::transform(&wave.screen, surface::vertex(&net, column, row));
            let [x, y, w] = twist.place([x, y, w], column, row);
            for (flipped, angle) in [(0., 0.), (0., 0.7), (1., PI)] {
                wave.flipped = flipped;
                wave.spun = camera::spun(angle, 1.6);
                let (c, r, sign) = if flipped == 0. { (column, row, 1.) } else { (127 - column, 127 - row, -1.) };
                let expected = wave.spun.place([sign * x / w, sign * y / w]);
                let birth = seen(wave.place(c, r, false));
                assert!(birth.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-5));
            }
        }
    }

    #[test]
    fn a_birth_on_a_spinning_ripple_stays_on_the_visible_curve_after_tilt_and_rotation() {
        let mut moves = STILL;
        moves[0] = [0.0, 9.0, 9.0, 9.0];
        moves[1][0] = 1.0;
        moves[2] = [1.0, 0.0, 0.2, 0.0];
        let wave = bent(&cloth(), &Music::default(), moves, (0.0, 0.32));
        for rotation in 0..4 {
            let settings = crosswave_core::settings::Settings {
                rotation,
                wave_tilt: 17.,
                wave_offset: -0.1,
                wave_position: 0.15,
                tall_fill: 1.,
                ..Default::default()
            };
            let mut fit = camera::Framing::new(&settings, (1216, 2640), 1.);
            fit.swing = [0.14, -0.22];
            let [a, b, c, d] = camera::rotation(&settings);
            for (column, row) in [(48, 24), (64, 65), (80, 93)] {
                // Wave vertices swing after placement. Sparkles move at their centers before placement.
                let [x, y, w] = wave.formed(column, row);
                let [u, v] = fit.bend(fit.base.after(wave.spun).place([x / w, y / w]));
                let expected = [a * u + b * v, c * u + d * v];
                let [x, y] = seen(wave.place(column, row, false));
                let birth = camera::placement_rotated(&settings, fit.base).place([x, y + camera::lift(x, fit.swing)]);
                assert!(birth.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-5));
            }
        }
    }

    #[test]
    fn a_wave_at_rest_stays_where_it_is() {
        let (net, music) = (cloth(), Music::default());
        assert!(
            Bent::new(&net, Some(&music), &Show::default(), &Settings::DEFAULT, (0.0, 1.6), Twist::default()).is_none()
        );
        let bent = bent(&net, &music, STILL, (0.0, 0.0));
        for (column, row) in [(0, 0), (64, 30), (127, 127), (90, 5)] {
            let (was, is) = (surface::vertex(&net, column, row), bent.place(column, row, true));
            assert!(was.iter().zip(is).all(|(a, b)| (a - b).abs() < 1e-4), "{was:?} {is:?}");
        }
    }

    #[test]
    fn a_wave_that_has_turned_half_around_and_hangs_upside_down_looks_as_before() {
        let (net, music) = (cloth(), Music::default());
        let [usual, turned] = [(0.0, 0.0), (1.0, PI)].map(|turn| bent(&net, &music, STILL, turn));
        for (column, row) in [(10, 3), (64, 30), (120, 127)] {
            let (a, b) = (seen(usual.place(column, row, false)), seen(turned.place(127 - column, 127 - row, false)));
            assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} {b:?}");
        }
    }

    #[test]
    fn ripples_and_riffs_carry_the_sparkles_along() {
        let (net, music) = (cloth(), Music::default());
        let at = |moves, column| {
            let [was, is] =
                [STILL, moves].map(|moves| seen(bent(&net, &music, moves, (0.0, 0.0)).place(column, 64, false)));
            assert!((was[0] - is[0]).abs() < 1e-3);
            is[1] - was[1]
        };
        let mut ripple = STILL;
        // In the middle of the screen, as strong as it gets, and it lifts the whole cloth.
        (ripple[0], ripple[1], ripple[2]) = ([0.0, 9.0, 9.0, 9.0], [1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.2, 0.0]);
        assert!((at(ripple, 64) - 0.045).abs() < 0.002, "{}", at(ripple, 64));
        assert_eq!(at(ripple, 5), 0.0);
        let mut riff = STILL;
        (riff[2], riff[3]) = ([1.0, 0.0, 0.0, 0.0], [20.0, 12.0, 0.1, 0.5]);
        riff[5..13].fill([0.5; 4]);
        assert!((at(riff, 64) - 0.05).abs() < 0.002, "{}", at(riff, 64));
        // Notes swing around the melody.
        riff[4][0] = 1.0;
        riff[13..21].fill([1.0; 4]);
        riff[21..29].fill([PI / 2.0; 4]);
        assert!((at(riff, 64) - 0.15).abs() < 0.004, "{}", at(riff, 64));
    }
}
