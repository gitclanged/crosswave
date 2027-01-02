//! What the settings window shows, derived from the table of settings. Its order is also the order of pages and cards.
use crosswave_core::settings::{DESCRIPTORS, Descriptor, Kind, Scope, Settings, fits};
use crosswave_ui::glyph;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Group(&'static str),
    Displays,
    General,
}

impl Default for Page {
    fn default() -> Self {
        Self::Group(DESCRIPTORS[0].group)
    }
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Self::Group(name) => name,
            Self::Displays => "Displays",
            Self::General => "General",
        }
    }

    pub fn icon(self) -> char {
        match self {
            Self::Group("Colors") => glyph::COLOUR,
            Self::Group("Wave") => glyph::WAVE,
            Self::Group("Sparkles") => glyph::SPARKLE,
            Self::Group("Effects") => glyph::EFFECTS,
            Self::Group("Music") => glyph::MUSIC,
            Self::Group("Performance") => glyph::SPEED,
            Self::Displays => glyph::DISPLAY,
            Self::Group(_) | Self::General => glyph::SETTINGS,
        }
    }
}

pub fn pages() -> Vec<Page> {
    let mut pages = Vec::new();
    for d in DESCRIPTORS.iter().filter(|d| d.scope != Scope::EngineOnly && d.group != Page::Displays.title()) {
        if !pages.contains(&Page::Group(d.group)) {
            pages.push(Page::Group(d.group));
        }
    }
    pages.extend([Page::Displays, Page::General]);
    pages
}

/// The symbol on a setting's card.
pub fn icon(key: &str) -> char {
    match key {
        "seamless" => glyph::DISPLAY,
        _ if crosswave_core::settings::alignment_key(key) => glyph::POSITION,
        "month" => glyph::CALENDAR,
        "time_of_day" | "color_night" | "music_settle" => glyph::CLOCK,
        "color_mode"
        | "color_top"
        | "color_bottom"
        | "color_night_top"
        | "color_night_bottom"
        | "wave_color"
        | "sparkle_color"
        | "hue_shift"
        | "music_afterglow_colors"
        | "music_colors"
        | "music_color_source"
        | "music_color_shape" => glyph::COLOUR,
        "hue_cycle" => glyph::CYCLE,
        "saturation" => glyph::DROP,
        "brightness" | "wave_brightness" | "sparkle_brightness" | "glare" | "wave_edge_glow" | "music_light"
        | "music_afterglow" | "music_darkness" => glyph::BRIGHTNESS,
        "wave_enabled" | "wave_thickness" | "music_form" | "music_ribbons" | "music_ribbon_form" | "music_ripples"
        | "music_ripple_way" | "music_riffs" => glyph::WAVE,
        "wave_height" | "sparkle_drift" | "music_wave" | "music_dance" => glyph::HEIGHT,
        "wave_position" | "wave_offset" | "sparkle_spread" | "music_spread" => glyph::POSITION,
        "wave_scale" | "tall_fill" | "sparkle_size" | "sparkle_variety" | "music_sizes" => glyph::SIZE,
        "wave_tilt" | "wave_twist" | "rotation" | "music_flow" | "music_spin" => glyph::ROTATE,
        "sparkles_enabled" | "sparkle_count" | "music_sparkles" | "music_births" | "music_shimmer" => glyph::SPARKLE,
        "wave_speed" | "sparkle_speed" | "music_speed" | "music_smoothness" | "limit_frame_rate" | "frame_rate"
        | "calm_frame_rate" => glyph::SPEED,
        "boot_intro" => glyph::PLAY,
        "render_scale" => glyph::RESOLUTION,
        "suspend_while_gaming" => glyph::GAME,
        "pause_when_covered" => glyph::PAUSE,
        "pause_on_battery" => glyph::BATTERY,
        "music_wave_range" | "music_sparkle_range" | "music_color_range" | "music_dynamics" => glyph::EQUALIZER,
        _ if key.starts_with("music") => glyph::MUSIC,
        _ => glyph::SETTINGS,
    }
}

/// The label where settings of several pages stand together.
pub fn full_label(d: &Descriptor) -> Cow<'static, str> {
    let part = match d.group {
        // Its label speaks of the screen, so it needs no word about the wave.
        "Wave" if d.key != "tall_fill" => "Wave",
        "Sparkles" => "Sparkle",
        _ => return d.label.into(),
    };
    let label = d.label.to_lowercase();
    if label.contains(&part.to_lowercase()) { d.label.into() } else { format!("{part} {label}").into() }
}

/// Whether a setting belongs on the page of `group`.
pub fn listed(d: &Descriptor, group: &str) -> bool {
    d.scope != Scope::EngineOnly && d.group == group
}

/// Whether a setting has any effect now.
pub fn enabled(d: &Descriptor, settings: &Settings) -> bool {
    d.visible_if
        .is_none_or(|(key, expected)| has(settings, key, expected) && parent(key).is_none_or(|p| enabled(p, settings)))
}

fn has(settings: &Settings, key: &str, expected: &str) -> bool {
    settings.get(key).is_some_and(|value| fits(expected, &value))
}

fn parent(key: &str) -> Option<&'static Descriptor> {
    DESCRIPTORS.iter().find(|p| p.key == key)
}

/// Settings that depend on a switch stay in place and turn grey, so that nothing jumps. Those that depend on a choice
/// make way for the ones that fit it.
pub fn visible(d: &Descriptor, settings: &Settings) -> bool {
    d.visible_if.is_none_or(|(key, expected)| {
        let Some(parent) = parent(key) else { return true };
        let stays = matches!(parent.kind, Kind::Toggle { .. });
        (stays || has(settings, key, expected)) && visible(parent, settings)
    })
}

/// Whether anything on the page of `group` is not at its default.
pub fn differs(settings: &Settings, group: &str) -> bool {
    let defaults = Settings::default();
    DESCRIPTORS.iter().any(|d| listed(d, group) && settings.get(d.key) != defaults.get(d.key))
}

pub fn reset(settings: &mut Settings, group: &str) {
    let defaults = Settings::default();
    // Include conditional fields even when the current mode hides them.
    for d in DESCRIPTORS.iter().filter(|d| d.group == group) {
        if let Some(value) = defaults.get(d.key) {
            let _ = settings.set(d.key, &value);
        }
    }
}

#[derive(Clone, Copy)]
pub struct Scale {
    min: f64,
    max: f64,
    step: f64,
    pub last: i32,
    /// Above 1, low values get more room, which puts the default in the middle.
    pub curve: f32,
}

impl Scale {
    pub fn for_kind(kind: Kind) -> Option<Self> {
        let Kind::Slider { min, max, step, default } = kind else { return None };
        let share = (default - min) / (max - min);
        let curve = if share > 0. && share < 0.5 { share.ln() / 0.5_f32.ln() } else { 1. };
        // Use the decimal step as written. Accumulating binary f32 steps
        // would expose e.g. 1.3000001 in both the edit and the file.
        let [min, max, step] = [min, max, step].map(|v| v.to_string().parse::<f64>().unwrap_or(v as f64));
        Some(Self { min, max, step, last: ((max - min) / step).round() as i32, curve })
    }

    pub fn position(self, text: &str) -> Option<i32> {
        let value = text.trim().parse::<f64>().ok().filter(|n| n.is_finite())?;
        // Round decimal half steps up even just below a binary boundary.
        let ticks = (value.clamp(self.min, self.max) - self.min) / self.step;
        Some(((ticks + 1e-9).round() as i32).clamp(0, self.last))
    }

    pub fn value(self, pos: i32) -> String {
        let value = self.min + f64::from(pos.clamp(0, self.last)) * self.step;
        let value = if value.abs() < self.step * 1e-9 { 0.0 } else { value };
        (value.clamp(self.min, self.max) as f32).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_has_one_page_and_a_symbol() {
        let mut count = 0;
        for page in pages() {
            assert!(matches!(page, Page::General) || page.icon() != glyph::SETTINGS, "{page:?}");
            count += DESCRIPTORS.iter().filter(|d| listed(d, page.title())).count();
        }
        assert_eq!(count, DESCRIPTORS.iter().filter(|d| d.scope != Scope::EngineOnly).count());
        for d in DESCRIPTORS.iter().filter(|d| d.scope != Scope::EngineOnly) {
            assert_ne!(icon(d.key), glyph::SETTINGS, "{}", d.key);
        }
    }

    #[test]
    fn slider_ticks_round_trip_and_snap_on_both_sides() {
        for d in DESCRIPTORS {
            let Kind::Slider { default, min, max, .. } = d.kind else { continue };
            let s = Scale::for_kind(d.kind).unwrap();
            assert_eq!(s.value(0), min.to_string());
            assert_eq!(s.value(s.last), max.to_string());
            assert_eq!(s.value(s.position(&default.to_string()).unwrap()), default.to_string());
            assert_eq!(s.position("-1e20"), Some(0));
            assert_eq!(s.position("1e20"), Some(s.last));
            for bad in ["", "-", "NaN", "inf", "1.."] {
                assert_eq!(s.position(bad), None);
            }
            for pos in 0..=s.last {
                assert_eq!(s.position(&s.value(pos)), Some(pos), "{}", d.key);
                if pos < s.last {
                    for (part, delta) in [(0.49, 0), (0.5, 1), (0.51, 1)] {
                        let value = s.min + (pos as f64 + part) * s.step;
                        assert_eq!(s.position(&value.to_string()), Some(pos + delta), "{}", d.key);
                    }
                }
            }
        }
    }

    #[test]
    fn dependencies_and_page_reset_follow_the_table() {
        for d in DESCRIPTORS {
            let Some((key, expected)) = d.visible_if else {
                assert!(enabled(d, &Settings::default()), "{}", d.key);
                continue;
            };
            let mut settings = Settings::default();
            let parent = DESCRIPTORS.iter().find(|p| p.key == key).unwrap();
            if let Some((key, value)) = parent.visible_if {
                settings.set(key, value).unwrap();
            }
            settings.set(key, expected.split('|').next().unwrap()).unwrap();
            assert!(enabled(d, &settings) && visible(d, &settings));
            let values: Vec<&str> = match parent.kind {
                Kind::Choice { options, .. } => options.iter().map(|(value, _)| *value).collect(),
                _ => vec!["true", "false"],
            };
            for value in values {
                settings.set(key, value).unwrap();
                assert_eq!(enabled(d, &settings), fits(expected, value));
                let stays = matches!(parent.kind, Kind::Toggle { .. });
                assert_eq!(visible(d, &settings), fits(expected, value) || stays);
                assert_eq!(differs(&settings, parent.group), settings != Settings::default());
            }
            reset(&mut settings, parent.group);
            assert_eq!(settings, Settings::default());
        }
    }

    #[test]
    fn defaults_sit_in_the_middle_of_uneven_sliders() {
        for d in DESCRIPTORS {
            let Kind::Slider { default, min, max, .. } = d.kind else { continue };
            let scale = Scale::for_kind(d.kind).unwrap();
            let share = ((default - min) / (max - min)).powf(1. / scale.curve);
            assert!(default == min || (0.49..=1.0).contains(&share), "{} {share}", d.key);
        }
    }
}
