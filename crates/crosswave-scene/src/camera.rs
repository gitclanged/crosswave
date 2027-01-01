//! The console's fixed camera, and where its picture goes on an output of any shape.

use crosswave_core::cloth::Vec3;
use crosswave_core::params::Line;
use crosswave_core::settings::Settings;

use crate::pass::Vec4;

/// Vertical field of view in radians.
pub(crate) const FIELD_OF_VIEW: f32 = 0.925_024_5;
pub(crate) const EYE: Vec3 = [0.0, 0.0, 2.0];
/// The direction from the scene to the eye.
pub(crate) const VIEW: Vec3 = [0.0, 0.0, 1.0];
const NEAR: f32 = 0.1;
const FAR: f32 = 1000.0;
const ASPECT: f32 = 16.0 / 9.0;

/// A matrix by rows.
pub(crate) type Matrix = [Vec4; 4];

pub(crate) fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|row| std::array::from_fn(|column| (0..4).map(|k| a[row][k] * b[k][column]).sum()))
}

pub(crate) fn transform(matrix: &Matrix, [x, y, z]: Vec3) -> Vec4 {
    matrix.map(|row| row[0] * x + row[1] * y + row[2] * z + row[3])
}

/// World to camera.
pub(crate) fn view() -> Matrix {
    let [x, y, z] = EYE;
    [[1.0, 0.0, 0.0, -x], [0.0, 1.0, 0.0, -y], [0.0, 0.0, 1.0, -z], [0.0, 0.0, 0.0, 1.0]]
}

/// World to clip space on the console's 16:9 screen.
pub(crate) fn view_projection() -> Matrix {
    let focus = focal_length();
    let depth = NEAR - FAR;
    let projection = [
        [focus / ASPECT, 0.0, 0.0, 0.0],
        [0.0, focus, 0.0, 0.0],
        [0.0, 0.0, (NEAR + FAR) / depth, 2.0 * NEAR * FAR / depth],
        [0.0, 0.0, -1.0, 0.0],
    ];
    multiply(&projection, &view())
}

fn focal_length() -> f32 {
    1.0 / (FIELD_OF_VIEW / 2.0).tan()
}

/// The wave's own space to the world.
pub(crate) fn world(line: &Line) -> Matrix {
    let axis = [line.ang_x, line.ang_y, line.ang_z];
    let length = axis.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    let [x, y, z] = axis.map(|v| v / length);
    let (sin, cos) = line.ang_rot.to_radians().sin_cos();
    let rest = 1.0 - cos;
    [
        [cos + x * x * rest, x * y * rest - z * sin, x * z * rest + y * sin, line.pos_x],
        [y * x * rest + z * sin, cos + y * y * rest, y * z * rest - x * sin, line.pos_y],
        [z * x * rest - y * sin, z * y * rest + x * sin, cos + z * z * rest, line.pos_z],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// Moves the console's picture to where it belongs on an output of this size. See `on_screen` in the shaders.
///
/// Wide outputs show the full width of the console's picture and cut off its top and bottom, because the ribbon ends
/// just outside that width. Narrow outputs show the full height.
pub(crate) fn placement(settings: &Settings, (width, height): (u32, u32)) -> Placement {
    let aspect = width as f32 / height.max(1) as f32;
    let (wide, high) = if aspect > ASPECT { (1.0, aspect / ASPECT) } else { (ASPECT / aspect, 1.0) };
    let (sin, cos) = settings.wave_tilt.to_radians().sin_cos();
    let scale = settings.wave_scale;
    Placement {
        turn: [scale * wide * cos, -scale * wide * sin / ASPECT, scale * high * sin * ASPECT, scale * high * cos],
        shift: [settings.wave_offset, settings.wave_position, 0.0, 0.0],
    }
}

/// Moves positions in clip space, before they are divided by w: a 2 x 2 matrix, and a shift in the first two numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub turn: Vec4,
    pub shift: Vec4,
}

impl Placement {
    /// Narrower or wider about `middle`, and to the left if `along` is negative.
    pub fn stretched(along: f32, across: f32, middle: f32) -> Self {
        Self { turn: [along, 0.0, 0.0, across], shift: [0.0, 0.0, 0.0, 0.0] }.around([0.0, middle], [0.0, middle])
    }

    /// The same movement, but about a point, which ends up at `to`.
    pub fn around(self, [x, y]: [f32; 2], to: [f32; 2]) -> Self {
        let [a, b, c, d] = self.turn;
        Self { shift: [to[0] - (a * x + b * y), to[1] - (c * x + d * y), 0.0, 0.0], ..self }
    }

    /// First the other one, then this one.
    pub fn after(self, first: Self) -> Self {
        let ([a, b, c, d], [e, f, g, h]) = (self.turn, first.turn);
        let [x, y] = self.place([first.shift[0], first.shift[1]]);
        Self { turn: [a * e + b * g, a * f + b * h, c * e + d * g, c * f + d * h], shift: [x, y, 0.0, 0.0] }
    }

    pub fn place(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [a, b, c, d] = self.turn;
        [a * x + b * y + self.shift[0], c * x + d * y + self.shift[1]]
    }
}

/// Turns the console's picture against the clock, and enlarges it so that the ribbon still goes from edge to edge.
pub(crate) fn spun(angle: f32, aspect: f32) -> Placement {
    let (sin, cos) = angle.sin_cos();
    // Half the width and height that the output shows of the console's picture, in heights of it.
    let (wide, high) = (aspect.min(ASPECT), (ASPECT / aspect).min(1.0));
    let scale = ((wide * cos.abs() + high * sin.abs()) / ASPECT).max(1.0);
    Placement { turn: [scale * cos, -scale * sin / ASPECT, scale * sin * ASPECT, scale * cos], shift: [0.0; 4] }
}

/// From the upright picture to the output: a 2 x 2 matrix for clip positions.
pub(crate) fn rotation(settings: &Settings) -> Vec4 {
    match settings.quarter_turns() {
        0 => [1.0, 0.0, 0.0, 1.0],
        1 => [0.0, 1.0, -1.0, 0.0],
        2 => [-1.0, 0.0, 0.0, -1.0],
        _ => [0.0, -1.0, 1.0, 0.0],
    }
}

/// [`placement`] for what is drawn straight onto a rotated output.
pub(crate) fn placement_rotated(settings: &Settings, upright: (u32, u32)) -> Placement {
    let Placement { turn: [a, b, c, d], shift: [x, y, ..] } = placement(settings, upright);
    let [e, f, g, h] = rotation(settings);
    Placement {
        turn: [e * a + f * c, e * b + f * d, g * a + h * c, g * b + h * d],
        shift: [e * x + f * y, g * x + h * y, 0.0, 0.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn the_projection_has_the_known_scale() {
        // ps3waves (https://github.com/aaslam12/ps3waves) read these two values from a captured frame, see its notes.
        let matrix = view_projection();
        assert!(close(matrix[1][1], 2.005_69) && close(matrix[0][0], 1.128_2), "{matrix:?}");
        let [x, y, z, w] = transform(&matrix, [0.0, 0.0, 2.0 - NEAR]);
        assert!(close(x, 0.0) && close(y, 0.0) && close(z, -NEAR) && close(w, NEAR), "{z} {w}");
    }

    #[test]
    fn the_console_picture_stays_unchanged_on_its_own_screen() {
        let Placement { turn, shift } = placement(&Settings::default(), (1920, 1080));
        assert!(turn.iter().zip([1.0, 0.0, 0.0, 1.0]).all(|(a, b)| close(*a, b)), "{turn:?}");
        assert_eq!(shift, [0.0; 4]);
    }

    #[test]
    fn shapes_stay_undistorted_on_any_screen() {
        let settings = Settings { wave_tilt: 30.0, wave_scale: 1.3, ..Settings::default() };
        for (width, height) in [(1920, 1080), (3440, 1440), (1200, 1920), (1024, 768)] {
            let turn = placement(&settings, (width, height)).turn;
            // Two perpendicular steps of equal length on the console's screen, measured in output pixels.
            let pixels = |x: f32, y: f32| {
                let (x, y) = (x / ASPECT, y);
                [(turn[0] * x + turn[1] * y) * width as f32, (turn[2] * x + turn[3] * y) * height as f32]
            };
            let (a, b) = (pixels(1.0, 0.0), pixels(0.0, 1.0));
            let length = |v: [f32; 2]| v[0].hypot(v[1]);
            assert!((length(a) / length(b) - 1.0).abs() < 1e-3, "{width}x{height}: {a:?} {b:?}");
            assert!((a[0] * b[0] + a[1] * b[1]).abs() < 1e-3 * length(a) * length(b), "{width}x{height}");
        }
    }

    #[test]
    fn a_rotated_picture_keeps_its_parts_together() {
        for (rotation_index, right, up) in [
            (0, [1.0, 0.0], [0.0, 1.0]),
            (1, [0.0, -1.0], [1.0, 0.0]),
            (2, [-1.0, 0.0], [0.0, -1.0]),
            (3, [0.0, 1.0], [-1.0, 0.0]),
        ] {
            let settings = Settings { rotation: rotation_index, ..Settings::default() };
            let turn = placement_rotated(&settings, (1920, 1080)).turn;
            assert!(close(turn[0], right[0]) && close(turn[2], right[1]), "{rotation_index}: {turn:?}");
            assert!(close(turn[1], up[0]) && close(turn[3], up[1]), "{rotation_index}: {turn:?}");
        }
    }

    #[test]
    fn a_spinning_wave_keeps_its_middle_and_reaches_the_edges() {
        for aspect in [ASPECT, 21.0 / 9.0, 9.0 / 16.0, 4.0 / 3.0] {
            for step in 0..24 {
                let spun = spun(step as f32 * 0.3, aspect).around([0.0, 0.2], [0.0, 0.1]);
                let [x, y] = spun.place([0.0, 0.2]);
                assert!(close(x, 0.0) && close(y, 0.1));
                // The ends, in heights of the console's picture, seen along the ribbon. No corner may be beyond.
                let [x, y] = spun.place([1.0, 0.2]);
                let end = [x * ASPECT, y - 0.1];
                let length = end[0].hypot(end[1]);
                let (wide, high) = (aspect.min(ASPECT), (ASPECT / aspect).min(1.0));
                assert!((wide * end[0].abs() + high * end[1].abs()) / length <= length + 1e-4, "{aspect} {step}");
            }
        }
        let rest = spun(0.0, ASPECT);
        assert_eq!(rest, Placement { turn: [1.0, -0.0, 0.0, 1.0], shift: [0.0; 4] });
        let other = placement(&Settings { wave_tilt: 20.0, wave_offset: 0.3, ..Settings::default() }, (1920, 1200));
        let both = other.after(rest.around([0.0, 0.3], [0.0, 0.3]));
        assert!(
            both.turn.iter().chain(&both.shift).zip(other.turn.iter().chain(&other.shift)).all(|(a, b)| close(*a, *b))
        );
    }
}
