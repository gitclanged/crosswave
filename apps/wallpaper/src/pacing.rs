use std::time::{Duration, Instant};

/// For display mode use DXGI backpressure alone. Fixed caps use absolute
/// deadlines, so fractional refresh ratios distribute across adjacent vblanks.
pub fn next(start: Instant, now: Instant, cap: Option<f32>, hz: u32) -> Instant {
    let Some(rate) = cap else { return now };
    if hz != 0 && hz as f32 <= rate {
        return now;
    }
    let period = Duration::from_secs_f64(1. / f64::from(rate));
    let due = start + period;
    if due <= now {
        // Drop missed deadlines instead of rendering a burst after a stall, which may have lasted for months.
        let late = now.duration_since(due).as_nanos() % period.as_nanos();
        now + period - Duration::from_nanos(late as u64)
    } else {
        due
    }
}

/// Images per second that show all there is to see while nothing plays. On a display with 1440 lines, 99 % of the wave and
/// of the sparkles then move by less than two thirds of a pixel from one image to the next.
const CALM: f32 = 120.;

/// A cap for a calm picture, or `None` if it needs every refresh of the display. `pace`: how much faster than usual its
/// fastest part moves. Each image stays for a whole number of refreshes, or sometimes one more or less where our timer
/// drifts past those of the display.
pub fn calm(hz: u32, pace: f32) -> Option<f32> {
    let every = (hz as f32 / (CALM * pace.max(1.))) as u32;
    (every > 1).then(|| hz as f32 / every as f32)
}

/// Images per second with this cap, or 0 if nobody knows.
pub fn rate(cap: Option<f32>, hz: u32) -> u32 {
    cap.map(|cap| cap.round() as u32).filter(|cap| hz == 0 || *cap < hz).unwrap_or(hz)
}

/// What images follow each other by, as a number per second: the refreshes of the display, or with a limit that does not fit
/// them, the images themselves. Those are drawn at moments between two refreshes, so counting refreshes would only add noise.
pub fn beat(rate: u32, hz: u32) -> u32 {
    if rate == 0 || hz.is_multiple_of(rate) { hz } else { rate }
}

/// How quickly the animation follows when images really come sooner or later, in seconds.
const EASE: f64 = 0.06;
/// The animation does not catch up gradually with a longer stop than this.
const STOP: f64 = 0.25;

/// Time for the picture. Images appear with the refreshes of the display, but the moments at which we draw them vary.
/// Movement that followed those moments would stutter even when no image is late. And when one is late, the next has to
/// show the movement of all the refreshes that have passed: a wave that first falls behind and then catches up looks as
/// if it got stuck.
#[derive(Default)]
pub struct Animation {
    pub seconds: f64,
    last: Option<Instant>,
}

impl Animation {
    pub fn stop(&mut self) {
        self.last = None;
    }

    /// Seconds from the last image to this one. `hz` is the number of refreshes per second, or 0 if that is unknown.
    pub fn tick(&mut self, now: Instant, hz: u32) -> f32 {
        let Some(last) = self.last else {
            self.last = Some(now);
            return 0.;
        };
        // After a few late images, the animation can be ahead of the clock.
        let ahead = last.saturating_duration_since(now).as_secs_f64();
        let real = now.saturating_duration_since(last).as_secs_f64() - ahead;
        let dt = if hz == 0 || real.abs() > STOP {
            real.max(0.)
        } else {
            // Each image takes at least one refresh.
            let whole = (real * f64::from(hz)).round().max(1.) / f64::from(hz);
            (whole + (real - whole) * (1. - (-whole / EASE).exp())).max(0.)
        };
        self.last = Some(if real.abs() > STOP { now } else { last + Duration::from_secs_f64(dt) });
        self.seconds += dt;
        dt as f32
    }

    /// The moment that the next image will probably show, if it is drawn now or soon. `None` if nobody knows.
    pub fn next(&self, now: Instant, rate: u32, hz: u32) -> Option<Instant> {
        let last = self.last.filter(|_| rate > 0)?;
        let passed = now.saturating_duration_since(last).as_secs_f64();
        let whole = if hz > 0 { (passed * f64::from(hz)).round() / f64::from(hz) } else { passed };
        Some(last + Duration::from_secs_f64(whole.max(1. / f64::from(rate))))
    }

    /// Goes to the moment of another one, but no further than the limit. Returns the seconds until there, or 0 if this one
    /// is further already.
    pub fn follow(&mut self, other: &Self, limit: Option<Instant>) -> f32 {
        let moment = other.last.map(|moment| limit.map_or(moment, |limit| moment.min(limit)));
        let (Some(last), Some(moment)) = (self.last, moment) else {
            self.last = self.last.or(moment);
            return 0.;
        };
        let dt = moment.saturating_duration_since(last).as_secs_f64();
        self.last = Some(last.max(moment));
        self.seconds += dt;
        dt as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_calm_picture_leaves_out_only_what_nobody_can_see() {
        // Common displays get every image, and faster ones never fewer than 120.
        for (hz, images) in [(0, 0), (60, 60), (165, 165), (239, 239), (240, 120), (360, 120), (500, 125), (1000, 125)]
        {
            assert_eq!(rate(calm(hz, 1.), hz), images, "{hz} Hz");
        }
        // What moves faster needs more of them, and what moves more slowly is still smooth.
        assert_eq!([0., 2., 3., 5.].map(|pace| rate(calm(500, pace), 500)), [125, 250, 500, 500]);
        // The user's own limit counts as well.
        assert_eq!([rate(Some(90.), 60), rate(Some(90.), 0), rate(None, 60)], [60, 90, 60]);
        // Every third refresh is not exactly 167 images per second.
        let (start, third) = (Instant::now(), calm(500, 1.2));
        let due = (0..500).fold(start, |due, _| next(due, due, third, 500));
        assert!((due - start).as_secs_f64() - 3.0 < 1e-4);
    }

    #[test]
    fn caps_distribute_over_vblanks_without_drift() {
        for hz in [60, 120, 144] {
            for rate in [30, 60] {
                let epoch = Instant::now();
                let mut due = epoch;
                for n in 1..=600 {
                    due = next(due, due, Some(rate as f32), hz);
                    if hz == rate {
                        assert_eq!(due, epoch);
                        continue;
                    }
                    let vsync = (due.duration_since(epoch).as_secs_f64() * hz as f64).round();
                    let ideal = f64::from(n * hz) / f64::from(rate);
                    assert!((vsync - ideal).abs() < 0.51);
                }
            }
        }
    }

    #[test]
    fn skips_late_frames_and_freezes_animation() {
        let now = Instant::now();
        let later = now + Duration::from_secs(3600);
        assert!(next(now, later, Some(30.), 144) > later);
        assert_eq!(next(now, later, None, 120), later);
        let mut a = Animation::default();
        assert_eq!(a.tick(now, 60), 0.);
        assert_eq!(a.tick(now + Duration::from_secs(1), 60), 1.);
        a.stop();
        assert_eq!(a.tick(later, 60), 0.);
        assert_eq!(a.seconds, 1.);
    }

    /// The moments at which a display with `rate` images on `hz` refreshes per second gets them, and the refreshes that show
    /// them. Each is drawn up to `late` seconds late. If `busy`, Windows leaves out a third of all refreshes, in clumps of
    /// up to five.
    fn images(rate: u32, hz: u32, late: f64, busy: bool) -> impl Iterator<Item = (f64, f64)> {
        let (every, mut refresh, mut noise) = (hz / rate, 0, 1_u32);
        std::iter::from_fn(move || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            refresh += every + if busy && noise >> 29 == 0 { noise >> 16 & 5 } else { 0 };
            let shown = f64::from(refresh) / f64::from(hz);
            (shown < 8.).then(|| (shown + f64::from(noise >> 20 & 7) / 7. * late, shown))
        })
    }

    #[test]
    fn the_movement_is_where_it_belongs_when_its_image_is_shown() {
        for (rate, hz) in [(60, 60), (144, 144), (500, 500), (125, 500), (120, 240)] {
            for busy in [false, true] {
                let (mut a, start) = (Animation::default(), Instant::now());
                let places: Vec<_> = images(rate, hz, 0.4 / f64::from(hz), busy)
                    .map(|(drawn, shown)| {
                        a.tick(start + Duration::from_secs_f64(drawn), hz);
                        a.seconds - shown
                    })
                    .collect();
                // A constant delay is invisible.
                let places = &places[places.len() / 8..];
                let least = places.iter().copied().fold(f64::MAX, f64::min);
                let most = places.iter().copied().fold(f64::MIN, f64::max);
                assert!((most - least) * f64::from(hz) < 0.4, "{rate} of {hz}, {busy}: {least}..{most}");
            }
        }
    }

    #[test]
    fn a_limit_that_does_not_fit_the_display_adds_no_jumps_of_its_own() {
        assert_eq!(
            [(60, 144), (60, 120), (167, 500), (0, 60), (60, 0)].map(|(r, hz)| beat(r, hz)),
            [60, 120, 167, 60, 0]
        );
        for (rate, hz) in [(60, 144), (60, 165), (90, 144), (50, 60), (60, 75)] {
            let (mut a, start) = (Animation::default(), Instant::now());
            // Drawn at our own moments, and shown at the next refresh.
            let places: Vec<_> = (1..8 * rate)
                .map(|n| {
                    let drawn = f64::from(n) / f64::from(rate);
                    a.tick(start + Duration::from_secs_f64(drawn), beat(rate, hz));
                    a.seconds - (drawn * f64::from(hz)).ceil() / f64::from(hz)
                })
                .collect();
            let least = places.iter().copied().fold(f64::MAX, f64::min);
            let most = places.iter().copied().fold(f64::MIN, f64::max);
            // No limit can do better: an image waits for up to one refresh.
            assert!((most - least) * f64::from(hz) < 1.01, "{rate} of {hz}: {least}..{most}");
        }
    }

    #[test]
    fn displays_side_by_side_all_move_evenly() {
        // Images per second and refreshes of the leader, and then of another display.
        for [leads, other] in [
            [(500, 500), (60, 60)],
            [(125, 500), (60, 60)],
            [(125, 500), (120, 120)],
            [(144, 144), (120, 240)],
            [(144, 144), (120, 120)],
            [(144, 144), (60, 60)],
        ] {
            for busy in [false, true] {
                let start = Instant::now();
                // Whoever draws for a slower display is woken by its own refresh, which is just as exact.
                let late = 0.4 / f64::from(leads.1.max(other.1));
                let draws =
                    |display, (rate, hz)| images(rate, hz, late, busy).map(move |(at, seen)| (at, display, seen));
                let mut all: Vec<_> = draws(0, leads).chain(draws(1, other)).collect();
                all.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut show = Animation::default();
                let mut clocks = [Animation::default(), Animation::default()];
                let mut places = [(f64::MAX, f64::MIN); 2];
                for (at, display, seen) in all {
                    let now = start + Duration::from_secs_f64(at);
                    let limit = clocks[0].next(now, leads.0, leads.1).filter(|_| display != 0);
                    clocks[display].tick(now, [leads, other][display].1);
                    show.follow(&clocks[display], limit);
                    let (least, most) = &mut places[display];
                    if at > 1. {
                        let place = show.seconds - seen;
                        (*least, *most) = (least.min(place), most.max(place));
                    }
                }
                let [worst, other] = places.map(|(least, most)| most - least);
                // The other display waits for a leader whose images are late, but never for more than one of them. Both
                // clocks begin somewhere in the time that an image can be late.
                let waits = if busy { 1.1 / f64::from(leads.1) } else { 0.0 };
                assert!(worst * f64::from(leads.1) < 0.5, "{leads:?} {busy}: {worst}");
                assert!(other < waits + 2.0 * late, "{leads:?} {busy}: {other}");
            }
        }
    }

    #[test]
    fn animation_keeps_time_when_a_display_gets_fewer_images_than_it_could_show() {
        let (mut a, start) = (Animation::default(), Instant::now());
        for n in 0..4000 {
            a.tick(start + Duration::from_secs_f64(f64::from(n) / 390.), 500);
        }
        assert!((a.seconds - 4000. / 390.).abs() < 0.03, "{}", a.seconds);
    }
}
