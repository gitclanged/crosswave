//! Vsync timestamps are monotonic. Wall time enters the scene separately.
use crosswave_core::settings::Settings;

const SECOND: u64 = 1_000_000_000;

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
    last: Option<u64>,
    due: u64,
    period: u64,
    mode: Mode,
}

impl Playback {
    /// Called on every visibility, power or settings change. A paused surface still needs one image.
    pub fn start(&mut self, settings: &Settings, saver: bool, hz: f32) {
        self.mode = if saver && settings.pause_on_battery { Mode::Still } else { Mode::Animate };
        self.period = settings
            .frame_rate_cap()
            .filter(|rate| hz <= 0.0 || (*rate as f32) < hz)
            .map_or(0, |rate| SECOND / u64::from(rate));
        self.due = 0;
    }

    pub fn stop(&mut self) {
        self.mode = Mode::Asleep;
        self.last = None;
        self.due = 0;
    }

    pub fn tick(&mut self, now: u64) -> Frame {
        match self.mode {
            Mode::Asleep => return Frame::Sleep,
            Mode::Still => {
                self.stop();
                return Frame::Draw { elapsed_ns: 0, next_ns: None };
            }
            Mode::Animate => {}
        }
        // Account for timestamp quantisation without shifting the deadlines.
        if now.saturating_add(100_000) < self.due {
            return Frame::Wait(self.due - now);
        }
        let elapsed_ns = self.last.replace(now).map_or(0, |prev| now.saturating_sub(prev).min(SECOND));
        let wait = if self.period == 0 || self.due == 0 {
            self.period
        } else if self.due > now {
            self.due - now + self.period
        } else {
            self.period - (now - self.due) % self.period
        };
        self.due = now.saturating_add(wait);
        Frame::Draw { elapsed_ns, next_ns: Some(wait) }
    }
}

/// Keep the central square of the console view on tall screens. The scene already
/// scales uniformly to cover the screen and applies the vertical shift after scaling.
pub fn framed(settings: &Settings, width: u32, height: u32) -> Settings {
    let mut s = settings.clone();
    if width < height {
        s.wave_scale *= width.max(1) as f32 / height as f32;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_vsync_or_distributes_caps_without_drift() {
        for hz in [60, 90, 120, 144, 165] {
            for cap in [None, Some(1), Some(30), Some(60), Some(144)] {
                let mut p = Playback::default();
                let s = Settings {
                    limit_frame_rate: cap.is_some(),
                    frame_rate: cap.unwrap_or(60) as f32,
                    ..Settings::default()
                };
                p.start(&s, false, hz as f32);
                let count = (0..10 * hz).filter(|n| matches!(p.tick(n * SECOND / hz), Frame::Draw { .. })).count();
                assert_eq!(count, 10 * hz.min(cap.unwrap_or(hz)) as usize, "{hz}, {cap:?}");
            }
        }
    }

    #[test]
    fn a_stall_skips_missed_deadlines_and_default_power_saver_still_animates() {
        let mut p = Playback::default();
        let s = Settings { limit_frame_rate: true, frame_rate: 30., ..Settings::default() };
        p.start(&s, true, 120.);
        let _ = p.tick(0);
        assert_eq!(p.tick(SECOND / 120), Frame::Wait(SECOND / 30 - SECOND / 120));
        assert!(matches!(p.tick(30 * SECOND), Frame::Draw { elapsed_ns: SECOND, next_ns: Some(1..) }));
        assert!(matches!(p.tick(30 * SECOND + 1), Frame::Wait(_)));
    }

    #[test]
    fn pause_needs_one_frame_then_no_callbacks_or_resume_burst() {
        let mut p = Playback::default();
        let s = Settings { pause_on_battery: true, ..Settings::default() };
        p.start(&s, true, 120.);
        assert_eq!(p.tick(1), Frame::Draw { elapsed_ns: 0, next_ns: None });
        assert_eq!(p.tick(2), Frame::Sleep);
        p.start(&s, false, 120.);
        assert_eq!(p.tick(100 * SECOND), Frame::Draw { elapsed_ns: 0, next_ns: Some(0) });
        p.stop();
        assert_eq!(p.tick(101 * SECOND), Frame::Sleep);
        p.start(&s, false, 120.);
        assert_eq!(p.tick(101 * SECOND), Frame::Draw { elapsed_ns: 0, next_ns: Some(0) });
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
}
