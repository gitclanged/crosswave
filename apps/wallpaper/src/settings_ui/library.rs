//! The file with the user's own presets, and how these stand in the list beside the built-in ones.
use crosswave_core::{
    presets::Presets,
    settings::{DESCRIPTORS, Kind, MUSIC_MANUAL, Settings},
};
use std::{
    ops::Deref,
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    /// A value of the setting: automatic, the user's own settings or a built-in preset.
    Mode(usize),
    Saved(&'static str),
}

pub struct Rows {
    pub rows: Vec<Row>,
    pub labels: Rc<[&'static str]>,
    /// Headings above some of the rows.
    pub groups: Rc<[(usize, &'static str)]>,
    pub index: usize,
}

/// The panel uses the current list. An export needs to be able to read a newer copy from the same file.
#[derive(Debug, PartialEq)]
pub struct PresetFile {
    pub path: PathBuf,
    data: Presets,
}

impl Deref for PresetFile {
    type Target = Presets;

    fn deref(&self) -> &Presets {
        &self.data
    }
}

pub struct Library {
    presets: PresetFile,
    /// Drop-down lists need their labels for as long as the program runs. The few bytes of a new name stay in memory.
    names: Vec<&'static str>,
    /// For people: why the last change did not work.
    pub problem: Option<String>,
}

/// The names of the modes, in the order of their values.
fn modes() -> impl Iterator<Item = &'static str> {
    let options = DESCRIPTORS.iter().find(|d| d.key == "music_mode").map_or(&[][..], |d| match d.kind {
        Kind::Choice { options, .. } => options,
        _ => &[],
    });
    options.iter().map(|(_, label)| *label)
}

impl Library {
    /// Opens `presets.ini` in the folder of the settings file. It only exists once there is a preset.
    pub fn open(settings: &Path) -> Self {
        let path = settings.with_file_name("presets.ini");
        let mut library =
            Self { presets: PresetFile { path, data: Presets::default() }, names: Vec::new(), problem: None };
        library.load();
        library
    }

    fn load(&mut self) -> bool {
        match crosswave_export::read_presets(&self.presets.path) {
            Ok((presets, problems)) => {
                for issue in problems {
                    crate::log!("presets.ini {issue}");
                }
                self.presets.data = presets;
                self.intern();
                self.report(None)
            }
            Err(e) => self.report(Some(format!("{} {}", e.message, e.details))),
        }
    }

    fn report(&mut self, problem: Option<String>) -> bool {
        if let Some(problem) = &problem {
            crate::log!("{problem}");
        }
        self.problem = problem;
        self.problem.is_none()
    }

    fn intern(&mut self) {
        for name in self.presets.names() {
            if !self.names.contains(&name) {
                self.names.push(name.to_owned().leak());
            }
        }
    }

    pub fn presets(&self) -> &PresetFile {
        &self.presets
    }

    /// Changes the file. Returns false if that did not work, and then nothing has changed.
    pub fn change(&mut self, change: impl FnOnce(&mut Presets)) -> bool {
        // Somebody may have edited the file since.
        if !self.load() {
            return false;
        }
        let mut presets = self.presets.data.clone();
        change(&mut presets);
        if presets != self.presets.data {
            let text = presets.to_text();
            if let Err(message) = Presets::check_file(&text) {
                return self.report(Some(message.to_owned()));
            }
            if let Err(e) = crate::config::write(&self.presets.path, &text) {
                return self.report(Some(format!("presets.ini cannot be written, so nothing has changed. {e}")));
            }
            self.presets.data = presets;
            self.intern();
        }
        true
    }

    /// A name for a new preset that no other has.
    pub fn free_name(&self) -> String {
        let name = |n: u32| if n == 1 { "My preset".to_owned() } else { format!("My preset {n}") };
        (1..).map(name).find(|name| self.presets.taken(name).is_none()).unwrap_or_default()
    }

    /// The list for the whole wallpaper, or for the display `place`.
    pub fn rows(&self, place: &str, settings: &Settings) -> Rows {
        let mut rows = vec![Row::Mode(0)];
        if self.presets.has_own(place, settings) {
            rows.push(Row::Mode(MUSIC_MANUAL));
        }
        let saved = self.presets.names().filter_map(|name| self.names.iter().find(|known| **known == name));
        rows.extend(saved.map(|name| Row::Saved(name)));
        let groups = Rc::new([(1, "Yours"), (rows.len(), "Built in")]);
        let labels: Vec<_> = modes().collect();
        rows.extend((0..labels.len()).filter(|mode| *mode != 0 && *mode != MUSIC_MANUAL).map(Row::Mode));
        let current = self.presets.current(settings).filter(|_| settings.music_mode == MUSIC_MANUAL);
        let is_current = |row: &Row| match row {
            Row::Mode(mode) => current.is_none() && *mode == settings.music_mode,
            Row::Saved(name) => current == Some(*name),
        };
        let index = rows.iter().position(is_current).unwrap_or(0);
        let label = |row: &Row| match *row {
            Row::Mode(mode) => labels.get(mode).copied().unwrap_or_default(),
            Row::Saved(name) => name,
        };
        Rows { labels: rows.iter().map(label).collect(), rows, groups, index }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folder(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("OUT_DIR")).join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("settings.ini")
    }

    #[test]
    fn own_presets_stand_between_auto_and_the_built_in_ones() {
        let path = folder("library-list");
        let mut library = Library::open(&path);
        let mut settings = Settings { music_mode: MUSIC_MANUAL, music_strength: 1.7, ..Settings::default() };
        let list = library.rows("", &settings);
        assert_eq!(list.rows[..2], [Row::Mode(0), Row::Mode(MUSIC_MANUAL)]);
        assert_eq!((list.index, &*list.groups), (1, &[(1, "Yours"), (2, "Built in")][..]));
        assert_eq!(list.labels.len(), modes().count());

        assert!(library.change(|presets| presets.save("Bass room", &settings)));
        let list = library.rows("", &settings);
        assert_eq!((list.labels[1], list.index, list.groups[1].0), ("Bass room", 1, 2));

        // Changed afterwards, it is the user's own again, and the saved one stays.
        settings.music_strength = 1.2;
        let list = library.rows("", &settings);
        assert_eq!((list.rows[1], list.rows[2], list.index), (Row::Mode(MUSIC_MANUAL), Row::Saved("Bass room"), 1));
        settings.music_mode = 5;
        let list = library.rows("", &settings);
        assert_eq!(list.rows[list.index], Row::Mode(5));
        // It is there again in the next window.
        assert_eq!(Library::open(&path).presets(), library.presets());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_large_file_is_never_silently_replaced() {
        let path = folder("library-limit");
        let file = path.with_file_name("presets.ini");
        for text in ["[Mine]\n".repeat(1001), "#".repeat((1 << 20) + 1)] {
            fs::write(&file, &text).unwrap();
            let mut library = Library::open(&path);
            assert!(!library.change(|p| p.save("New", &Settings::default())));
            assert!(library.problem.unwrap().contains("1 MiB"));
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_replaced() {
        let path = folder("library-broken");
        let file = path.with_file_name("presets.ini");
        fs::write(&file, b"[Precious]\nmusic_strength = 1.5\n# \xff\n").unwrap();
        let mut library = Library::open(&path);
        assert!(library.problem.is_some());
        assert!(!library.change(|presets| presets.save("New", &Settings::default())));
        assert!(library.presets().names().next().is_none());
        assert!(fs::read(&file).unwrap().starts_with(b"[Precious]"));
        // Repaired in an editor while the window is open, both are there.
        fs::write(&file, "[Precious]\nmusic_strength = 1.5\n").unwrap();
        assert!(library.change(|presets| presets.save("New", &Settings::default())));
        assert!(library.problem.is_none() && library.presets().names().eq(["New", "Precious"]));
        assert_eq!(library.free_name(), "My preset");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
