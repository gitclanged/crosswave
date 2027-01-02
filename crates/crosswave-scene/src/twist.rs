//! A turn about the long axis of the cloth, after the sound, before spin and tilt.

use crosswave_core::cloth::Vec3;
use crosswave_core::surface::MESH;

use crate::pass::Vec4;

/// The first half of the slider opens the cloth. Past that the turns get tighter and wider.
pub(crate) fn blend(strength: f32) -> f32 {
    strength.min(1.).sqrt()
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Twist {
    pub shape: Vec4,
    pub phase: Vec4,
}

impl Twist {
    pub fn new(strength: f32, seconds: f64) -> Self {
        if strength == 0. {
            return Self::default();
        }
        // Reduce each phase separately in double precision. Even after weeks the ribbon can
        // still move by a fraction of a step, and the different journeys never restart together.
        let phase = |rate: f64| ((rate * seconds) % std::f64::consts::TAU) as f32;
        let roll = 2.65 + phase(0.119) + 0.62 * phase(0.0431).sin();
        Self {
            shape: [blend(strength), 3.2 + 2.25 * strength, 0.385 + 0.07 * strength, 0.14 + 0.02 * strength],
            phase: [roll, 1.22 + phase(-0.0713), 1.15 + phase(0.0497), 2.35 + phase(-0.0271)],
        }
    }

    /// The same point as in `glue/twist.glsl`. X, Y and camera distance, before division by W.
    pub fn place(self, [x, y, w]: Vec3, column: usize, row: usize) -> Vec3 {
        let [amount, pitch, width, height] = self.shape;
        if amount == 0. {
            return [x, y, w];
        }
        let [roll, travel, drift, slow] = self.phase;
        // Use distance along the strand, so its small sideways movements cannot hurry a turn.
        let along = 1.5 - 3. * (column as f32 / (MESH - 1) as f32);
        let across = row as f32 / (MESH - 1) as f32 - 0.5;
        let bow = (2.73 * along + drift).sin();
        let (sin, cos) = (pitch * along + roll + 0.74 * bow).sin_cos();
        let axis = height * ((6.97 * along + travel + 0.97 * bow).sin() + 0.61 * (3.36 * along + slow).sin());
        // The cloth hangs about 5% of the screen below center, some 8.4 units from the eye.
        // Leave space between strands there so an edge can open into a broad face.
        let up = 0.44 * (y + 0.84);
        let depth = 0.44 * (w - 8.4) + 8.4 * width * across;
        let end = 6. * (6. * amount).min(1.) * along * (along.abs() - 0.9).max(0.).powi(2);
        [
            x + 0.64 * amount * (8.4 * along - x) + end,
            y + amount * (8.4 * (axis - 0.059) + cos * up + sin * depth - y),
            w + amount * (8.4 + cos * depth - sin * up - w),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scene, View, pass::Language};
    use crosswave_core::{clock::LocalTime, settings::Settings, surface};

    #[test]
    fn zero_keeps_every_bit_even_after_a_long_run() {
        let twist = Twist::new(0., 1e8);
        assert_eq!(twist.shape, [0.; 4]);
        assert_eq!(twist.phase, [0.; 4]);
        for v in [[-0., 0.1, 8.], [2., -0., 6.], [-6., 1., 11.]] {
            for i in [0, 63, 127] {
                assert_eq!(twist.place(v, i, 43).map(f32::to_bits), v.map(f32::to_bits));
            }
        }
    }

    #[test]
    fn ten_minutes_of_loops_on_a_phone_leave_room_for_the_clock() {
        let Some(file) = std::env::var_os("CROSSWAVE_PACK") else {
            eprintln!("Set CROSSWAVE_PACK to check the outline of the twisted cloth.");
            return;
        };
        let assets = crosswave_assets::Assets::from_bytes(&std::fs::read(file).unwrap()).unwrap();
        let mut scene = Scene::new(&assets, Language::Glsl).unwrap();
        let settings = Settings { tall_fill: 1., wave_twist: 1., sparkles_enabled: false, ..Settings::default() };
        scene.set_settings(&settings);
        let view = View { output: 0, width: 1080, height: 2376, settings: &settings };
        let noon = LocalTime::new(2027, 1, 1, 12.);
        scene.advance(0., noon);
        let mut heights = Vec::new();
        let mut clear = 0;
        for second in 0..=600 {
            let fit = scene.framing(&view, &scene.look());
            let twist = scene.twist();
            let data = scene.projected(&scene.look().line);
            let net = std::array::from_fn(|i| [data[i][0], data[i][1], data[i][3]]);
            let (mut low, mut high) = (1_f32, -1_f32);
            for column in 0..MESH {
                for row in (0..MESH).step_by(8).chain([MESH - 1]) {
                    let point = surface::vertex(&net, column, row);
                    let [x, y, w] = twist.place(point, column, row);
                    let [x, y] = fit.bend(fit.base.place([x / w, y / w]));
                    assert!(w > 0. && x.is_finite() && y.is_finite());
                    if x.abs() <= 1. {
                        assert!(column > 0 && column < MESH - 1, "visible end at {second} s");
                        low = low.min(y);
                        high = high.max(y);
                    }
                }
            }
            assert!(low > -1. && high < 1. && high > low, "{second} s: {low}..{high}");
            clear += usize::from(high <= 0.64);
            heights.push(0.5 * (high - low));
            scene.advance(1., noon);
        }
        heights.sort_by(f32::total_cmp);
        assert!(clear > 9 * heights.len() / 10, "{clear} clear frames");
        assert!((0.45..0.60).contains(&heights[300]), "median height {}", heights[300]);
        assert!(heights[540] - heights[60] > 0.08, "the loops hardly change height");
    }

    #[test]
    fn webgl_turns_the_same_points_and_tangents_as_the_cloth() {
        use std::{fs, process::Command};
        let Some(browser) = std::env::var_os("CROSSWAVE_WEBGL_BROWSER") else {
            eprintln!("Set CROSSWAVE_WEBGL_BROWSER to compare the twisted vertices with Rust.");
            return;
        };
        let mut cases = Vec::new();
        for (strength, time) in [(0., 0.), (0.5, 23.), (1., 300.), (1.75, 1e7), (2., 610.5)] {
            let twist = Twist::new(strength, time);
            for (column, row) in [(4, 3), (30, 35), (62, 64), (84, 108), (125, 99)] {
                // Independent central differences, a spline span being eight mesh steps.
                let at = |c: usize, r: usize| [10. - 0.16 * c as f32, 0.01 * r as f32, 7. + 0.02 * r as f32];
                let point = |c, r| twist.place(at(c, r), c, r);
                let along = [column - 2, column - 1, column + 1, column + 2].map(|c| point(c, row));
                let across = [row - 2, row - 1, row + 1, row + 2].map(|r| point(column, r));
                let slope = |[a, b, c, d]: [Vec3; 4]| -> Vec3 {
                    std::array::from_fn(|i| (8. / 12.) * (8. * (c[i] - b[i]) + a[i] - d[i]))
                };
                cases.push(format!(
                    "[{:?},{:?},[{row},{column}],{:?},{:?},{:?},{:?}]",
                    twist.shape,
                    twist.phase,
                    at(column, row),
                    point(column, row),
                    slope(along),
                    slope(across)
                ));
            }
        }
        let html = include_str!("../tests/twist.html")
            .replace("/*GLUE*/", include_str!("glue/twist.glsl"))
            .replace("/*CASES*/", &cases.join(","));
        let dir = std::env::temp_dir().join(format!("crosswave-twist-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("test.html");
        fs::write(&path, html).unwrap();
        let output = Command::new(browser)
            .args([
                "--headless",
                "--no-first-run",
                "--disable-background-networking",
                "--use-angle=swiftshader",
                "--enable-unsafe-swiftshader",
                "--dump-dom",
            ])
            .arg(format!("--user-data-dir={}", dir.join("profile").display()))
            .arg(path)
            .output();
        let _ = fs::remove_dir_all(dir);
        let output = output.unwrap();
        let dom = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && dom.contains("<body>PASS"),
            "{dom} {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
