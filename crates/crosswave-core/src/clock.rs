//! Wall-clock input and the console's day/night schedule.

use crate::params::{Library, Look, Mode};

/// The local date and time, as the front end reads it from the system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalTime {
    /// 1 to 12.
    pub month: u32,
    /// 1 to 31.
    pub day: u32,
    pub days_in_month: u32,
    /// Hours since midnight, `0.0..24.0`.
    pub hour: f32,
}

impl LocalTime {
    /// `month` and `day` count from 1, `hour` may have a fraction.
    pub fn new(year: u32, month: u32, day: u32, hour: f32) -> Self {
        let days_in_month = match month {
            4 | 6 | 9 | 11 => 30,
            2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
            2 => 28,
            _ => 31,
        };
        Self { month, day, days_in_month, hour }
    }
}

/// Hours at which each look is reached. Between two entries with different modes the looks are blended.
const SCHEDULE: [(f32, Mode); 10] = [
    (0.0, Mode::Night),
    (1.0, Mode::Night),
    (5.0, Mode::Dawn),
    (7.0, Mode::Dawn),
    (11.0, Mode::Day),
    (13.0, Mode::Day),
    (17.0, Mode::Dusk),
    (19.0, Mode::Dusk),
    (23.0, Mode::Night),
    (24.0, Mode::Night),
];

/// Eases from 0 to 1 while `t` does the same.
pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The two looks on either side of `hour`, and how far to blend from the first to the second.
pub fn modes_at(hour: f32) -> (Mode, Mode, f32) {
    let hour = hour.rem_euclid(24.0);
    let next = SCHEDULE.iter().position(|(start, _)| *start > hour).unwrap_or(SCHEDULE.len() - 1);
    let ((from, a), (to, b)) = (SCHEDULE[next - 1], SCHEDULE[next]);
    (a, b, smoothstep((hour - from) / (to - from)))
}

/// How much of the night there is at `hour`: none by day, all at night. It changes while the console has dawn and dusk,
/// with a half in the middle of each.
pub fn night_at(hour: f32) -> f32 {
    let from_noon = (hour.rem_euclid(24.0) - 12.0).abs();
    smoothstep((from_noon - 5.0) / 2.0)
}

/// The console's look at `hour`.
pub fn look_at(library: &Library, hour: f32) -> Look {
    let (a, b, t) = modes_at(hour);
    Look::mix(library.look(a), library.look(b), t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_looks_are_pure_at_their_own_hours() {
        for (hour, mode) in
            [(0.0, Mode::Night), (6.0, Mode::Dawn), (12.0, Mode::Day), (18.0, Mode::Dusk), (23.9, Mode::Night)]
        {
            let (a, b, _) = modes_at(hour);
            assert_eq!((a, b), (mode, mode), "{hour}");
        }
    }

    #[test]
    fn night_falls_at_dusk_and_ends_at_dawn() {
        let hours = [0.0, 4.9, 6.0, 7.1, 12.0, 16.9, 18.0, 19.1, 23.9, 24.0];
        assert_eq!(hours.map(night_at), [1.0, 1.0, 0.5, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn months_have_the_right_length() {
        let days = |year, month| LocalTime::new(year, month, 1, 0.0).days_in_month;
        assert_eq!((1..=12).map(|m| days(2027, m)).sum::<u32>(), 365);
        assert_eq!([2000, 2024, 2100].map(|year| days(year, 2)), [29, 29, 28]);
    }

    #[test]
    fn looks_blend_halfway_between() {
        assert_eq!(modes_at(3.0), (Mode::Night, Mode::Dawn, 0.5));
        assert_eq!(modes_at(21.0), (Mode::Dusk, Mode::Night, 0.5));
        assert_eq!(modes_at(27.0), modes_at(3.0));
    }
}
