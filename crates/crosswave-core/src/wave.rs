//! The moving wave at any frame rate.
//!
//! The cloth and its lattice move in steps of 1/60 s, like the console's. Images between two steps blend their control
//! nets, so a fast display gets smooth motion for hardly any extra work.

use crate::cloth::{Cloth, NODES, Vec3};
use crate::params::Line;
use crate::surface::{self, LATTICE_POINTS};

/// Simulation steps per second.
pub const STEP_RATE: f32 = 60.0;
/// Steps that one call may run, so that a long pause does not cause a burst of work. This is one second at the highest
/// speed.
const MAX_STEPS: f32 = 5.0 * STEP_RATE;

/// The control points of the surface.
pub type Net = [Vec3; NODES];

/// Changes that the user makes to the form of the wave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub height: f32,
    pub thickness: f32,
}

/// One step of the simulation.
#[derive(Clone, Debug)]
struct Step {
    cloth: Net,
    lattice: [Vec3; LATTICE_POINTS],
    net: Net,
}

impl Step {
    fn new(cloth: &Cloth, line: &Line, shape: Shape) -> Self {
        let mut step = Self {
            cloth: cloth.control_points(line.ffd_param),
            lattice: surface::lattice(cloth.lattice_times()),
            net: [[0.0; 3]; NODES],
        };
        step.bend(line, shape);
        step
    }

    fn bend(&mut self, line: &Line, shape: Shape) {
        let cloth = self.cloth.map(|[x, y, z]| [x, y * shape.thickness, z * shape.thickness]);
        let lattice = self.lattice.map(|[x, y, z]| [x, y * shape.height, z]);
        self.net = surface::bend(&cloth, &lattice, line);
    }
}

#[derive(Clone, Debug)]
pub struct Wave {
    cloth: Cloth,
    shape: Shape,
    /// The last step but one, and the last.
    steps: [Step; 2],
    /// The interpolation fraction alone loses the long, slow movements of the ribbon.
    elapsed_steps: u64,
    /// Time since the last step but one, in steps.
    pending: f32,
}

impl Wave {
    pub fn new(line: &Line, shape: Shape) -> Self {
        let cloth = Cloth::new(line);
        let step = Step::new(&cloth, line, shape);
        Self { cloth, shape, steps: [step.clone(), step], elapsed_steps: 0, pending: 0.0 }
    }

    /// Moves on by `seconds` of console time.
    pub fn advance(&mut self, line: &Line, seconds: f32) {
        self.pending = (self.pending + seconds * STEP_RATE).min(MAX_STEPS);
        while self.pending > 1.0 {
            self.pending -= 1.0;
            self.elapsed_steps += 1;
            self.cloth.step(line);
            // Nobody sees the steps before the last two.
            if self.pending <= 2.0 {
                self.steps.rotate_left(1);
                self.steps[1] = Step::new(&self.cloth, line, self.shape);
            }
        }
    }

    /// Reshapes the wave at once, even while it stands still.
    pub fn set_shape(&mut self, line: &Line, shape: Shape) {
        if self.shape != shape {
            self.shape = shape;
            self.steps.iter_mut().for_each(|step| step.bend(line, shape));
        }
    }

    /// Seconds on the cloth's clock, including the fraction between steps.
    pub fn elapsed(&self) -> f64 {
        (self.elapsed_steps as f64 + f64::from(self.pending)) / f64::from(STEP_RATE)
    }

    /// The control net now.
    pub fn net(&self) -> Net {
        let [before, last] = &self.steps;
        std::array::from_fn(|i| {
            std::array::from_fn(|k| before.net[i][k] + (last.net[i][k] - before.net[i][k]) * self.pending)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Shape = Shape { height: 1.0, thickness: 1.0 };

    /// Made up, none is the console's, but of a similar size.
    const LINE: Line = Line {
        damping: 2e-4,
        length: 0.32,
        tension: 0.22,
        timestep: 2.5,
        perturbation: 0.08,
        end_x: 2.0,
        end_y: 0.5,
        end_z: 0.3,
        scale1_x: 4.6,
        scale1_y: 1.1,
        scale1_z: 0.9,
        scale2_x: 1.6,
        scale2_y: 0.8,
        scale2_z: 2.1,
        ..Line::ZERO
    };

    fn furthest(a: &Net, b: &Net) -> f32 {
        a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn motion_does_not_depend_on_the_frame_rate() {
        let at = |rate: u32| {
            let mut wave = Wave::new(&LINE, PLAIN);
            for _ in 0..rate {
                wave.advance(&LINE, 1.0 / rate as f32);
            }
            wave.net()
        };
        // All rates end after the same second. What is left comes from rounding the time.
        let usual = at(60);
        for rate in [24, 50, 144, 360, 1000] {
            assert!(furthest(&at(rate), &usual) < 2e-3, "{rate}: {}", furthest(&at(rate), &usual));
        }
    }

    #[test]
    fn images_between_steps_move_evenly() {
        let mut wave = Wave::new(&LINE, PLAIN);
        wave.advance(&LINE, 1.0);
        let (mut last, mut moves) = (wave.net(), Vec::new());
        for _ in 0..40 {
            wave.advance(&LINE, 1.0 / 240.0);
            let net = wave.net();
            moves.push(furthest(&net, &last));
            last = net;
        }
        let (least, most) = (moves.iter().copied().fold(f32::MAX, f32::min), moves.iter().copied().fold(0.0, f32::max));
        assert!(least > 0.0 && most < 2.0 * least, "{least} to {most}");
    }

    #[test]
    fn the_cloth_clock_includes_partial_steps_and_stops_with_the_cloth() {
        let mut wave = Wave::new(&LINE, PLAIN);
        for step in 1..=50 {
            wave.advance(&LINE, 1. / 240.);
            assert!((wave.elapsed() - f64::from(step) / 240.).abs() < 1e-8);
        }
        let paused = wave.elapsed();
        wave.advance(&LINE, 0.);
        assert_eq!(wave.elapsed(), paused);
    }

    #[test]
    fn a_still_wave_can_be_reshaped() {
        let mut wave = Wave::new(&LINE, PLAIN);
        let before = wave.net();
        wave.set_shape(&LINE, Shape { height: 2.0, ..PLAIN });
        assert!(furthest(&before, &wave.net()) > 0.05);
        wave.set_shape(&LINE, PLAIN);
        assert_eq!(before, wave.net());
    }
}
