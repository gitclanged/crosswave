//! Numbers for the background: the day and night rhythm of the month's picture, and the user's colour changes.

use crosswave_core::clock::{LocalTime, night_at, smoothstep};
use crosswave_core::cloth::Vec3;
use crosswave_core::params::{Look, Sky};
use crosswave_core::settings::Settings;

use crate::pass::Vec4;

/// What decides how a month's picture looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moment {
    /// Hour of the day.
    pub hour: f32,
    pub season: f32,
}

impl Moment {
    /// Whether `next` is further away than the clock moves between two images.
    fn jumps(self, next: Self) -> bool {
        let hours = (next.hour - self.hour).rem_euclid(24.0);
        next.season != self.season || hours.min(24.0 - hours) > 0.02
    }
}

/// Follows the clock and fades when it jumps, like the console.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fading {
    shown: Option<Moment>,
    fade: Option<Fade>,
}

/// Seconds of a fade between two skies.
const DURATION: f32 = 2.0;
/// Seconds from the bright look of the start-up to that of the time of day.
const SETTLING: f32 = 7.5;

#[derive(Clone, Debug)]
struct Fade {
    from: Moment,
    look: Look,
    elapsed: f32,
    duration: f32,
}

impl Fade {
    fn weight(&self) -> f32 {
        smoothstep((self.elapsed / self.duration).min(1.0))
    }
}

impl Fading {
    /// Moves on by `seconds`. A jump to `now` starts a fade from `look`, the present one. So does the end of the
    /// start-up, which takes longer.
    pub fn advance(&mut self, seconds: f32, now: Moment, look: &Look, started: bool) {
        if let Some(fade) = &mut self.fade {
            fade.elapsed += seconds;
        }
        self.fade.take_if(|fade| fade.elapsed >= fade.duration);
        if let Some(last) = self.shown.replace(now)
            && (started || last.jumps(now))
        {
            // During a fade, the next one starts from the picture that is easier to see.
            let from = self.fade.as_ref().filter(|fade| fade.weight() < 0.5).map_or(last, |fade| fade.from);
            let duration = if started { SETTLING } else { DURATION };
            self.fade = Some(Fade { from, look: *look, elapsed: 0.0, duration });
        }
    }

    /// The look on the way to `target`.
    pub fn look(&self, target: &Look) -> Look {
        self.fade.as_ref().map_or(*target, |fade| Look::mix(&fade.look, target, fade.weight()))
    }

    /// The moments to add up, with their weights.
    pub fn parts(&self) -> impl Iterator<Item = (Moment, f32)> {
        let weight = self.fade.as_ref().map_or(1.0, Fade::weight);
        let old = self.fade.as_ref().map(|fade| (fade.from, 1.0 - weight));
        old.into_iter().chain(self.shown.map(|now| (now, weight)))
    }
}

/// Position in the year: 0 on 1 January, and one more for each month.
pub(crate) fn season(now: &LocalTime) -> f32 {
    (now.month - 1) as f32 + (now.day - 1) as f32 / now.days_in_month as f32
}

/// Uniforms of the console's background program.
pub(crate) fn uniforms(sky: &Sky, moment: Moment) -> [(&'static str, f32); 6] {
    let t = (moment.hour / 24.0).fract();
    let rest = 1.0 - t;
    let eased = sky.day_spread * (t * rest * rest - t * t * rest) + t * t * (3.0 - 2.0 * t);
    let between = |begin: f32, end: f32| smoothstep(((t * 24.0 - begin) / (end - begin).max(1e-3)).clamp(0.0, 1.0));
    let daylight = between(sky.dawn_begin, sky.dawn_end) * (1.0 - between(sky.dusk_begin, sky.dusk_end));
    [
        ("_DayTime", 2400.0 * eased),
        ("_NightTime", 2400.0 * (t + 0.5).fract()),
        ("_MonthTime", 30.0 * moment.season.fract()),
        ("_NightDayBlend", 1.0 + sky.night_blend * (daylight - 1.0)),
        ("_NightBrightness", sky.night_brightness),
        ("_Alpha", 1.0),
    ]
}

/// Rows of the matrix that applies hue shift, saturation and brightness.
pub(crate) fn color_matrix(settings: &Settings) -> [Vec4; 3] {
    const LUMA: Vec3 = [0.2126, 0.7152, 0.0722];
    let (sin, cos) = settings.hue_shift.to_radians().sin_cos();
    // A rotation about the grey axis.
    let (same, next, previous) =
        (cos + (1.0 - cos) / 3.0, (1.0 - cos) / 3.0 - sin / 3.0_f32.sqrt(), (1.0 - cos) / 3.0 + sin / 3.0_f32.sqrt());
    let hue = [[same, next, previous], [previous, same, next], [next, previous, same]];
    let luma: Vec3 = std::array::from_fn(|k| (0..3).map(|row| LUMA[row] * hue[row][k]).sum());
    hue.map(|row| {
        let [r, g, b] =
            std::array::from_fn(|k| settings.brightness * (luma[k] + (row[k] - luma[k]) * settings.saturation));
        [r, g, b, 0.0]
    })
}

/// The user's own colours for the top and the bottom. They fade with the sky when the clock jumps. A fixed time of day has no
/// night of its own: the night's colours would never leave, or dawn and dusk would show a mixture that nobody has chosen.
pub(crate) fn own_colors(settings: &Settings, sky: impl Iterator<Item = (Moment, f32)>) -> [Vec3; 2] {
    let day = [settings.color_top.0, settings.color_bottom.0];
    if !settings.color_night || settings.fixed_hour().is_some() {
        return day;
    }
    let night: f32 = sky.map(|(moment, weight)| weight * night_at(moment.hour)).sum();
    let dark = [settings.color_night_top.0, settings.color_night_bottom.0];
    std::array::from_fn(|i| std::array::from_fn(|k| day[i][k] + night * (dark[i][k] - day[i][k])))
}

/// Applies the same changes to one of the user's own colours.
pub(crate) fn adjust(settings: &Settings, color: Vec3) -> Vec4 {
    let [r, g, b] = color_matrix(settings).map(|row| (0..3).map(|k| row[k] * color[k]).sum::<f32>().clamp(0.0, 1.0));
    [r, g, b, 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec4, b: Vec3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn default_settings_change_no_colour() {
        assert!(close(adjust(&Settings::default(), [0.2, 0.5, 0.9]), [0.2, 0.5, 0.9]));
    }

    #[test]
    fn hue_turns_red_into_green_and_keeps_grey() {
        let settings = Settings { hue_shift: 120.0, ..Settings::default() };
        assert!(close(adjust(&settings, [1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
        assert!(close(adjust(&settings, [0.4, 0.4, 0.4]), [0.4, 0.4, 0.4]));
    }

    #[test]
    fn no_saturation_means_grey() {
        let [r, g, b, _] = adjust(&Settings { saturation: 0.0, ..Settings::default() }, [0.9, 0.3, 0.1]);
        assert!((r - g).abs() < 1e-5 && (g - b).abs() < 1e-5);
    }

    #[test]
    fn the_year_runs_through_the_months_evenly() {
        assert_eq!(season(&LocalTime::new(2027, 1, 1, 0.0)), 0.0);
        assert_eq!(season(&LocalTime::new(2027, 4, 16, 0.0)), 3.5);
    }

    #[test]
    fn own_colours_follow_the_clock_only_when_the_night_has_its_own() {
        let (mut settings, look) = (Settings::default(), Look::default());
        let at = |hour| Moment { hour, season: 0.0 };
        let mut sky = Fading::default();
        sky.advance(0.0, at(0.0), &look, false);
        let day = [settings.color_top.0, settings.color_bottom.0];
        let night = [settings.color_night_top.0, settings.color_night_bottom.0];
        assert_eq!(own_colors(&settings, sky.parts()), day);
        settings.color_night = true;
        assert!(
            own_colors(&settings, sky.parts())
                .as_flattened()
                .iter()
                .zip(night.as_flattened())
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
        // Another time of day fades in.
        sky.advance(0.1, at(12.0), &look, false);
        sky.advance(1.0, at(12.0), &look, false);
        let between = own_colors(&settings, sky.parts())[1][2];
        assert!((between - 0.5 * (day[1][2] + night[1][2])).abs() < 1e-5);
        sky.advance(1.1, at(12.0), &look, false);
        assert_eq!(own_colors(&settings, sky.parts()), day);
        // A fixed time of day shows the colours as they were picked, whichever it is.
        for (time_of_day, hour) in [(1, 6.0), (3, 18.0), (4, 0.0)] {
            settings.time_of_day = time_of_day;
            assert_eq!(settings.fixed_hour(), Some(hour));
            assert_eq!(own_colors(&settings, [(at(hour), 1.0)].into_iter()), day);
        }
    }

    #[test]
    fn jumps_fade_and_the_clock_does_not() {
        let at = |hour, season| Moment { hour, season };
        let parts = |fading: &Fading| fading.parts().map(|(moment, weight)| (moment.hour, weight)).collect::<Vec<_>>();
        let look = Look::default();
        let mut fading = Fading::default();
        fading.advance(0.0, at(23.999, 1.5), &look, false);
        fading.advance(1.0, at(0.001, 1.5), &look, false);
        assert_eq!(parts(&fading), [(0.001, 1.0)]);
        fading.advance(0.1, at(12.0, 1.5), &look, false);
        assert_eq!(parts(&fading), [(0.001, 1.0), (12.0, 0.0)]);
        fading.advance(1.0, at(12.0, 1.5), &look, false);
        assert_eq!(parts(&fading), [(0.001, 0.5), (12.0, 0.5)]);
        fading.advance(1.0, at(12.0, 1.5), &look, false);
        assert_eq!(parts(&fading), [(12.0, 1.0)]);
        fading.advance(0.1, at(12.0, 2.0), &look, false);
        assert_eq!(parts(&fading).len(), 2);
    }

    #[test]
    fn night_and_day_differ() {
        // Made up, none is the console's.
        let sky = Sky {
            night_blend: 0.75,
            dawn_begin: 2.0,
            dawn_end: 7.0,
            dusk_begin: 17.0,
            dusk_end: 22.0,
            day_spread: 1.6,
            ..Sky::ZERO
        };
        let blend = |hour: f32| uniforms(&sky, Moment { hour, season: 0.0 })[3].1;
        assert_eq!((blend(0.0), blend(12.0), blend(23.0)), (0.25, 1.0, 0.25));
        assert!((uniforms(&sky, Moment { hour: 12.0, season: 0.0 })[0].1 - 1200.0).abs() < 1e-3);
    }
}
