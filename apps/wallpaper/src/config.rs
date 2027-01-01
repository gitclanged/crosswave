use crosswave_core::{
    displays::{self, Display},
    settings::Settings,
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

pub fn folder() -> io::Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("LOCALAPPDATA missing"))?)
        .join("Crosswave");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

type Stamp = (SystemTime, u64);

fn stamp(path: &Path) -> io::Result<Stamp> {
    let meta = fs::metadata(path)?;
    Ok((meta.modified()?, meta.len()))
}

fn save(path: &Path, settings: &Settings, displays: &[Display]) -> io::Result<Stamp> {
    write(path, &displays::to_text(settings, displays))
}

/// Replaces a file in one step, so that it is never half written.
pub fn write(path: &Path, text: &str) -> io::Result<Stamp> {
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        // Record our own write. Reading the destination after the rename
        // could mistake an editor's subsequent save for ours.
        let written = stamp(&temp)?;
        fs::rename(&temp, path)?;
        Ok(written)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub struct Config {
    pub path: PathBuf,
    pub settings: Settings,
    /// What differs on single displays.
    pub displays: Vec<Display>,
    stamp: Option<Stamp>,
    due: Option<Instant>,
}

impl Config {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join("settings.ini");
        if !path.try_exists()? {
            save(&path, &Settings::default(), &[])?;
        }
        let mut config = Self { path, settings: Settings::default(), displays: Vec::new(), stamp: None, due: None };
        config.reload(true)?;
        Ok(config)
    }

    pub fn edit(&mut self, settings: Settings, displays: Vec<Display>, now: Instant) -> bool {
        if self.settings == settings && self.displays == displays {
            return false;
        }
        self.settings = settings;
        self.displays = displays;
        self.due = Some(now + Duration::from_millis(400));
        true
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.due
    }

    fn acknowledge(&mut self, stamp: Stamp) {
        self.stamp = Some(stamp);
        self.due = None;
    }

    fn external(&self, stamp: Stamp) -> bool {
        self.stamp != Some(stamp)
    }

    /// A newer external file wins even between the last poll and our save.
    /// Return true only when the renderer needs the external values.
    pub fn flush(&mut self) -> io::Result<bool> {
        if self.due.is_none() {
            return Ok(false);
        }
        self.due = Some(Instant::now() + Duration::from_secs(1));
        if self.path.try_exists()? && self.external(stamp(&self.path)?) {
            return self.reload(false);
        }
        self.acknowledge(save(&self.path, &self.settings, &self.displays)?);
        Ok(false)
    }

    pub fn reload(&mut self, force: bool) -> io::Result<bool> {
        let stamp = stamp(&self.path)?;
        if !force && !self.external(stamp) {
            return Ok(false);
        }
        let text = fs::read_to_string(&self.path)?;
        if text.is_empty() && self.stamp.is_some() && !force {
            // Editors can truncate before rewriting. Retry on the next poll.
            return Ok(false);
        }
        let (settings, displays, problems) = displays::from_text(&text);
        for problem in problems {
            crate::log!("settings.ini {problem}");
        }
        self.acknowledge(stamp);
        let changed = self.settings != settings || self.displays != displays;
        self.settings = settings;
        self.displays = displays;
        Ok(changed || force)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crosswave_core::settings::{DESCRIPTORS, Kind};

    fn toggle(settings: &Settings) -> Settings {
        let mut edit = settings.clone();
        let key = DESCRIPTORS.iter().find(|d| matches!(d.kind, Kind::Toggle { .. })).unwrap().key;
        let on = edit.get(key).unwrap() == "true";
        edit.set(key, if on { "false" } else { "true" }).unwrap();
        edit
    }

    #[test]
    fn edits_postpone_only_real_changes() {
        let now = Instant::now();
        let mut config =
            Config { path: PathBuf::new(), settings: Settings::default(), displays: vec![], stamp: None, due: None };
        let edit = toggle(&config.settings);
        assert!(config.edit(edit.clone(), vec![], now));
        assert!(!config.edit(edit, vec![], now + Duration::from_millis(200)));
        assert_eq!(config.deadline(), Some(now + Duration::from_millis(400)));
        assert!(config.edit(Settings::default(), vec![], now + Duration::from_millis(300)));
        assert_eq!(config.deadline(), Some(now + Duration::from_millis(700)));
    }

    #[test]
    fn saved_stamp_suppresses_feedback_until_the_next_external_change() {
        let mut config =
            Config { path: PathBuf::new(), settings: Settings::default(), displays: vec![], stamp: None, due: None };
        config.edit(toggle(&config.settings), vec![], Instant::now());
        let time = SystemTime::UNIX_EPOCH;
        config.acknowledge((time, 1));
        assert!(!config.external((time, 1)));
        assert!(config.deadline().is_none());
        assert!(config.external((time, 2)));
        assert!(config.external((time + Duration::from_secs(1), 1)));
    }

    #[test]
    fn own_writes_are_acknowledged_and_external_edits_cancel_pending_saves() -> io::Result<()> {
        let dir = PathBuf::from(env!("OUT_DIR")).join("config-save-test");
        fs::create_dir_all(&dir)?;
        let mut config = Config::open(&dir)?;
        let original = config.settings.clone();
        assert!(config.edit(toggle(&original), vec![], Instant::now()));
        assert!(!config.flush()?);
        assert_eq!(config.stamp, Some(stamp(&config.path)?));
        assert!(!config.reload(false)?);
        assert_eq!(config.deadline(), None);
        assert_eq!(Config::open(&dir)?.settings, config.settings);
        let external = config.settings.clone();
        assert!(config.edit(original, vec![], Instant::now()));
        fs::write(&config.path, format!("{}\n", external.to_text()))?;
        assert!(config.flush()?);
        assert_eq!(config.settings, external);
        assert_eq!(config.deadline(), None);
        fs::remove_file(&config.path)?;
        fs::remove_dir(dir)
    }

    #[test]
    fn reload_merges_good_values_with_core_defaults() -> io::Result<()> {
        let dir = PathBuf::from(env!("OUT_DIR")).join("config-test");
        fs::create_dir_all(&dir)?;
        let mut config = Config::open(&dir)?;
        assert!(!config.reload(false)?);
        fs::write(&config.path, "brightness=0.4\nunknown = future\nframe_rate=90\nwave_speed=bad\n")?;
        assert!(config.reload(false)?);
        assert_eq!(config.settings.brightness, 0.4);
        assert_eq!(config.settings.frame_rate_cap(), None);
        assert_eq!(config.settings.wave_speed, Settings::default().wave_speed);
        fs::write(&config.path, "")?;
        assert!(!config.reload(false)?);
        assert_eq!(config.settings.brightness, 0.4);
        save(&config.path, &Settings::default(), &[])?;
        assert!(config.reload(true)?);
        assert_eq!(config.settings, Settings::default());
        fs::remove_file(&config.path)?;
        fs::remove_dir(dir)
    }
}
