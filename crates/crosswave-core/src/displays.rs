//! Settings that differ between the displays of one computer.
//!
//! A display only remembers what was changed for it. Everything else follows the shared settings.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::settings::{PER_DISPLAY, SetError, Settings, alignment_key, music_key};

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    /// Names the display across restarts.
    pub id: String,
    /// For people who read the file.
    pub name: String,
    /// Whether the wallpaper appears on this display.
    pub shown: bool,
    changes: BTreeMap<&'static str, String>,
}

impl Display {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self { id: id.into(), name: name.into(), shown: true, changes: BTreeMap::new() }
    }

    /// Whether this display looks like all others.
    pub fn is_plain(&self) -> bool {
        self.shown && self.changes.is_empty()
    }

    pub fn changed(&self, key: &str) -> bool {
        self.changes.contains_key(key)
    }

    /// Gives one setting its own value here.
    pub fn set(&mut self, key: &str, text: &str) -> Result<(), SetError> {
        let key = *PER_DISPLAY.iter().find(|known| **known == key).ok_or(SetError::UnknownKey)?;
        let mut checked = Settings::default();
        checked.set(key, text)?;
        self.changes.insert(key, checked.get(key).unwrap_or_default());
        Ok(())
    }

    /// Lets one setting follow the shared one again.
    pub fn follow(&mut self, key: &str) {
        self.changes.remove(key);
    }

    pub fn follow_picture(&mut self) {
        self.changes.retain(|key, _| alignment_key(key));
    }

    pub fn has_own_picture(&self) -> bool {
        self.changes.keys().any(|key| !alignment_key(key))
    }

    /// Only the full-screen editor changes the calibration, independently of picture overrides.
    pub fn align(&mut self, settings: &Settings) {
        for &key in PER_DISPLAY.iter().filter(|key| alignment_key(key)) {
            if settings.get(key) == Settings::DEFAULT.get(key) {
                self.follow(key);
            } else if let Some(value) = settings.get(key) {
                self.changes.insert(key, value);
            }
        }
    }

    /// Copy the preset on this display, keeping only differences from the shared values.
    pub fn adopt_preset(&mut self, shared: &Settings) {
        let mut own = self.apply(shared);
        if !own.has_preset() {
            return;
        }
        own.adopt_preset();
        self.take_music(&own, shared);
    }

    /// Takes all music settings from `own`, keeping only differences from the shared values.
    pub fn take_music(&mut self, own: &Settings, shared: &Settings) {
        for &key in PER_DISPLAY.iter().filter(|key| music_key(key)) {
            let value = own.get(key);
            if value == shared.get(key) {
                self.follow(key);
            } else if let Some(value) = value {
                self.changes.insert(key, value);
            }
        }
    }

    /// The settings for this display.
    pub fn apply(&self, shared: &Settings) -> Settings {
        let mut settings = shared.clone();
        for (key, value) in &self.changes {
            let _ = settings.set(key, value);
        }
        settings
    }
}

/// The settings for the display `id`, which may never have been seen before.
pub fn settings_for(displays: &[Display], id: &str, shared: &Settings) -> Settings {
    let mut settings = shared.clone();
    if !shared.seamless
        && let Some(display) = displays.iter().find(|d| d.id == id)
    {
        for (key, value) in &display.changes {
            if !alignment_key(key) {
                let _ = settings.set(key, value);
            }
        }
    }
    settings
}

/// The settings for a simulation that several displays draw: the shared ones, with enough sparkles for every display.
pub fn shared_motion<'a>(shared: &Settings, views: impl IntoIterator<Item = &'a Settings>) -> Settings {
    let most = views.into_iter().filter(|view| view.sparkles_enabled).map(|view| view.sparkle_count).reduce(f32::max);
    Settings { sparkles_enabled: most.is_some(), sparkle_count: most.unwrap_or(shared.sparkle_count), ..shared.clone() }
}

/// Whether the wallpaper appears on the display `id`.
pub fn shown(displays: &[Display], id: &str) -> bool {
    displays.iter().find(|d| d.id == id).is_none_or(|d| d.shown)
}

/// Reads a settings file with sections for single displays. Problems are reported but never fatal.
pub fn from_text(text: &str) -> (Settings, Vec<Display>, Vec<String>) {
    let mut shared = String::new();
    let mut displays: Vec<Display> = Vec::new();
    let mut problems = Vec::new();
    let mut current = None;
    for (number, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        let section = trimmed.strip_prefix('[').and_then(|rest| rest.strip_suffix(']'));
        if let Some(section) = section {
            current = section.strip_prefix("Display ").map(str::trim).filter(|id| !id.is_empty()).map(|id| {
                displays.iter().position(|d| d.id == id).unwrap_or_else(|| {
                    displays.push(Display::new(id, ""));
                    displays.len() - 1
                })
            });
        }
        let Some(index) = current else {
            shared.push_str(line);
            shared.push('\n');
            continue;
        };
        // An empty line keeps the numbers in the shared part's messages right.
        shared.push('\n');
        if section.is_some() || trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let display = &mut displays[index];
        let result = match trimmed.split_once('=').map(|(key, value)| (key.trim(), value.trim())) {
            Some(("name", value)) => {
                value.clone_into(&mut display.name);
                Ok(())
            }
            Some(("show", value @ ("true" | "false"))) => {
                display.shown = value == "true";
                Ok(())
            }
            Some((key, value)) => display.set(key, value).map_err(|e| format!("{e}: {key}")),
            None => Err("expected `key = value`".to_owned()),
        };
        if let Err(problem) = result {
            problems.push(format!("line {}: {problem}", number + 1));
        }
    }
    let (settings, more) = Settings::from_text(&shared);
    problems.extend(more);
    (settings, displays, problems)
}

/// Writes a settings file that [`from_text`] reads back.
pub fn to_text(shared: &Settings, displays: &[Display]) -> String {
    let mut out = shared.to_text();
    for display in displays.iter().filter(|d| !d.is_plain()) {
        let _ = writeln!(out, "\n[Display {}]", display.id);
        out += "# What differs on this display. Delete a line to follow the shared setting again. Those that begin with desk_\n";
        out += "# come from Align and have no shared setting. Without them, the display's own size and place count.\n";
        let _ = writeln!(out, "name = {}", display.name);
        let _ = writeln!(out, "show = {}", display.shown);
        for (key, value) in &display.changes {
            let _ = writeln!(out, "{key} = {value}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{DESCRIPTORS, Kind, PICTURE};

    #[test]
    fn only_changes_are_kept_and_everything_else_follows() {
        let mut display = Display::new("A", "Left");
        assert!(display.is_plain());
        display.set("wave_scale", "1.5").unwrap();
        let shared = Settings { wave_scale: 0.7, glare: 2.0, ..Settings::default() };
        let own = display.apply(&shared);
        assert_eq!((own.wave_scale, own.glare), (1.5, 2.0));
        display.follow("wave_scale");
        assert!(display.is_plain());
        assert_eq!(display.apply(&shared), shared);
    }

    #[test]
    fn only_picture_music_and_alignment_can_differ() {
        let mut display = Display::new("A", "");
        assert_eq!(display.set("wave_speed", "2"), Err(SetError::UnknownKey));
        assert_eq!(display.set("wave_scale", "big"), Err(SetError::InvalidValue));
        display.set("wave_scale", "1000").unwrap();
        assert!(display.apply(&Settings::default()).wave_scale < 10.0);
        for key in PER_DISPLAY {
            let value = Settings::default().get(key).expect("unknown setting");
            display.set(key, &value).unwrap();
        }
        for d in DESCRIPTORS {
            let music = d.key.starts_with("music_");
            assert_eq!(PER_DISPLAY.contains(&d.key), music || PICTURE.contains(&d.key) || alignment_key(d.key));
            let mut changed = Settings::default();
            let value = match d.kind {
                Kind::Toggle { default } => (!default).to_string(),
                Kind::Slider { default, min, max, .. } => if default == min { max } else { min }.to_string(),
                Kind::Choice { default, options } => options[(default + 1) % options.len()].0.to_owned(),
                Kind::Color { .. } => "#010203".to_owned(),
            };
            changed.set(d.key, &value).unwrap();
            assert_eq!(!Settings::default().same_music(&changed), music, "{}", d.key);
        }
    }

    #[test]
    fn the_simulation_has_enough_sparkles_for_every_display() {
        let shared = Settings { sparkle_count: 0.5, glare: 2.0, ..Settings::default() };
        let many = Settings { sparkle_count: 3.0, glare: 0.0, ..shared.clone() };
        let none = Settings { sparkle_count: 5.0, sparkles_enabled: false, ..shared.clone() };
        assert_eq!(shared_motion(&shared, [&shared]), shared);
        assert_eq!(shared_motion(&shared, [&shared, &many, &none]), Settings { sparkle_count: 3.0, ..shared.clone() });
        assert!(!shared_motion(&shared, [&none]).sparkles_enabled);
    }

    #[test]
    fn files_round_trip() {
        let shared = Settings { glare: 2.0, ..Settings::default() };
        let mut left = Display::new("DELA0#4&1f2e&0&UID4352", "Dell U2720Q");
        left.set("wave_tilt", "-20").unwrap();
        left.set("music_enabled", "true").unwrap();
        left.set("music_mode", "manual").unwrap();
        left.set("music_wave_range", "bass").unwrap();
        left.set("music_smoothness", "0.2").unwrap();
        let mut right = Display::new("GSM1", "");
        right.shown = false;
        let plain = Display::new("SAM9", "Samsung");
        let text = to_text(&shared, &[left.clone(), right.clone(), plain]);
        assert!(!text.split_once("[Display ").unwrap().1.contains("music_strength"));
        assert_eq!(from_text(&text), (shared, vec![left, right], vec![]));
    }

    #[test]
    fn alignment_and_separate_looks_survive_each_other() {
        let mut display = Display::new("A", "Left");
        display.set("music_enabled", "true").unwrap();
        display.set("rotation", "90").unwrap();
        let edit = Settings { desk_x: -19.75, desk_y: 1.25, desk_scale: 1.123, desk_delay: 17., ..Settings::default() };
        display.align(&edit);
        let shared = Settings { seamless: true, ..Settings::default() };
        let text = to_text(&shared, &[display.clone()]);
        assert!(!text.split_once("[Display A]").unwrap().0.contains("desk_"));
        let (read, mut displays, problems) = from_text(&text);
        assert!(problems.is_empty());
        assert_eq!(read, shared);
        assert_eq!(displays, [display]);
        assert_eq!(settings_for(&displays, "A", &shared), shared);
        let separate = settings_for(&displays, "A", &Settings::DEFAULT);
        assert!(separate.music_enabled);
        assert_eq!((separate.rotation, separate.desk_delay), (1, 0.));
        displays[0].follow_picture();
        assert_eq!(displays[0].apply(&Settings::DEFAULT), edit);
        displays[0].align(&Settings::DEFAULT);
        assert!(displays[0].is_plain());
    }

    #[test]
    fn a_local_preset_changes_only_that_displays_music() {
        let shared = Settings::default();
        let mut display = Display::new("Left", "");
        display.set("music_enabled", "true").unwrap();
        display.set("music_mode", "subwoofer").unwrap();
        display.set("wave_scale", "1.2").unwrap();
        display.set("music_strength", "0.7").unwrap();
        display.set("music_shimmer", "1.6").unwrap();
        let mut expected = display.apply(&shared);
        expected.adopt_preset();
        display.adopt_preset(&shared);
        assert_eq!(display.apply(&shared), expected);
        assert_eq!(expected.get("music_wave_range").as_deref(), Some("bass"));
        for d in DESCRIPTORS {
            assert_eq!(display.changed(d.key), expected.get(d.key) != shared.get(d.key), "{}", d.key);
        }
        display.follow("music_strength");
        assert_eq!(display.apply(&shared).music_strength, shared.music_strength);
        assert!(!shared.music_enabled);
    }

    #[test]
    fn a_shared_section_may_follow_a_display() {
        let text = "glare = 2\n[Display X]\nwave_scale = 2\nshow = maybe\nbogus\n[Wave]\nwave_speed = 3\nnope = 1\n";
        let (shared, displays, problems) = from_text(text);
        assert_eq!((shared.glare, shared.wave_speed, shared.wave_scale), (2.0, 3.0, 1.0));
        assert_eq!(displays.len(), 1);
        assert_eq!(displays[0].apply(&shared).wave_scale, 2.0);
        assert_eq!(problems.len(), 3);
        assert!(problems[0].starts_with("line 4:") && problems[2].starts_with("line 8:"), "{problems:?}");
    }
}
