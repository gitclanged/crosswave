//! Visualizer looks that people keep under a name.
//!
//! Choosing one copies its values into the ordinary settings, so the wallpaper itself never needs this list.

use std::fmt::Write as _;

use crate::built_in::STRONGEST;
use crate::settings::{DESCRIPTORS, MUSIC_MANUAL, Settings, music_key};

/// In characters. Longer names would not fit into the settings window.
pub const LONGEST_NAME: usize = 40;

pub const MAX_BYTES: usize = 1 << 20;
pub const MAX_PRESETS: usize = 1000;
pub const LIMIT: &str = "Keep presets.ini at or below 1 MiB and 1,000 presets.";

/// Starts the sections with unsaved settings. Names cannot start with it.
const UNSAVED: &str = "*";

/// In Wallpaper Engine's panel, the saved presets are further choices of `music_mode`: this and the name.
pub const CHOICE: &str = "saved:";

/// Whether presets hold this setting. They leave it to the user whether and how the visualizer runs, and where the colours
/// come from, as the built-in ones do.
fn holds(key: &str) -> bool {
    music_key(key) && !matches!(key, "music_enabled" | "music_mode" | SOURCE)
}

/// Presets of version 1.0.0 still mention it.
const SOURCE: &str = "music_color_source";

/// Everything that presets hold comes from `look`, and the rest from `settings`.
fn with_look(settings: &Settings, look: &Settings) -> Settings {
    let &Settings { music_enabled, music_mode, music_color_source, .. } = settings;
    Settings { music_enabled, music_mode, music_color_source, ..settings.with_music_from(look) }
}

/// Only what a preset holds, so that two looks can be compared.
fn look(settings: &Settings) -> Settings {
    with_look(&Settings::DEFAULT, settings)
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

/// A name as [`Presets::save`] keeps it: one line without spaces at its ends or stars at its start, and not too long. If
/// nothing is left of it, nothing is saved. Ask [`Presets::taken`] about this name, not about what was typed.
pub fn clean(name: &str) -> String {
    let name = name.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '*');
    let name: String = name.chars().take(LONGEST_NAME).map(|c| if c.is_control() { ' ' } else { c }).collect();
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

    /// Switches to Auto or to a built-in preset. Auto follows some of the user's own settings. If a saved preset has taken their
    /// place, they come back first.
    pub fn choose_mode(&mut self, mode: usize, place: &str, settings: &mut Settings) {
        if settings.music_mode == MUSIC_MANUAL {
            self.choose_own(place, settings);
        }
        settings.music_mode = mode;
    }

    /// The settings with a saved preset in place of the visualizer's. As with a built-in one, the user's strength counts on
    /// top of it. This is for a panel that keeps the user's own settings itself.
    pub fn wear(&self, name: &str, settings: &Settings) -> Option<Settings> {
        let entry = self.saved.iter().find(|entry| same(&entry.name, name))?;
        let mut worn = settings.clone();
        put(&entry.look, &mut worn);
        worn.music_strength = (settings.music_strength * entry.look.music_strength).min(STRONGEST);
        Some(worn)
    }

    /// Takes the chosen preset and the user's own settings apart. [`Self::wear`] puts them together to the same look.
    pub fn take_off(&self, settings: &Settings) -> (Option<&str>, Settings) {
        let mut own = settings.clone();
        let Some(name) = self.current(settings).filter(|_| settings.music_mode == MUSIC_MANUAL) else {
            return (None, own);
        };
        self.clone().choose_own("", &mut own);
        // The preset brings its strength. With another one on top, the look would not be the same.
        own.music_strength = Settings::DEFAULT.music_strength;
        (Some(name), own)
    }

    /// Without what only matters in the app.
    pub fn saved(&self) -> Self {
        Self { saved: self.saved.clone(), unsaved: Vec::new() }
    }

    /// The app and setup read user files. The page reads our expanded text, which can be larger.
    pub fn check_file(text: &str) -> Result<(), &'static str> {
        if text.len() > MAX_BYTES {
            return Err(LIMIT);
        }
        let mut counts = [0; 2];
        for line in text.trim_start_matches('\u{feff}').lines() {
            if let Some(section) = line.trim().strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let count = &mut counts[usize::from(section.trim_start().starts_with(UNSAVED))];
                *count += 1;
                if *count > MAX_PRESETS {
                    return Err(LIMIT);
                }
            }
        }
        Ok(())
    }

    /// Reads a file with a section for each preset. Problems are reported but never fatal. What a preset does not
    /// mention, such as settings of a later version, stays at its default.
    pub fn from_text(text: &str) -> (Self, Vec<String>) {
        let mut presets = Self::default();
        let mut problems = Vec::new();
        let mut current: Option<(bool, Entry)> = None;
        let mut keep = |entry: Option<(bool, Entry)>| match entry {
            Some((true, entry)) if !entry.name.is_empty() => presets.saved.push(entry),
            Some((false, entry)) => {
                presets.unsaved.retain(|known| known.name != entry.name);
                presets.unsaved.push(entry);
            }
            _ => {}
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
                (Some(_), Some((key, _))) if key.trim() == SOURCE => Ok(()),
                (Some(_), Some((key, _))) => Err(format!("not part of a preset: {}", key.trim())),
                (Some(_), None) => Err("expected `key = value`".to_owned()),
                (None, _) => Err("expected a name in square brackets first".to_owned()),
            };
            if let Err(problem) = result {
                problems.push(format!("line {}: {problem}", number + 1));
            }
        }
        keep(current);
        // Stable sorting keeps the last spelling and values of repeated names first.
        presets.saved.reverse();
        presets.sort();
        presets.saved.dedup_by(|a, b| same(&a.name, &b.name));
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
    *settings = Settings { music_mode: MUSIC_MANUAL, ..with_look(settings, look) };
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
    fn auto_gets_its_settings_back_after_a_visit_to_saved_presets() {
        let mut presets = Presets::default();
        presets.save("Club", &Settings { music_colors: 1.5, ..own(1.3) });
        let auto = Settings { music_mode: 0, music_colors: 0.0, ..own(1.0) };
        for mode in [0, 3] {
            let mut now = auto.clone();
            presets.choose("Club", "", &mut now);
            assert_eq!((now.music_colors, now.music_strength), (1.5, 1.3));
            presets.choose_mode(mode, "", &mut now);
            assert_eq!(now, Settings { music_mode: mode, ..auto.clone() });
        }
        // What has changed since has no name, so it stays and counts for Auto too.
        let mut now = auto.clone();
        presets.choose("Club", "", &mut now);
        now.music_colors = 0.7;
        presets.choose_mode(0, "", &mut now);
        assert_eq!((now.music_mode, now.music_colors, now.music_strength), (0, 0.7, 1.3));
        // From Auto to a built-in preset there is nothing to bring back.
        presets.choose_mode(5, "", &mut now);
        assert_eq!((now.music_mode, now.music_colors), (5, 0.7));
    }

    #[test]
    fn a_saved_preset_leaves_the_source_of_the_colours_to_the_user() {
        let mut presets = Presets::default();
        presets.save("Cover", &Settings { music_color_source: 1, ..own(1.3) });
        let mut now = Settings { music_color_source: 2, ..own(1.0) };
        presets.choose("Cover", "", &mut now);
        assert_eq!((now.music_color_source, now.music_strength), (2, 1.3));
        assert_eq!(presets.current(&now), Some("Cover"));
        presets.choose_own("", &mut now);
        assert_eq!((now.music_color_source, now.music_strength), (2, 1.0));
        assert!(!presets.to_text().contains(SOURCE));
        // Version 1.0.0 wrote it.
        let (old, problems) = Presets::from_text("[Cover]\nmusic_strength = 1.3\nmusic_color_source = cover\n");
        assert_eq!((old.current(&now), problems), (None, Vec::new()));
        assert_eq!(old.current(&own(1.3)), Some("Cover"));
    }

    #[test]
    fn a_panel_can_put_a_saved_preset_on_and_take_it_off() {
        let mut presets = Presets::default();
        presets.save("Club", &Settings { music_colors: 1.5, ..own(1.3) });
        // Without a name there is nothing to take off.
        assert_eq!(presets.take_off(&own(1.0)), (None, own(1.0)));
        let silk = Settings { music_mode: 2, music_colors: 1.5, ..own(1.3) };
        assert_eq!(presets.take_off(&silk), (None, silk.clone()));

        let mut now = Settings { music_colors: 0.2, ..own(0.5) };
        presets.choose("Club", "", &mut now);
        let (name, under) = presets.take_off(&now);
        assert_eq!((name, &under), (Some("Club"), &Settings { music_colors: 0.2, ..own(1.0) }));
        assert_eq!(presets.wear("club", &under).as_ref(), Some(&now));
        let strength = |own: Settings| presets.wear("club", &own).unwrap().music_strength;
        assert_eq!([0.0, 0.5, 2.0].map(|s| strength(own(s))), [0.0, 0.65, 2.0]);
        assert_eq!(presets.wear("gone", &under), None);
        // Nobody had settings of their own before.
        let presets = presets.saved();
        assert_eq!(presets.wear("Club", &presets.take_off(&now).1), Some(now));
    }

    #[test]
    fn names_are_unique_and_stay_in_order() {
        let mut presets = Presets::default();
        for name in ["zebra", "Apple", "mango", "APPLE", "", "  ", "*", "* * *", "* *x"] {
            presets.save(name, &own(1.0));
        }
        assert_eq!(presets.names().collect::<Vec<_>>(), ["APPLE", "mango", "x", "zebra"]);
        presets.rename("x", "* *Star*");
        assert_eq!(Presets::from_text(&presets.to_text()).0, presets);
        presets.remove("Star*");
        presets.rename("mango", "zebra");
        presets.rename("apple", "Yak [loud] = 1");
        assert_eq!(presets.names().collect::<Vec<_>>(), ["mango", "Yak [loud] = 1", "zebra"]);
        assert_eq!(Presets::from_text(&presets.to_text()).0, presets);
        presets.remove("MANGO");
        assert_eq!(presets.taken("ZEBRA"), Some("zebra"));
        assert_eq!(presets.names().count(), 2);
        assert_eq!(clean(&format!("* {}", "ü".repeat(99))).chars().count(), LONGEST_NAME);
        // What a dialog has to ask about before it saves.
        assert_eq!(["*Zebra ", "**", " \n"].map(clean), ["Zebra", "", ""]);
        assert_eq!(presets.taken(&clean("*Zebra ")), Some("zebra"));
    }

    #[test]
    fn file_limits_and_the_last_duplicate_wins() {
        let text = "[name]\n".repeat(MAX_PRESETS);
        assert!(Presets::check_file(&text).is_ok());
        assert_eq!(Presets::check_file(&(text + " [another] \n")), Err(LIMIT));
        assert!(Presets::check_file(&"a".repeat(MAX_BYTES)).is_ok());
        assert_eq!(Presets::check_file(&"a".repeat(MAX_BYTES + 1)), Err(LIMIT));
        let text = format!("[z]\n[{}]\n[Z]\nmusic_strength=1.5\n", "ü".repeat(100_000));
        let (presets, problems) = Presets::from_text(&text);
        assert!(problems.is_empty());
        assert!(presets.names().eq(["Z", &"ü".repeat(LONGEST_NAME)]));
        assert_eq!(presets.current(&own(1.5)), Some("Z"));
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
