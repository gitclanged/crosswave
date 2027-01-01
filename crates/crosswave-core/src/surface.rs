//! The wave's surface: the cloth bent by an animated lattice, smoothed by a B-spline.
//!
//! Described in `docs/reverse-engineering/wave-surface.md`.

use std::sync::LazyLock;

#[cfg(doc)]
use crate::cloth::Cloth;
use crate::cloth::{NODES, POINTS, Vec3};
use crate::params::Line;

/// Size of the lattice, x first.
pub const LATTICE: [usize; 3] = [8, 4, 4];
/// Lattice points, with x changing fastest.
pub const LATTICE_POINTS: usize = LATTICE[0] * LATTICE[1] * LATTICE[2];
/// Vertices per side of the mesh.
pub const MESH: usize = 128;
/// Mesh vertices per span of the control net.
const PER_SPAN: usize = MESH / 16;

/// The travelling wave: how far each lattice point is displaced at the cloth's [`lattice_times`](Cloth::lattice_times).
pub fn lattice((time, old_time, old_weight): (f32, f32, f32)) -> [Vec3; LATTICE_POINTS] {
    std::array::from_fn(|index| {
        let u = (index % LATTICE[0]) as f32 / LATTICE[0] as f32;
        let w = (index / (LATTICE[0] * LATTICE[1])) as f32 / LATTICE[2] as f32;
        let mut height = displacement(u, w, time);
        if old_weight > 0.0 {
            height += (displacement(u, w, old_time) - height) * old_weight;
        }
        [0.2 * u + 1.3 * u * u - 0.15, height, 0.0]
    })
}

/// Vertical displacement at `u` along and `w` across the wave.
#[expect(clippy::approx_constant, reason = "the console uses 6.28, not a full turn")]
fn displacement(u: f32, w: f32, time: f32) -> f32 {
    let travel = 0.24
        * (1.0 + (u - 0.5).tanh())
        * (3.0 + (2.0 * time).sin())
        * (-1e-4 * time).exp()
        * (7.85 * u - 2.5 * time - 1.25).sin();
    let bump = u - ((0.1 * time).sin() + 0.2) / 1.2;
    travel + 0.5 * (0.25 * time).sin() + (-50.0 * bump * bump).exp() + 0.125 * (time - 6.28 * w).sin()
}

/// Bends the cloth's control points with the lattice. `lattice` comes from [`lattice`].
pub fn bend(cloth: &[Vec3; NODES], lattice: &[Vec3; LATTICE_POINTS], line: &Line) -> [Vec3; NODES] {
    let scale1 = [line.scale1_x, line.scale1_y, line.scale1_z];
    let scale2 = [line.scale2_x, line.scale2_y, line.scale2_z];
    let offset = [line.offset_x, line.offset_y, line.offset_z];
    let lattice: [Vec3; LATTICE_POINTS] =
        std::array::from_fn(|i| std::array::from_fn(|k| lattice[i][k] * scale1[k] + offset[k]));

    cloth.map(|point| {
        let local: Vec3 = std::array::from_fn(|k| (point[k] - offset[k]) / scale1[k]);
        let mut first = [0; 3];
        let mut weights = [[0.0; 4]; 3];
        for axis in 0..3 {
            let cell = local[axis].clamp(0.0, 0.998_999_95) * LATTICE[axis] as f32;
            first[axis] = cell as usize;
            weights[axis] = spline(cell.fract());
        }
        // The outermost points repeat: once below the lattice and twice above it.
        let tap = |axis: usize, i: usize| (first[axis] + i).saturating_sub(1).min(LATTICE[axis] - 1);
        let mut moved = local;
        for (z, wz) in weights[2].iter().enumerate() {
            for (y, wy) in weights[1].iter().enumerate() {
                let row = LATTICE[0] * (tap(1, y) + LATTICE[1] * tap(2, z));
                for (x, wx) in weights[0].iter().enumerate() {
                    let (weight, control) = (wx * wy * wz, lattice[row + tap(0, x)]);
                    for k in 0..3 {
                        moved[k] += weight * control[k];
                    }
                }
            }
        }
        std::array::from_fn(|k| moved[k] * scale2[k])
    })
}

/// A point of the mesh. Columns run along the strands of the cloth, rows across them.
pub fn vertex(net: &[Vec3; NODES], column: usize, row: usize) -> Vec3 {
    static WEIGHTS: LazyLock<[[f32; 4]; PER_SPAN]> =
        LazyLock::new(|| std::array::from_fn(|i| spline(i as f32 * 16.0 / (MESH - 1) as f32)));
    let (along, across) = (WEIGHTS[column % PER_SPAN], WEIGHTS[row % PER_SPAN]);
    let first = row / PER_SPAN * POINTS + column / PER_SPAN;
    let mut out = [0.0; 3];
    for (i, across) in across.iter().enumerate() {
        for (j, along) in along.iter().enumerate() {
            let (weight, control) = (across * along, net[first + i * POINTS + j]);
            for k in 0..3 {
                out[k] += weight * control[k];
            }
        }
    }
    out
}

/// Weights of a uniform cubic B-spline.
pub fn spline(t: f32) -> [f32; 4] {
    let (s, t2) = (1.0 - t, t * t);
    let t3 = t2 * t;
    [s * s * s / 6.0, (4.0 - 6.0 * t2 + 3.0 * t3) / 6.0, (1.0 + 3.0 * (t + t2 - t3)) / 6.0, t3 / 6.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up, none is the console's.
    const LINE: Line = Line {
        scale1_x: 4.6,
        scale1_y: 1.1,
        scale1_z: 0.9,
        scale2_x: 1.6,
        scale2_y: 0.8,
        scale2_z: 2.1,
        offset_x: 0.1,
        offset_y: -0.2,
        offset_z: 0.05,
        ..Line::ZERO
    };

    /// The expected values come from `tools/re/spu/surface_ref.py`, run with the same made-up input. It is written
    /// separately from this module, and for the same input it gives what the console's program gives, byte for byte.
    /// That program divides with a 12-bit reciprocal estimate, hence the tolerance.
    #[test]
    fn matches_the_reference() {
        let cloth = std::array::from_fn(|i| {
            let (strand, point) = ((i / POINTS) as f32, (i % POINTS) as f32);
            [5.4 - 0.3 * point, 0.05 * strand + 0.02 * point, 0.3 - 0.04 * strand]
        });
        let lattice = std::array::from_fn(|i| {
            let i = i as f32;
            [0.1 * (0.7 * i).sin(), 0.2 * (0.3 * i).cos(), 0.15 * (1.1 * i).sin()]
        });
        let net = bend(&cloth, &lattice, &LINE);
        for (node, want) in EXPECTED_NET {
            assert!(net[node].iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4), "{:?} not {want:?}", net[node]);
        }
        for ((column, row), want) in EXPECTED_MESH {
            let got = vertex(&net, column, row);
            assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4), "{got:?} not {want:?}");
        }
    }

    const EXPECTED_NET: [(usize, Vec3); 4] = [
        (0, [2.236359, -0.002780, 0.712214]),
        (100, [1.529597, 0.268293, 0.193054]),
        (200, [1.252744, 0.449244, -0.349039]),
        (360, [-0.309668, 0.972533, -0.814451]),
    ];
    const EXPECTED_MESH: [((usize, usize), Vec3); 4] = [
        ((0, 0), [2.129346, 0.037316, 0.634147]),
        ((33, 70), [1.710688, 0.356613, -0.127635]),
        ((127, 5), [0.341074, 0.276896, 0.521066]),
        ((90, 127), [0.648762, 0.760264, -1.024764]),
    ];
}
