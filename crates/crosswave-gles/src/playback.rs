//! Vsync timestamps are monotonic. Wall time enters the scene separately.
use crosswave_core::settings::Settings;

const SECOND: f32 = 1e9;
/// Images per second that are enough while no music moves the wave, unless something is set to move faster than usual. On a
/// phone, 99 % of the wave then moves by about one pixel from one image to the next.
const CALM: f32 = 60.0;
/// Seconds without music before the rate goes down. Between two beats it would only make the display change back and forth.
const RESTS: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Wait(u64),
    Draw { elapsed_ns: u64, next_ns: Option<u64> },
    Sleep,
}

#[derive(Default)]
enum Mode {
    #[default]
    Asleep,
    Still,
    Animate,
}

#[derive(Default)]
pub struct Playback {
    mode: Mode,
    last: Option<u64>,
    /// The user's limit, and the rate that is enough without music. Both in images per second.
    limit: Option<f32>,
    calm: Option<f32>,
    /// Battery saver is on, so the second of them counts in any case.
    saver: bool,
    /// For how long no music has moved the picture.
    rests: f32,
}

impl Playback {
    /// Called on every visibility, power or settings change. A paused surface still needs one image.
    pub fn start(&mut self, settings: &Settings, saver: bool) {
        self.mode = if saver && settings.pause_on_battery { Mode::Still } else { Mode::Animate };
        self.limit = settings.frame_rate_cap().map(|rate| rate as f32);
        self.calm = (saver || settings.calm_frame_rate).then(|| CALM * settings.pace().max(1.0));
        self.saver = saver;
    }

    pub fn stop(&mut self) {
        self.mode = Mode::Asleep;
        self.last = None;
        // A picture that returns is calm until music says otherwise.
        self.rests = RESTS;
    }

    /// Tells after each image whether any music still shows in it.
    pub fn rest(&mut self, calm: bool, seconds: f32) {
        self.rests = if calm { (self.rests + seconds).min(RESTS) } else { 0.0 };
    }

    fn calm(&self) -> Option<f32> {
        self.calm.filter(|_| self.saver || self.rests >= RESTS)
    }

    /// The images per second to ask the display for. Infinity stands for as many as it can show, and 0 for none.
    pub fn rate(&self) -> f32 {
        match self.mode {
            Mode::Animate => [self.limit, self.calm()].into_iter().flatten().fold(f32::INFINITY, f32::min),
            _ => 0.0,
        }
    }

    /// For how many refreshes of the display each image stays. Always the same number, because uneven steps look like a
    /// stutter. The user's limit is never exceeded, and a calm picture never gets less than it needs.
    fn every(&self, hz: f32) -> u32 {
        let limit = self.limit.map_or(1.0, |rate| (hz / rate - 0.1).ceil());
        let calm = self.calm().map_or(1.0, |rate| (hz / rate + 0.1).floor());
        limit.max(calm).max(1.0) as u32
    }

    /// `now`: the time of a refresh in nanoseconds. `hz`: how many of them the display has per second at the moment.
    pub fn tick(&mut self, now: u64, hz: f32) -> Frame {
        match self.mode {
            Mode::Asleep => return Frame::Sleep,
            Mode::Still => {
                self.stop();
                return Frame::Draw { elapsed_ns: 0, next_ns: None };
            }
            Mode::Animate => {}
        }
        let hz = if hz >= 1.0 && hz.is_finite() { hz } else { 60.0 };
        let every = self.every(hz);
        // Between the last refresh to leave out and the one to draw. So neither their small deviations nor a display that has
        // just changed its rate cost an image.
        let wait = if every > 1 { ((every as f32 - 0.6) / hz * SECOND) as u64 } else { 0 };
        let due = self.last.map_or(0, |last| last.saturating_add(wait));
        if now < due {
            return Frame::Wait(due - now);
        }
        let elapsed_ns = self.last.replace(now).map_or(0, |last| now.saturating_sub(last).min(SECOND as u64));
        Frame::Draw { elapsed_ns, next_ns: Some(wait) }
    }
}

/// Ease out of the phone's square crop as the shared camera takes over the framing.
pub fn framed(settings: &Settings, width: u32, height: u32) -> Settings {
    let mut s = settings.clone();
    s.wave_scale *= settings.portrait_scale(width, height);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000_000;

    fn limited(rate: f32) -> Settings {
        Settings { limit_frame_rate: true, frame_rate: rate, calm_frame_rate: false, ..Settings::default() }
    }

    fn playing(settings: &Settings, saver: bool) -> Playback {
        let mut p = Playback::default();
        p.stop();
        p.start(settings, saver);
        p
    }

    /// The refreshes between the images of ten seconds, on a display with `hz` that says it has `told`.
    fn steps(p: &mut Playback, hz: u64, told: u64) -> Vec<u64> {
        let drawn: Vec<_> =
            (0..10 * hz).filter(|n| matches!(p.tick(5 * S + n * S / hz, told as f32), Frame::Draw { .. })).collect();
        drawn.windows(2).map(|pair| pair[1] - pair[0]).collect()
    }

    #[test]
    fn a_limit_takes_every_image_for_the_same_number_of_refreshes() {
        for (hz, limit, every) in [
            (60, 60, 1),
            (60, 30, 2),
            (90, 60, 2),
            (120, 30, 4),
            (120, 60, 2),
            (120, 90, 2),
            (144, 60, 3),
            (165, 60, 3),
            (165, 120, 2),
            (165, 1, 165),
            (90, 120, 1),
            (165, 1000, 1),
        ] {
            let steps = steps(&mut playing(&limited(limit as f32), false), hz, hz);
            assert!(steps.iter().all(|&n| n == every), "{limit} of {hz}: {steps:?}");
        }
        for hz in [60, 90, 120, 144, 165] {
            let free = Settings { calm_frame_rate: false, ..Settings::default() };
            assert!(steps(&mut playing(&free, false), hz, hz).iter().all(|&n| n == 1));
        }
    }

    #[test]
    fn a_calm_picture_needs_sixty_images_and_music_gets_all_of_them_at_once() {
        for (hz, every) in [(60, 1), (90, 1), (120, 2), (144, 2), (165, 2), (240, 4)] {
            let mut p = playing(&Settings::default(), false);
            assert_eq!(p.rate(), 60.0);
            assert!(steps(&mut p, hz, hz).iter().all(|&n| n == every), "{hz}");
            p.rest(false, 1.0 / 60.0);
            assert_eq!(p.rate(), f32::INFINITY);
            assert!(steps(&mut p, hz, hz).iter().all(|&n| n == 1), "{hz}");
            // A short rest in the music changes nothing.
            p.rest(true, 0.9);
            assert_eq!(p.rate(), f32::INFINITY);
            p.rest(true, 0.2);
            assert_eq!(p.rate(), 60.0);
        }
        // What is set to move faster needs more images, and the user's own limit counts as well.
        assert_eq!(playing(&Settings { wave_speed: 2.0, ..Settings::default() }, false).rate(), 120.0);
        let both = Settings { calm_frame_rate: true, ..limited(30.0) };
        assert_eq!(playing(&both, false).rate(), 30.0);
    }

    #[test]
    fn the_rate_stays_even_until_the_news_of_another_display_mode_arrives() {
        for (hz, told, every) in
            [(60, 165, 1), (120, 165, 2), (144, 165, 2), (165, 120, 2), (165, 144, 2), (120, 144, 2)]
        {
            let steps = steps(&mut playing(&Settings::default(), false), hz, told);
            assert!(steps.iter().all(|&n| n == every), "{hz} instead of {told}: {steps:?}");
        }
        for broken in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(matches!(playing(&limited(30.0), false).tick(S, broken), Frame::Draw { next_ns: Some(1..), .. }));
        }
    }

    #[test]
    fn battery_saver_always_has_the_calm_rate() {
        let free = Settings { calm_frame_rate: false, ..Settings::default() };
        let mut p = playing(&free, true);
        p.rest(false, 1.0);
        assert_eq!(p.rate(), 60.0);
        assert_eq!(playing(&free, false).rate(), f32::INFINITY);
    }

    #[test]
    fn a_stall_skips_missed_images() {
        let mut p = playing(&limited(30.0), true);
        let _ = p.tick(S, 120.0);
        assert!(matches!(p.tick(S + S / 120, 120.0), Frame::Wait(_)));
        assert!(matches!(p.tick(30 * S, 120.0), Frame::Draw { elapsed_ns: S, next_ns: Some(1..) }));
        assert!(matches!(p.tick(30 * S + 1, 120.0), Frame::Wait(_)));
    }

    #[test]
    fn pause_needs_one_frame_then_no_callbacks_or_resume_burst() {
        let s = Settings { pause_on_battery: true, ..Settings::default() };
        let mut p = playing(&s, true);
        assert_eq!(p.rate(), 0.0);
        assert_eq!(p.tick(1, 60.0), Frame::Draw { elapsed_ns: 0, next_ns: None });
        assert_eq!(p.tick(2, 60.0), Frame::Sleep);
        p.start(&s, false);
        assert_eq!(p.tick(100 * S, 60.0), Frame::Draw { elapsed_ns: 0, next_ns: Some(0) });
        p.stop();
        assert_eq!(p.tick(101 * S, 60.0), Frame::Sleep);
        p.start(&s, false);
        assert_eq!(p.tick(101 * S, 60.0), Frame::Draw { elapsed_ns: 0, next_ns: Some(0) });
    }

    #[test]
    fn portrait_uses_the_same_physical_scale_as_a_square() {
        let s = Settings { wave_position: 0.3, wave_scale: 1.3, ..Settings::default() };
        for (w, h) in [(1080, 2400), (1800, 1920), (1920, 1080), (800, 800)] {
            let view = framed(&s, w, h);
            assert_eq!(view.wave_position, s.wave_position);
            assert!((view.wave_scale * h as f32 - s.wave_scale * w.min(h) as f32).abs() < 0.001);
            if w >= h {
                assert_eq!(s, view);
            }
        }
    }

    #[test]
    fn filling_the_screen_hands_the_square_crop_over_to_the_shared_camera() {
        for (w, h) in [(1080, 2520), (1216, 2640), (1200, 1920), (1999, 2000), (2000, 2000), (2001, 2000)] {
            let s = Settings { wave_scale: 1.3, wave_position: 0.2, ..Settings::default() };
            let halfway = Settings { tall_fill: 0.5, ..s.clone() };
            let whole = Settings { tall_fill: 1.0, ..s.clone() };
            let old = framed(&s, w, h);
            let half = framed(&halfway, w, h);
            assert!((half.wave_scale - 0.5 * (old.wave_scale + whole.wave_scale)).abs() < 1e-6);
            assert_eq!(half.wave_position, s.wave_position);
            assert_eq!(framed(&whole, w, h), whole);
        }
    }
}
