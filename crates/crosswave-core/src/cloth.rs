//! The cloth behind the wave: strands of points joined by springs, pinned at one end and streaming out at the other.
//!
//! Described in `docs/reverse-engineering/wave-cloth.md`.

use std::f32::consts::FRAC_PI_2;

use crate::clock::smoothstep;
use crate::noise::Noise;
use crate::params::Line;

pub type Vec3 = [f32; 3];

/// Strands across the wave, and points along each strand.
pub const STRANDS: usize = 19;
pub const POINTS: usize = 19;
pub const NODES: usize = STRANDS * POINTS;

/// The firmware stores time steps in units of 1/10000.
const TIME_UNIT: f32 = 1e-4;
/// The cloth clock restarts when it passes this.
const CLOCK_PERIOD: f32 = 10.0;
/// How much of the old lattice disappears per step after the clock restarted.
const OLD_LATTICE_FADE: f32 = 0.005;

#[derive(Clone, Debug)]
pub struct Cloth {
    position: [Vec3; NODES],
    velocity: [Vec3; NODES],
    clock: f32,
    /// After the clock restarted, this continues where it was while its weight fades.
    old_clock: f32,
    old_weight: f32,
    phase: f32,
    noise: Noise,
}

impl Cloth {
    /// A cloth in its usual motion.
    ///
    /// The console loads a stored state instead. Straight strands that swing for a while with extra drag end up in the
    /// same kind of motion.
    pub fn new(line: &Line) -> Self {
        let mut cloth = Self::straight(line);
        let calm = Line { damping: 0.02, ..*line };
        for _ in 0..1000 {
            cloth.step(&calm);
        }
        cloth.clock = 0.0;
        cloth
    }

    fn straight(line: &Line) -> Self {
        let position = std::array::from_fn(|index| {
            let [_, y, z] = anchor(line, index / POINTS, 0.0);
            [(POINTS - 1 - index % POINTS) as f32 * 0.29, y, z]
        });
        Self {
            position,
            velocity: [[0.0; 3]; NODES],
            clock: 0.0,
            old_clock: 0.0,
            old_weight: 0.0,
            phase: 0.0,
            noise: Noise::default(),
        }
    }

    /// The sheet as the surface uses it: thinned towards the anchor.
    pub fn control_points(&self, shift: f32) -> [Vec3; NODES] {
        std::array::from_fn(|i| {
            let [x, y, z] = self.position[i];
            let distance = (x - shift).max(0.0);
            let rest = 1.0 - (distance / 5.0).min(1.0);
            let near = rest * rest * (3.0 - 2.0 * rest);
            let width = 1.3 - (distance * FRAC_PI_2).cos() * near;
            [x, y * width, z * width]
        })
    }

    /// Times for the lattice: the current one, the one from before the clock restarted, and the weight of the latter.
    pub fn lattice_times(&self) -> (f32, f32, f32) {
        (10.0 * self.clock, 10.0 * self.old_clock, smoothstep(self.old_weight))
    }

    /// Advances by 1/60 s of console time.
    pub fn step(&mut self, line: &Line) {
        let dt = line.timestep * TIME_UNIT;
        self.clock += dt;
        self.old_clock += dt;
        self.old_weight = (self.old_weight - OLD_LATTICE_FADE).max(0.0);
        if self.clock > CLOCK_PERIOD {
            self.old_clock = self.clock;
            self.old_weight = 1.0;
            self.clock = 0.0;
        }

        for strand in 0..STRANDS {
            for point in 0..POINTS {
                let here = strand * POINTS + point;
                if point >= 1 {
                    self.spring(here, here - 1, line.length, line.tension);
                }
                if point >= 2 {
                    self.spring(here, here - 2, 2.0 * line.length, 10.0 * line.tension);
                }
                if strand >= 1 {
                    self.spring(here, here - POINTS, line.length, line.tension);
                }
                if strand >= 2 {
                    self.spring(here, here - 2 * POINTS, 2.0 * line.length, 10.0 * line.tension);
                }
                for axis in &mut self.velocity[here] {
                    *axis += line.perturbation * self.noise.signed();
                }
            }
        }

        let keep = 1.0 - line.damping * line.timestep;
        for (position, velocity) in self.position.iter_mut().zip(&mut self.velocity) {
            for (p, v) in position.iter_mut().zip(velocity) {
                *p += *v * dt;
                *v *= keep;
            }
        }

        self.phase += (self.clock - self.phase) * 0.1;
        for strand in 0..STRANDS {
            let first = strand * POINTS;
            let last = first + POINTS - 1;
            self.velocity[first][0] += line.timestep * 0.02;
            self.position[last] = anchor(line, strand, self.phase);
            self.velocity[last] = [0.0; 3];
        }
    }

    fn spring(&mut self, a: usize, b: usize, rest: f32, stiffness: f32) {
        let d: Vec3 = std::array::from_fn(|i| self.position[b][i] - self.position[a][i]);
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if length <= f32::EPSILON {
            return;
        }
        let pull = (length - rest) * stiffness / length;
        for (i, d) in d.into_iter().enumerate() {
            self.velocity[a][i] += d * pull;
            self.velocity[b][i] -= d * pull;
        }
    }
}

/// Where a strand is pinned.
fn anchor(line: &Line, strand: usize, phase: f32) -> Vec3 {
    let angle = strand as f32 / STRANDS as f32 + phase;
    [0.0, line.end_y * (0.5 + 0.5 * (11.0 * angle).sin()), line.end_z * 0.5 * (1.0 + (15.0 * angle).cos())]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up, none is the console's. They are of a similar size, so that the cloth moves in the same way.
    const LINE: Line = Line {
        damping: 2e-4,
        length: 0.32,
        tension: 0.22,
        timestep: 2.5,
        perturbation: 0.08,
        end_x: 2.0,
        end_y: 0.5,
        end_z: 0.3,
        ..Line::ZERO
    };

    /// By step 60 the sheet has turned a rounding difference of 1e-7 into 5e-4.
    const CHAOTIC: f32 = 1e-3;

    #[track_caller]
    fn assert_near(got: &[Vec3; NODES], expected: &[(usize, Vec3)], tolerance: f32) {
        for &(node, want) in expected {
            for (a, b) in got[node].iter().zip(want) {
                assert!((a - b).abs() <= tolerance, "node {node}: {:?} instead of {want:?}", got[node]);
            }
        }
    }

    fn run(cloth: &mut Cloth, steps: u32) {
        for _ in 0..steps {
            cloth.step(&LINE);
        }
    }

    /// The start state of the reference run.
    fn flat() -> Cloth {
        let position = std::array::from_fn(|index| {
            let (strand, point) = ((index / POINTS) as f32, (index % POINTS) as f32);
            [(18.0 - point) * 0.32, 0.5 * strand / 18.0, 0.0]
        });
        Cloth { position, ..Cloth::straight(&LINE) }
    }

    /// The expected values come from `tools/re/ppu/cloth.py`, run with `LINE` from the same start. It is written
    /// separately from this module, and for the same input it gives what the console's code gives, bit for bit.
    #[test]
    fn steps_match_the_reference() {
        let mut cloth = flat();
        run(&mut cloth, 10);
        assert_near(
            &cloth.position,
            &[
                (0, [5.760595, -0.018516, -0.000156]),
                (100, [4.160026, 0.139, -0.00015]),
                (342, [5.760782, 0.518408, 0.000239]),
                (360, [0.0, 0.038605, 0.136686]),
            ],
            2e-5,
        );
        run(&mut cloth, 49);
        let before = cloth.position;
        run(&mut cloth, 1);
        assert_near(
            &cloth.position,
            &[
                (0, [5.779299, -0.521488, 0.009253]),
                (9, [2.877151, -0.523827, -0.013063]),
                (200, [2.467324, 0.268938, 0.135924]),
                (360, [0.0, 0.023201, 0.110761]),
            ],
            CHAOTIC,
        );
        // The reference shows the image a quarter of the way to this step.
        let between = |i: usize, k: usize| before[i][k] + (cloth.position[i][k] - before[i][k]) * 0.25;
        let between = Cloth { position: std::array::from_fn(|i| std::array::from_fn(|k| between(i, k))), ..flat() };
        assert_near(
            &between.control_points(-1.1),
            &[
                (0, [5.778813, -0.663899, 0.011459]),
                (200, [2.472484, 0.308243, 0.147907]),
                (350, [3.206133, 1.26872, -0.010203]),
                (360, [0.0, 0.033653, 0.159754]),
            ],
            CHAOTIC,
        );
    }

    #[test]
    fn stays_bounded_past_the_clock_restart() {
        let mut cloth = Cloth::new(&LINE);
        run(&mut cloth, 60_000);
        assert!(cloth.position.iter().flatten().all(|v| v.abs() < 20.0));
    }

    /// Without the extra drag at the start the strands fold back on themselves, and their ends come closer than this.
    #[test]
    fn starts_in_its_usual_motion() {
        let mut cloth = Cloth::new(&LINE);
        for _ in 0..100 {
            run(&mut cloth, 60);
            let free_end = (0..STRANDS).map(|s| cloth.position[s * POINTS][0]).sum::<f32>() / STRANDS as f32;
            assert!((4.8..6.5).contains(&free_end), "{free_end}");
        }
    }

    #[test]
    fn the_lattice_crosses_the_clock_restart_without_a_jump() {
        let mut cloth = Cloth { clock: 9.9999, ..flat() };
        run(&mut cloth, 1);
        let (now, old, weight) = cloth.lattice_times();
        assert!(now < 0.1 && old > 99.9 && weight == 1.0, "{now} {old} {weight}");
        run(&mut cloth, 100);
        assert!((0.4..0.6).contains(&cloth.lattice_times().2));
        run(&mut cloth, 101);
        assert_eq!(cloth.lattice_times().2, 0.0);
    }
}
