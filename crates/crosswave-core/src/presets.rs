//! Visualizer looks that people keep under a name.
//!
//! Choosing one copies its values into the ordinary settings, so the wallpaper itself never needs this list.

use std::fmt::Write as _;

use crate::settings::{DESCRIPTORS, MUSIC_MANUAL, Settings, music_key};

/// In characters. Longer names would not fit into the settings window.
pub const LONGEST_NAME: usize = 40;

/// Starts the sections with unsaved settings. Names cannot start with it.
const UNSAVED: &str = "*";

/// Whether presets hold this setting. They leave it to the user whether and how the visualizer runs.
fn holds(key: &str) -> bool {
    music_key(key) && !matches!(key, "music_enabled" | "music_mode")
}

/// Only what a preset holds, so that two looks can be compared.
fn look(settings: &Settings) -> Settings {
    let base = Settings::default();
    let (music_enabled, music_mode) = (base.music_enabled, base.music_mode);
    Settings { music_enabled, music_mode, ..base.with_music_from(settings) }
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    name: String,
    look: Settings,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presets {
    /// Sorted by name.
    saved: Vec<Entry>,
    /// What people had set up themselves before they chose a saved preset. The name is a display's, or empty.
    unsaved: Vec<Entry>,
}

/// A name as it can be kept: one line without spaces at its ends, and not too long.
pub fn clean(name: &str) -> String {
    let line: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let name: String = line.trim().trim_start_matches(UNSAVED).trim_start().chars().take(LONGEST_NAME).collect();
    name.trim_end().to_owned()
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Presets {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.saved.iter().map(|entry| &*entry.name)
    }

    /// The saved name that `name` would replace. Upper and lower case count as the same.
    pub fn taken(&self, name: &str) -> Option<&str> {
        self.names().find(|known| same(known, name))
    }

    /// The saved preset that looks exactly like the user's own settings.
    pub fn current(&self, settings: &Settings) -> Option<&str> {
        let look = look(settings);
        self.saved.iter().find(|entry| entry.look == look).map(|entry| &*entry.name)
    }

    /// Keeps the visualizer's settings. A preset of the same name is replaced.
    pub fn save(&mut self, name: &str, settings: &Settings) {
        let name = clean(name);
        if !name.is_empty() {
            self.remove(&name);
            self.saved.push(Entry { name, look: look(settings) });
            self.sort();
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.saved.retain(|entry| !same(&entry.name, name));
    }

    /// Does nothing if another preset has the new name.
    pub fn rename(&mut self, old: &str, new: &str) {
        let new = clean(new);
        if new.is_empty() || (!same(old, &new) && self.taken(&new).is_some()) {
            return;
        }
        if let Some(entry) = self.saved.iter_mut().find(|entry| same(&entry.name, old)) {
            entry.name = new;
            self.sort();
        }
    }

    fn sort(&mut self) {
        self.saved.sort_by_cached_key(|entry| entry.name.to_lowercase());
    }

    /// Switches to a saved preset. `place` is the display that changes, or empty for all of them: what was set up there
    /// without a name is kept until the next time.
    pub fn choose(&mut self, name: &str, place: &str, settings: &mut Settings) {
        let Some(chosen) = self.saved.iter().find(|entry| same(&entry.name, name)).map(|entry| entry.look.clone())
        else {
            return;
        };
        if self.current(settings).is_none() {
            self.unsaved.retain(|entry| entry.name != place);
            self.unsaved.push(Entry { name: place.to_owned(), look: look(settings) });
        }
        put(&chosen, settings);
    }

    /// Whether there is anything without a name to go back to.
    pub fn has_own(&self, place: &str, settings: &Settings) -> bool {
        self.current(settings).is_none() || self.unsaved.iter().any(|entry| entry.name == place)
    }

    /// Switches to what the user had set up before they chose a saved preset.
    pub fn choose_own(&mut self, place: &str, settings: &mut Settings) {
        let index = self.unsaved.iter().position(|entry| entry.name == place);
        if self.current(settings).is_some()
            && let Some(index) = index
        {
            put(&self.unsaved.remove(index).look, settings);
        }
        settings.music_mode = MUSIC_MANUAL;
    }

    /// Reads a file with a section for each preset. Problems are reported but never fatal. What a preset does not
    /// mention, such as settings of a later version, stays at its default.
    pub fn from_text(text: &str) -> (Self, Vec<String>) {
        let mut presets = Self::default();
        let mut problems = Vec::new();
        let mut current: Option<(bool, Entry)> = None;
        let mut keep = |entry: Option<(bool, Entry)>| match entry {
            Some((true, entry)) => presets.save(&entry.name, &entry.look),
            Some((false, entry)) => {
                presets.unsaved.retain(|known| known.name != entry.name);
                presets.unsaved.push(entry);
            }
            None => {}
        };
        for (number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if let Some(section) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
                let (saved, name) = match section.trim().strip_prefix(UNSAVED) {
                    Some(place) => (false, place.trim().to_owned()),
                    None => (true, clean(section)),
                };
                keep(current.replace((saved, Entry { name, look: Settings::default() })));
                continue;
            }
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let result = match (&mut current, line.split_once('=')) {
                (Some((_, entry)), Some((key, value))) if holds(key.trim()) => {
                    entry.look.set(key.trim(), value.trim()).map_err(|e| format!("{e}: {}", key.trim()))
                }
                (Some(_), Some((key, _))) => Err(format!("not part of a preset: {}", key.trim())),
                (Some(_), None) => Err("expected `key = value`".to_owned()),
                (None, _) => Err("expected a name in square brackets first".to_owned()),
            };
            if let Err(problem) = result {
                problems.push(format!("line {}: {problem}", number + 1));
            }
        }
        keep(current);
        (presets, problems)
    }

    /// Writes a file that [`Self::from_text`] reads back.
    pub fn to_text(&self) -> String {
        let mut out =
            "# Visualizer presets saved in Crosswave. Sections with a star keep settings without a name.\n".to_owned();
        let sections = self.saved.iter().map(|entry| ("", entry));
        for (mark, entry) in sections.chain(self.unsaved.iter().map(|entry| (UNSAVED, entry))) {
            let _ = writeln!(out, "\n[{mark}{}]", entry.name);
            for key in DESCRIPTORS.iter().map(|d| d.key).filter(|key| holds(key)) {
                let _ = writeln!(out, "{key} = {}", entry.look.get(key).unwrap_or_default());
            }
        }
        out
    }
}

/// Replaces the user's own look.
fn put(look: &Settings, settings: &mut Settings) {
    let (music_enabled, music_mode) = (settings.music_enabled, MUSIC_MANUAL);
    *settings = Settings { music_enabled, music_mode, ..settings.with_music_from(look) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(strength: f32) -> Settings {
        Settings {
            music_enabled: true,
            music_mode: MUSIC_MANUAL,
            music_strength: strength,
            wave_speed: 1.5,
            ..Settings::default()
        }
    }

    #[test]
    fn a_saved_preset_brings_back_every_setting_of_the_visualizer_and_nothing_else() {
        let mut presets = Presets::default();
        let bass = Settings { music_wave_range: 1, music_ribbons: 4.0, ..own(1.5) };
        presets.save(" Just bass\n", &bass);
        assert_eq!(presets.current(&bass), Some("Just bass"));
        let mut now = Settings { music_mode: 3, wave_speed: 0.5, ..own(1.0) };
        presets.choose("just BASS", "", &mut now);
        assert_eq!(now, Settings { wave_speed: 0.5, ..bass });
        now.music_ribbons = 3.0;
        assert_eq!(presets.current(&now), None);
    }

    #[test]
    fn unsaved_settings_survive_a_visit_to_saved_presets() {
        let mut presets = Presets::default();
        presets.save("A", &own(0.5));
        presets.save("B", &own(0.6));
        let mut now = own(1.7);
        presets.choose("A", "", &mut now);
        presets.choose("B", "", &mut now);
        assert_eq!((now.music_strength, presets.has_own("", &now)), (0.6, true));
        // Other displays have unsaved settings of their own.
        assert!(!presets.has_own("left", &now));
        let (mut presets, problems) = Presets::from_text(&presets.to_text());
        assert!(problems.is_empty(), "{problems:?}");
        presets.choose_own("", &mut now);
        assert_eq!(now, own(1.7));
        presets.choose_own("", &mut now);
        assert_eq!(now, own(1.7));
    }

    #[test]
    fn names_are_unique_and_stay_in_order() {
        let mut presets = Presets::default();
        for name in ["zebra", "Apple", "mango", "APPLE", "", "  ", "*"] {
            presets.save(name, &own(1.0));
        }
        assert_eq!(presets.names().collect::<Vec<_>>(), ["APPLE", "mango", "zebra"]);
        presets.rename("mango", "zebra");
        presets.rename("apple", "Yak [loud] = 1");
        assert_eq!(presets.names().collect::<Vec<_>>(), ["mango", "Yak [loud] = 1", "zebra"]);
        assert_eq!(Presets::from_text(&presets.to_text()).0, presets);
        presets.remove("MANGO");
        assert_eq!(presets.taken("ZEBRA"), Some("zebra"));
        assert_eq!(presets.names().count(), 2);
        assert_eq!(clean(&format!("* {}", "ü".repeat(99))).chars().count(), LONGEST_NAME);
    }

    #[test]
    fn a_damaged_file_keeps_what_can_be_read() {
        let text = "\u{feff}music_strength = 1\n[Mine]\nmusic_strength = 1.5\nbrightness = 2\nmusic_form = nothing\nword\n[]\n[x";
        let (presets, problems) = Presets::from_text(text);
        assert_eq!(presets.names().collect::<Vec<_>>(), ["Mine"]);
        assert_eq!(presets.current(&own(1.5)), Some("Mine"));
        assert_eq!(problems.len(), 5, "{problems:?}");
    }
}
