//! The sparkles: born where the wave moves, carried by drag, gravity and a random push.
//!
//! Described in `docs/reverse-engineering/particles.md`.

use std::f32::consts::{PI, TAU};

use crate::cloth::Vec3;
use crate::noise::Noise;
use crate::params::Dust;

/// Vertices per side of the wave's mesh, where sparkles are born.
pub const GRID: usize = 128;
/// Simulation steps per second.
pub const STEP_RATE: f32 = 60.0;

const CAPACITY: usize = 2048;
/// A sparkle dies when its age reaches this.
const DEATH_AGE: f32 = 0.99999;
/// Sparkles outside this box are removed.
pub const BOUNDS: [Vec3; 2] = [[-10.0, -10.0, -12.0], [10.0, 10.0, 7.0]];
/// The random pushes restart from these every step.
const PUSH_SEEDS: [u32; 3] = [0x9875_6161, 0x2132_4889, 0x8218_1158];

#[derive(Clone, Debug)]
pub struct Sparkle {
    pub position: Vec3,
    pub velocity: Vec3,
    /// From 0 at birth to 1 at death.
    pub age: f32,
    pub rotation: [f32; 4],
    /// Where it was born.
    origin: Vec3,
    aging: f32,
}

impl Sparkle {
    /// Opacity over the lifetime: a quick fade in and a slower fade out.
    pub fn fade(&self) -> f32 {
        50.0 * self.age.min(0.02) * (1.0 - (self.age - 0.94).max(0.0) / 0.06)
    }

    /// Position and velocity with the way since birth stretched by `spread`. 1 is where the sparkle really is.
    /// `growth`: how fast `spread` changes, per second of the console's time.
    pub fn scattered(&self, spread: f32, growth: f32) -> (Vec3, Vec3) {
        if spread == 1.0 && growth == 0.0 {
            return (self.position, self.velocity);
        }
        let way = sub(self.position, self.origin);
        (
            std::array::from_fn(|i| self.origin[i] + spread * way[i]),
            std::array::from_fn(|i| spread * self.velocity[i] + growth * way[i]),
        )
    }
}

#[derive(Clone, Debug)]
pub struct Sparkles {
    slots: Vec<Option<Sparkle>>,
    /// Free slots, most recently freed last.
    free: Vec<u32>,
    /// The orientation that the next owner of a slot inherits.
    rotations: Vec<[f32; 4]>,
    /// Grid vertices chosen in the last step, with their positions then.
    chosen: Vec<(Vec3, usize, usize)>,
    streak: Streak,
    noise: Noise,
    steps: u64,
}

/// A row of births that runs across the grid.
#[derive(Clone, Debug, Default)]
struct Streak {
    left: i32,
    column: usize,
    row: usize,
}

impl Default for Sparkles {
    fn default() -> Self {
        let mut sparkles = Self {
            slots: Vec::new(),
            free: Vec::new(),
            rotations: Vec::new(),
            chosen: Vec::new(),
            streak: Streak::default(),
            noise: Noise::default(),
            steps: 0,
        };
        sparkles.resize(CAPACITY);
        sparkles
    }
}

impl Sparkles {
    pub fn iter(&self) -> impl Iterator<Item = &Sparkle> {
        self.slots.iter().flatten()
    }

    /// The sparkles to draw for `amount` times the usual number, each with its slot in the pool.
    ///
    /// Below 1 this leaves out slots all over the pool. A smaller pool would not do: its sparkles move faster, because
    /// the same random push hits them for longer.
    pub fn shown(&self, amount: f32) -> impl Iterator<Item = (usize, &Sparkle)> {
        const GOLDEN_RATIO: f32 = 0.618_034;
        let keep = move |slot: usize| amount >= 1.0 || (slot as f32 * GOLDEN_RATIO).fract() < amount;
        let slots = self.slots.iter().enumerate().filter(move |(slot, _)| keep(*slot));
        slots.filter_map(|(slot, sparkle)| Some((slot, sparkle.as_ref()?)))
    }

    /// How much larger than usual the sparkles of a slot are. With `variety` 1, most are half as large and a few are
    /// four times as large. 0 makes all alike.
    pub fn size(slot: usize, variety: f32) -> f32 {
        if variety == 0.0 {
            return 1.0;
        }
        // Independent of the choice in `shown`, so that few sparkles are as mixed as many.
        const PLASTIC_RATIO: f32 = 0.754_877_7;
        let share = (slot as f32 * PLASTIC_RATIO).fract();
        (variety * (3.0 * share.powi(3) - 1.0)).exp2()
    }

    /// Gives the pool exactly `capacity` slots. Sparkles in slots beyond that disappear.
    fn resize(&mut self, capacity: usize) {
        if capacity < self.slots.len() {
            self.slots.truncate(capacity);
            self.rotations.truncate(capacity);
            self.free.retain(|&slot| (slot as usize) < capacity);
        }
        for slot in self.slots.len()..capacity {
            self.slots.push(None);
            self.rotations.push([0.0, 0.0, 0.0, 1.0]);
            self.free.push(slot as u32);
        }
    }

    /// Advances by 1/60 s of console time.
    ///
    /// `surface(column, row)` is the world position of a mesh vertex now. `view` points from the scene to the camera.
    /// `amount` multiplies the number of births. Like on the console, a surface at rest throws nothing off, unless
    /// `always` is set. `shown` is where the picture shows a vertex, if that is somewhere else. Sparkles begin there, but
    /// fly off as the surface itself moves.
    pub fn step(
        &mut self,
        dust: &Dust,
        amount: f32,
        always: bool,
        view: Vec3,
        surface: &impl Fn(usize, usize) -> Vec3,
        shown: &impl Fn(usize, usize) -> Option<Vec3>,
    ) {
        self.steps += 1;
        self.resize((CAPACITY as f32 * amount.max(1.0)) as usize);
        let chosen = self.choose(dust, amount, surface);
        self.turn(dust, chosen, always, view, surface, shown);
    }

    /// Like [`step`](Self::step), but with exactly `births` sparkles that fly off the peaks of the surface.
    ///
    /// `surface` also says how high a place is.
    pub fn throw(
        &mut self,
        dust: &Dust,
        births: usize,
        view: Vec3,
        surface: &impl Fn(usize, usize) -> (Vec3, f32),
        shown: &impl Fn(usize, usize) -> Option<Vec3>,
    ) {
        /// Of so many places, the highest one is taken.
        const TRIES: usize = 4;
        let noise = &mut self.noise;
        let mut place = || (noise.unit() * (GRID - 1) as f32) as usize;
        let chosen = (0..births.min(self.slots.len())).filter_map(|_| {
            let places = [(); TRIES].map(|()| {
                let (column, row) = (place(), place());
                (surface(column, row), column, row)
            });
            let highest = places.into_iter().max_by(|a, b| a.0.1.total_cmp(&b.0.1))?;
            Some((highest.0.0, highest.1, highest.2))
        });
        let chosen = chosen.collect();
        self.turn(dust, chosen, false, view, &|column, row| surface(column, row).0, shown);
    }

    /// The most that there can be.
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Whether there is nothing to draw now or after the next step.
    pub fn is_empty(&self) -> bool {
        self.chosen.is_empty() && self.free.len() == self.slots.len()
    }

    /// Launches what the last step has chosen and moves everything on.
    fn turn(
        &mut self,
        dust: &Dust,
        chosen: Vec<(Vec3, usize, usize)>,
        always: bool,
        view: Vec3,
        surface: &impl Fn(usize, usize) -> Vec3,
        shown: &impl Fn(usize, usize) -> Option<Vec3>,
    ) {
        for (then, column, row) in std::mem::replace(&mut self.chosen, chosen) {
            if let Some(mut sparkle) = self.launch(dust, always, view, then, surface(column, row))
                && let Some(slot) = self.free.pop()
            {
                sparkle.rotation = self.rotations[slot as usize];
                if let Some(place) = shown(column, row) {
                    (sparkle.position, sparkle.origin) = (place, place);
                }
                self.slots[slot as usize] = Some(sparkle);
            }
        }
        self.animate(dust);
    }

    fn choose(
        &mut self,
        dust: &Dust,
        amount: f32,
        surface: &impl Fn(usize, usize) -> Vec3,
    ) -> Vec<(Vec3, usize, usize)> {
        let noise = &mut self.noise;
        let place = |noise: &mut Noise| (noise.unit() * (GRID - 1) as f32) as usize;
        let mut chosen = Vec::new();
        if noise.unit() < dust.emit_prob {
            // The number comes from the firmware, so it must not be trusted.
            let births = (dust.emit_per_frame.trunc() * amount) as usize;
            for _ in 0..births.min(self.slots.len()) {
                let (column, row) = (place(noise), place(noise));
                chosen.push((surface(column, row), column, row));
            }
        }
        let streak = &mut self.streak;
        if streak.left == 0 {
            if noise.unit() < 0.06 {
                streak.column = place(noise);
                streak.row = place(noise);
                streak.left = (noise.signed() * 80.0) as i32 + 100;
            }
        } else if self.steps.is_multiple_of(2) {
            if streak.column < GRID {
                if amount > 0.0 {
                    chosen.push((surface(streak.column, streak.row), streak.column, streak.row));
                }
                streak.column += 1;
                streak.left -= 1;
            } else {
                streak.left = 0;
            }
        }
        chosen
    }

    /// A sparkle thrown off a point that moved from `then` to `now`.
    fn launch(&mut self, dust: &Dust, always: bool, view: Vec3, then: Vec3, now: Vec3) -> Option<Sparkle> {
        const AT_REST: f32 = 1e-4;
        let noise = &mut self.noise;
        let mut motion = scale(sub(now, then), 1.0 / dust.delta_time);
        if always && length(motion) < AT_REST {
            motion = std::array::from_fn(|_| 0.01 * noise.signed());
        }
        let speed = length(motion);
        if speed < AT_REST {
            return None;
        }
        let flip = if noise.unit() < dust.emit_neg_prob { -1.0 } else { 1.0 };
        let along = scale(motion, flip / speed);
        let [x, y, z] = along;
        let sides = [[0.0, z, -y], [-z, 0.0, x], [y, -x, 0.0]];
        let side = sides.into_iter().max_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b)))?;
        let side = scale(side, 1.0 / length(side));
        let other = cross(along, side);

        let (sin_tilt, cos_tilt) = (noise.unit() * dust.emit_cone_angle * PI / 180.0).sin_cos();
        let (sin_turn, cos_turn) = (noise.unit() * TAU).sin_cos();
        let mut direction: Vec3 =
            std::array::from_fn(|i| sin_tilt * (cos_turn * side[i] + sin_turn * other[i]) + cos_tilt * along[i]);
        let depth = dot(direction, view) * (dust.emit_vel_zscale - 1.0);
        direction = std::array::from_fn(|i| direction[i] + depth * view[i]);

        let launch = (speed * dust.emit_vel_mul * (1.0 + dust.emit_vel_var * noise.signed())).sqrt();
        let aging = (dust.aging_speed * (1.0 + dust.aging_variance * noise.signed())).max(0.001);
        Some(Sparkle {
            position: now,
            velocity: scale(direction, launch.max(dust.emit_vel_min)),
            age: 0.0,
            rotation: [0.0, 0.0, 0.0, 1.0],
            origin: now,
            aging,
        })
    }

    fn animate(&mut self, dust: &Dust) {
        let wind = [dust.wind_x, dust.wind_y, dust.wind_z];
        let wind_speed = length(wind);
        let mut force = if wind_speed < 1e-4 { [0.0; 3] } else { scale(wind, dust.wind_scale / wind_speed) };
        force[1] += dust.gravity;
        let (dt, turn) = (dust.delta_time, 0.5 * dust.spin_time_scale / STEP_RATE);

        let mut seeds = PUSH_SEEDS;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let Some(s) = slot else { continue };
            for i in 0..3 {
                seeds[i] = seeds[i].wrapping_mul(16_807);
                let push = f32::from_bits(seeds[i] >> 9 | 0x4000_0000) - 3.0;
                let acceleration = push * dust.brownian_scale + force[i] - dust.friction * s.velocity[i];
                s.velocity[i] += dt * acceleration;
                s.position[i] += dt * s.velocity[i];
            }
            s.age += s.aging;
            s.rotation = spin(s.rotation, s.age * TAU, turn);
            let inside = (0..3).all(|i| (BOUNDS[0][i]..=BOUNDS[1][i]).contains(&s.position[i]));
            if s.age >= DEATH_AGE || !inside {
                self.rotations[index] = s.rotation;
                self.free.push(index as u32);
                *slot = None;
            }
        }
    }
}

/// One step of turning the quaternion `q` around an axis that wanders with age.
fn spin(q: [f32; 4], angle: f32, h: f32) -> [f32; 4] {
    let axis = [(0.37 * angle).sin(), (0.17 * angle).cos(), (0.31 * angle).cos()];
    let v = [q[0], q[1], q[2]];
    let turn = cross(axis, v);
    let mut out = [0.0; 4];
    for i in 0..3 {
        out[i] = q[i] + h * (axis[i] * q[3] + turn[i]);
    }
    out[3] = q[3] - h * dot(axis, v);
    let length = out.iter().map(|c| c * c).sum::<f32>().sqrt();
    out.map(|c| c / length)
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn scale(v: Vec3, by: f32) -> Vec3 {
    v.map(|c| c * by)
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(v: Vec3) -> f32 {
    dot(v, v).sqrt()
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAYS: fn(usize, usize) -> Option<Vec3> = |_, _| None;

    /// Made up, none is the console's. Most are of a similar size, so that the pool fills and empties as it does there.
    /// The gravity is much stronger, because the test would not notice a weak one.
    const DUST: Dust = Dust {
        emit_vel_min: 0.12,
        emit_vel_mul: 0.22,
        emit_vel_var: 0.35,
        emit_cone_angle: 45.0,
        emit_neg_prob: 0.24,
        emit_per_frame: 14.6,
        emit_prob: 0.5,
        aging_speed: 0.0031,
        aging_variance: 0.45,
        friction: 0.042,
        spin_time_scale: 2.3,
        delta_time: 0.0095,
        gravity: -0.02,
        brownian_scale: 0.26,
        ..Dust::ZERO
    };

    /// A made-up moving sheet.
    fn sheet(step: u32) -> impl Fn(usize, usize) -> Vec3 {
        let t = f64::from(step) / 60.0;
        move |i, j| {
            let x = i as f64 / 127.0 * 12.0 - 6.0;
            let z = j as f64 / 127.0 * 3.0 - 1.5;
            [
                (x + 0.03 * (0.5 * t + z).sin()) as f32,
                (0.6 * (0.7 * x + 0.35 * t + 0.4 * z).sin()) as f32,
                (z + 0.1 * (0.6 * x + 0.4 * t).cos()) as f32,
            ]
        }
    }

    #[track_caller]
    fn assert_near(got: &[f32], want: &[f32], tolerance: f32) {
        assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() <= tolerance), "{got:?} instead of {want:?}");
    }

    /// The expected values come from `tools/re/particles/refsim.py`, run with `DUST` and `sheet`. It is written
    /// separately from this module and was checked against the console's programs.
    #[test]
    fn steps_match_the_reference() {
        let mut sparkles = Sparkles::default();
        for step in 1..=240 {
            sparkles.step(&DUST, 1.0, false, [0.0, 0.0, 1.0], &sheet(step), &STAYS);
            if step == 60 {
                assert_eq!(sparkles.iter().count(), 389);
                let s = sparkles.iter().nth(129).unwrap();
                assert_near(&s.position, &[3.41881, 0.56406, -1.4739], 2e-4);
                assert_near(&s.velocity, &[-0.0165, 0.18089, 0.00129], 2e-4);
                assert_near(&s.rotation, &[0.0513, 0.4045, 0.4171, 0.8123], 2e-4);
                assert_near(&[s.age, s.fade()], &[0.10217, 1.0], 1e-4);
                // One sparkle does not show every setting. The mean over all of them does.
                let mean = |part: &dyn Fn(&Sparkle) -> f32| sparkles.iter().map(part).sum::<f32>() / 389.0;
                assert_near(&[mean(&|s| s.velocity[1]), mean(&|s| length(s.velocity))], &[-0.037487, 0.210712], 1e-5);
            }
        }
        assert_eq!(sparkles.iter().count(), 1603);
        let s = sparkles.iter().last().unwrap();
        assert_near(&s.position, &[3.94044, -0.27566, -1.38184], 1e-3);
        // Still fading in.
        assert_near(&[s.age, s.fade()], &[0.01812, 0.9062], 1e-4);
    }

    #[test]
    fn amount_changes_how_many_there_are() {
        let count = |amount| {
            let mut sparkles = Sparkles::default();
            for step in 1..=400 {
                sparkles.step(&DUST, amount, false, [0.0, 0.0, 1.0], &sheet(step), &STAYS);
            }
            sparkles.iter().count()
        };
        assert_eq!(count(0.0), 0);
        let (few, usual, many) = (count(0.25), count(1.0), count(4.0));
        // The usual amount already fills the original's 2048 slots, so the ratios stay below 4.
        assert!(few * 2 < usual && usual * 3 < many, "{few} {usual} {many}");
    }

    #[test]
    fn a_small_amount_shows_a_few_sparkles_of_all_sizes() {
        let mut sparkles = Sparkles::default();
        for step in 1..=300 {
            sparkles.step(&DUST, 1.0, false, [0.0, 0.0, 1.0], &sheet(step), &STAYS);
        }
        let shown = |amount| sparkles.shown(amount).count();
        assert_eq!(shown(0.0), 0);
        assert!((10..40).contains(&shown(0.01)), "{}", shown(0.01));
        assert!((1..6).contains(&shown(0.001)), "{}", shown(0.001));
        let sizes: Vec<f32> = sparkles.shown(0.02).map(|(slot, _)| Sparkles::size(slot, 1.0)).collect();
        assert!(sizes.iter().any(|&s| s < 0.6) && sizes.iter().any(|&s| s > 2.0), "{sizes:?}");
        assert!((0..CAPACITY).all(|slot| Sparkles::size(slot, 0.0) == 1.0));
        assert!((0..CAPACITY).all(|slot| (0.5..=4.0).contains(&Sparkles::size(slot, 1.0))));
    }

    #[test]
    fn spread_moves_sparkles_away_from_their_birthplace() {
        let mut sparkles = Sparkles::default();
        for step in 1..=300 {
            sparkles.step(&DUST, 1.0, false, [0.0, 0.0, 1.0], &sheet(step), &STAYS);
        }
        let s = sparkles.iter().nth(100).unwrap();
        assert_eq!(s.scattered(1.0, 0.0), (s.position, s.velocity));
        assert_eq!(s.scattered(0.0, 0.0), (s.origin, [0.0; 3]));
        let distance = |spread| length(sub(s.scattered(spread, 0.0).0, s.origin));
        assert!(distance(1.0) > 0.0 && (distance(3.0) / distance(1.0) - 3.0).abs() < 1e-3);
    }

    #[test]
    fn a_lower_amount_leaves_no_more_than_the_usual_number() {
        let mut sparkles = Sparkles::default();
        for step in 1..=600 {
            let amount = if step <= 300 { 5.0 } else { 1.0 };
            sparkles.step(&DUST, amount, false, [0.0, 0.0, 1.0], &sheet(step), &STAYS);
        }
        assert!((1500..=CAPACITY).contains(&sparkles.iter().count()));
    }

    #[test]
    fn a_surface_at_rest_throws_sparkles_off_only_on_request() {
        for always in [false, true] {
            let mut sparkles = Sparkles::default();
            for _ in 0..120 {
                sparkles.step(&DUST, 1.0, always, [0.0, 0.0, 1.0], &sheet(1), &STAYS);
            }
            assert_eq!(sparkles.iter().count() > 500, always);
        }
    }

    #[test]
    fn an_absurd_number_of_births_does_no_harm() {
        let mut sparkles = Sparkles::default();
        let dust = Dust { emit_per_frame: f32::MAX, emit_prob: 2.0, ..DUST };
        for step in 1..=3 {
            sparkles.step(&dust, 1.0, false, [0.0, 0.0, 1.0], &sheet(step), &STAYS);
        }
        assert_eq!(sparkles.iter().count(), CAPACITY);
    }

    #[test]
    fn thrown_sparkles_start_at_the_peaks_and_leave_nothing_behind() {
        let mut sparkles = Sparkles::default();
        assert!(sparkles.is_empty());
        let peaks = |step: u32| {
            let sheet = sheet(step);
            move |i, j| {
                let place = sheet(i, j);
                (place, place[1])
            }
        };
        for step in 0..30 {
            sparkles.throw(&DUST, 20, [0.0, 0.0, 1.0], &peaks(step), &STAYS);
        }
        // What the last step has chosen is not born yet.
        assert_eq!(sparkles.iter().count(), 29 * 20);
        let mean = sparkles.iter().map(|s| s.origin[1]).sum::<f32>() / 580.0;
        assert!(mean > 0.25, "{mean}");
        for step in 30..1000 {
            sparkles.throw(&DUST, 0, [0.0, 0.0, 1.0], &peaks(step), &STAYS);
        }
        assert!(sparkles.is_empty());
        // More than there is room for.
        sparkles.throw(&DUST, usize::MAX, [0.0, 0.0, 1.0], &peaks(1000), &STAYS);
        sparkles.throw(&DUST, usize::MAX, [0.0, 0.0, 1.0], &peaks(1001), &STAYS);
        assert_eq!(sparkles.iter().count(), sparkles.capacity());
    }
}
