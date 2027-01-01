//! Animations by name: drawing asks for the value it wants to end at and gets the value for this moment.
use crate::node::Id;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Hover,
    Press,
    Value,
    Size,
    Lead,
    Trail,
    Scroll,
    Page,
    Bar,
}

#[derive(Clone, Copy, Debug)]
pub enum Curve {
    Linear,
    /// Fast at first, then slow: cubic-bezier(0, 0, 0, 1).
    Out,
    /// For things that travel: cubic-bezier(0.1, 0.9, 0.2, 1).
    Travel,
}

impl Curve {
    fn at(self, x: f32) -> f32 {
        let bezier = |a: f32, b: f32, t: f32| {
            let u = 1. - t;
            3. * u * u * t * a + 3. * u * t * t * b + t * t * t
        };
        let (x1, y1, x2, y2) = match self {
            Self::Linear => return x,
            Self::Out => (0., 0., 0., 1.),
            Self::Travel => (0.1, 0.9, 0.2, 1.),
        };
        let (mut low, mut high) = (0., 1.);
        for _ in 0..18 {
            let middle = (low + high) / 2.;
            if bezier(x1, x2, middle) < x { low = middle } else { high = middle }
        }
        bezier(y1, y2, (low + high) / 2.)
    }
}

struct Tween {
    id: Id,
    slot: Slot,
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    curve: Curve,
}

impl Tween {
    fn at(&self, now: Instant) -> f32 {
        let passed = now.saturating_duration_since(self.start);
        if passed >= self.duration {
            return self.to;
        }
        self.from + (self.to - self.from) * self.curve.at(passed.as_secs_f32() / self.duration.as_secs_f32())
    }
}

pub struct Motion {
    tweens: Vec<Tween>,
    now: Instant,
    pub enabled: bool,
}

impl Motion {
    pub fn new(enabled: bool) -> Self {
        Self { tweens: Vec::new(), now: Instant::now(), enabled }
    }

    /// Fixes the moment for everything that is drawn next.
    pub fn tick(&mut self) {
        self.now = Instant::now();
    }

    /// The current value of something on its way to `to`. What is seen for the first time starts there.
    pub fn to(&mut self, id: Id, slot: Slot, to: f32, milliseconds: u64, curve: Curve) -> f32 {
        let duration = Duration::from_millis(if self.enabled { milliseconds } else { 0 });
        let now = self.now;
        match self.tweens.iter_mut().find(|t| t.id == id && t.slot == slot) {
            Some(tween) => {
                if tween.to != to {
                    *tween = Tween { from: tween.at(now), to, start: now, duration, curve, ..*tween };
                }
                tween.at(now)
            }
            None => {
                self.tweens.push(Tween { id, slot, from: to, to, start: now, duration, curve });
                to
            }
        }
    }

    /// Restarts a value from `from`, for something that has just appeared.
    pub fn start(&mut self, id: Id, slot: Slot, from: f32) {
        self.tweens.retain(|t| (t.id, t.slot) != (id, slot));
        let (start, curve) = (self.now, Curve::Linear);
        self.tweens.push(Tween { id, slot, from, to: from, start, duration: Duration::ZERO, curve });
    }

    /// Controls that have changed since they were last drawn.
    pub fn moving(&self) -> impl Iterator<Item = Id> {
        self.tweens.iter().filter(|t| t.from != t.to && self.now < t.start + t.duration).map(|t| t.id)
    }

    /// Forgets controls that are gone.
    pub fn retain(&mut self, keep: impl Fn(Id) -> bool) {
        self.tweens.retain(|t| keep(t.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_at_zero_end_at_one_and_rise() {
        for curve in [Curve::Linear, Curve::Out, Curve::Travel] {
            let values: Vec<_> = (0..=20).map(|i| curve.at(i as f32 / 20.)).collect();
            assert!(values[0].abs() < 0.01 && (values[20] - 1.).abs() < 0.01, "{curve:?}");
            assert!(values.windows(2).all(|w| w[1] >= w[0] - 1e-4), "{curve:?}");
        }
        assert!(Curve::Out.at(0.2) > 0.6);
    }

    #[test]
    fn values_start_still_and_then_travel() {
        let mut motion = Motion::new(true);
        assert_eq!(motion.to(1, Slot::Value, 5., 100, Curve::Linear), 5.);
        assert_eq!(motion.moving().count(), 0);
        assert_eq!(motion.to(1, Slot::Value, 10., 100, Curve::Linear), 5.);
        assert_eq!(motion.moving().collect::<Vec<_>>(), [1]);
        motion.now += Duration::from_millis(50);
        assert!((motion.to(1, Slot::Value, 10., 100, Curve::Linear) - 7.5).abs() < 0.01);
        motion.now += Duration::from_millis(60);
        assert_eq!(motion.to(1, Slot::Value, 10., 100, Curve::Linear), 10.);
        assert_eq!(motion.moving().count(), 0);
        motion.enabled = false;
        assert_eq!(motion.to(1, Slot::Value, 0., 100, Curve::Linear), 0.);
    }
}
