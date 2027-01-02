//! The dialog that puts the wallpaper into Wallpaper Engine.
use super::{dialog::Dialog, library::PresetFile};
use crate::assets;
use crosswave_core::{
    displays::{self, Display},
    settings::Settings,
};
use crosswave_export::{FIND, NOTE, PERSONAL, Page, Problem};
use crosswave_ui::{Event, Id, Style, Tone, Ui, files};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::HWND, Storage::FileSystem::MoveFileW},
    core::HSTRING,
};

const GO: Id = 210;
const FOLDER: Id = 211;
const REMOVE: Id = 212;
const SHOW: Id = 213;
const CLOSE: Id = 214;
const DELETE: Id = 215;

enum Step {
    Ask,
    Saving(Arc<OnceLock<Step>>),
    Done {
        wallpaper: PathBuf,
        updated: bool,
    },
    Remove,
    Removed,
    Failed {
        problem: Problem,
        /// What can solve it: another try or another folder.
        next: Id,
    },
}

pub struct Export {
    /// The folder of Wallpaper Engine.
    engine: Option<PathBuf>,
    /// There is more than one on this PC.
    several: bool,
    /// The wallpaper, once there is one.
    wallpaper: Option<PathBuf>,
    workshop: bool,
    step: Step,
}

impl Export {
    pub fn new() -> Self {
        let engines = crosswave_export::engines();
        let several = engines.len() > 1;
        Self { several, ..Self::at(engines.into_iter().next()) }
    }

    fn at(engine: Option<PathBuf>) -> Self {
        let mut dialog = Self { engine, several: false, wallpaper: None, workshop: false, step: Step::Ask };
        match dialog.engine.as_deref().ok_or_else(Problem::missing).and_then(crosswave_export::existing) {
            Ok(found) => {
                dialog.wallpaper = found.wallpaper;
                dialog.workshop = found.workshop.is_some();
            }
            Err(problem) => dialog.step = Self::failed(problem, FOLDER),
        }
        dialog
    }

    fn step(&self) -> &Step {
        match &self.step {
            Step::Saving(result) => result.get().unwrap_or(&self.step),
            step => step,
        }
    }

    fn wallpaper(&self) -> Option<&Path> {
        match self.step() {
            Step::Done { wallpaper, .. } => Some(wallpaper),
            _ => self.wallpaper.as_deref(),
        }
    }

    pub fn build(&self, ui: &mut Ui) {
        let engine = self.engine.as_ref().map(|engine| engine.display().to_string()).unwrap_or_default();
        let engine = if self.several { format!("{engine}\nThere is another one on this PC.") } else { engine };
        let place = self.wallpaper().map(|path| path.display().to_string()).unwrap_or_default();
        let body = |text| (text, Style::Body, Tone::Primary);
        let small = |text| (text, Style::Caption, Tone::Secondary);
        let choose = (FOLDER, "Choose another folder");
        let (title, text, links, yes, no) = match self.step() {
            Step::Ask if self.wallpaper.is_some() => (
                "Update the wallpaper in Wallpaper Engine?",
                vec![
                    body("This updates the defaults and presets. Wallpaper Engine keeps your changes in its panel."),
                    body(NOTE),
                    body(PERSONAL),
                    small(engine.as_str()),
                ],
                vec![choose, (REMOVE, "Remove the wallpaper")],
                (GO, "Update"),
                Some("Cancel"),
            ),
            Step::Ask => (
                "Export to Wallpaper Engine?",
                vec![
                    body(if self.workshop {
                        "Your Workshop project will stay in place. Crosswave will make a separate copy."
                    } else {
                        ""
                    }),
                    body(NOTE),
                    body(PERSONAL),
                    small(engine.as_str()),
                ],
                vec![choose],
                (GO, "Export"),
                Some("Cancel"),
            ),
            Step::Saving(_) => ("Saving your settings", vec![], vec![], (GO, "Export"), None),
            Step::Done { updated, wallpaper } => {
                let can_show = crosswave_export::can_show(wallpaper);
                (
                    "The wallpaper is in Wallpaper Engine",
                    vec![
                        body(
                            "It is called “Crosswave” there. Exit the Crosswave app before you use it, or both will draw the wave.",
                        ),
                        body(if *updated {
                            "If it is in use already, choose it again to see the changes."
                        } else {
                            ""
                        }),
                        body(if can_show { "" } else { FIND }),
                    ],
                    vec![],
                    if can_show { (SHOW, "Open in Wallpaper Engine") } else { (CLOSE, "Close") },
                    can_show.then_some("Close"),
                )
            }
            Step::Remove => (
                "Remove the wallpaper from Wallpaper Engine?",
                vec![body("This deletes the wallpaper and its wave data from this folder."), small(place.as_str())],
                vec![],
                (DELETE, "Remove"),
                Some("Cancel"),
            ),
            Step::Removed => (
                "The wallpaper was removed",
                vec![body("Wallpaper Engine no longer has it.")],
                vec![],
                (CLOSE, "Close"),
                None,
            ),
            Step::Failed { problem, next } => (
                if self.engine.is_some() { "That didn’t work" } else { "Export to Wallpaper Engine" },
                vec![body(problem.message), small(problem.details.as_str())],
                if *next == GO { vec![choose] } else { vec![] },
                (*next, if *next == FOLDER { "Choose a folder" } else { "Try again" }),
                Some("Cancel"),
            ),
        };
        let text: Vec<_> = text.into_iter().filter(|(text, ..)| !text.is_empty()).collect();
        let focus = if matches!(self.step(), Step::Remove | Step::Failed { next: DELETE, .. }) { CLOSE } else { yes.0 };
        Dialog {
            width: 480.,
            title,
            field: None,
            text: &text,
            links: &links,
            yes,
            ready: !matches!(self.step(), Step::Saving(_)),
            no: no.map(|label| (CLOSE, label)),
            focus,
        }
        .build(ui);
    }

    /// Returns whether the dialog stays open.
    pub fn event(
        &mut self,
        window: HWND,
        id: Id,
        event: Event,
        settings: &Settings,
        displays: &[Display],
        presets: &PresetFile,
    ) -> bool {
        if matches!(self.step(), Step::Saving(_)) {
            return true;
        }
        match (id, event) {
            (0, Event::Cancel) | (CLOSE, Event::Click) => return false,
            (FOLDER, Event::Click) => self.choose(window),
            (REMOVE, Event::Click) if matches!(self.step(), Step::Ask) && self.wallpaper.is_some() => {
                self.step = Step::Remove;
            }
            (DELETE, Event::Click) if matches!(self.step(), Step::Remove | Step::Failed { next: DELETE, .. }) => {
                self.step = self.remove().unwrap_or_else(|problem| Self::failed(problem, DELETE));
            }
            (GO, Event::Click) if matches!(self.step(), Step::Ask | Step::Failed { next: GO, .. }) => {
                self.step = self
                    .go(window, settings, displays, &presets.path)
                    .unwrap_or_else(|problem| Self::failed(problem, GO));
            }
            (SHOW, Event::Click) if matches!(self.step(), Step::Done { .. }) => {
                if let (Some(engine), Some(wallpaper)) = (&self.engine, self.wallpaper())
                    && !crosswave_export::show(engine, wallpaper)
                {
                    crate::log!("Wallpaper Engine could not be started");
                }
                return false;
            }
            _ => {}
        }
        true
    }

    fn failed(problem: Problem, next: Id) -> Step {
        crate::log!("Wallpaper Engine: {} {}", problem.message, problem.details);
        Step::Failed { problem, next }
    }

    fn choose(&mut self, window: HWND) {
        match files::choose_folder(window, "Choose the folder of Wallpaper Engine") {
            Ok(Some(folder)) => match crosswave_export::engine_at(&folder, &crosswave_export::engines()) {
                Some(engine) => *self = Self::at(Some(engine)),
                None => self.step = Self::failed(Problem::elsewhere(&folder), FOLDER),
            },
            Ok(None) => {}
            Err(e) => crate::log!("folder dialog: {e}"),
        }
    }

    fn go(&self, window: HWND, settings: &Settings, displays: &[Display], presets: &Path) -> Result<Step, Problem> {
        let engine = self.engine.as_deref().ok_or_else(Problem::missing)?;
        let updated = self.wallpaper().is_some();
        let path = presets.with_file_name("settings.ini");
        if let Ok(false) = path.try_exists() {
            restore(&path, &displays::to_text(settings, displays)).map_err(|e| Problem {
                message: "Crosswave couldn’t restore settings.ini. Check the folder and try again.",
                details: format!("{}: {e}", path.display()),
            })?;
        }
        // Colors are rounded and some settings belong only to Wallpaper Engine.
        if crosswave_export::read_settings(&path)?.to_text() == settings.to_text() {
            return make(engine, settings, presets, updated);
        }
        // The controller saves edits after 400 ms and gives external edits priority. Never race its
        // writer or overwrite display settings from an older snapshot on this thread.
        let result = Arc::new(OnceLock::new());
        let done = result.clone();
        let target = window.0 as usize;
        let (engine, settings, presets) = (engine.to_owned(), settings.clone(), presets.to_owned());
        thread::Builder::new()
            .spawn(move || {
                let outcome =
                    wait_for_save(&path, &settings).and_then(|()| make(&engine, &settings, &presets, updated));
                let _ = done.set(outcome.unwrap_or_else(|problem| Self::failed(problem, GO)));
                super::signal(target, super::REFRESH, 0);
            })
            .map_err(|e| Problem {
                message: "Crosswave couldn’t wait for your settings to save. Try again.",
                details: e.to_string(),
            })?;
        Ok(Step::Saving(result))
    }

    fn remove(&mut self) -> Result<Step, Problem> {
        if let Some(engine) = &self.engine {
            crosswave_export::remove(engine, self.wallpaper())?;
        }
        self.wallpaper = None;
        Ok(Step::Removed)
    }
}

/// Publish the whole file at once, only if neither an editor nor the controller got there first.
fn restore(path: &Path, text: &str) -> io::Result<()> {
    let temp = path.with_extension(format!("export-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        // SAFETY: Both paths are terminated. MoveFileW never replaces an existing file.
        unsafe { MoveFileW(&HSTRING::from(temp.as_path()), &HSTRING::from(path))? };
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
        if path.try_exists()? {
            return Ok(());
        }
    }
    result
}

fn wait_for_save(path: &Path, settings: &Settings) -> Result<(), Problem> {
    let expected = settings.to_text();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        thread::sleep(Duration::from_millis(25));
        if crosswave_export::read_settings(path)?.to_text() == expected {
            return Ok(());
        }
    }
    Err(Problem {
        message: "Your settings changed or couldn’t be saved. Check settings.ini and try again.",
        details: path.display().to_string(),
    })
}

fn make(engine: &Path, settings: &Settings, presets: &Path, updated: bool) -> Result<Step, Problem> {
    let (presets, _) = crosswave_export::read_presets(presets)?;
    let pack = assets::bytes().map_err(|e| Problem::pack(&e))?;
    let wallpaper = crosswave_export::export(&Page::embedded()?, engine, &pack, settings, &presets)?;
    Ok(Step::Done { updated, wallpaper })
}

#[cfg(test)]
mod tests {
    use super::super::library::Library;
    use super::*;

    #[test]
    fn export_compares_the_values_the_writer_can_save() {
        let root = Path::new(env!("OUT_DIR")).join("export-values");
        fs::create_dir_all(&root).unwrap();
        for text in ["wave_color = 1 0 0.5", "follow_engine_limit = true"] {
            fs::write(root.join("settings.ini"), text).unwrap();
            let mut config = crate::config::Config::open(&root).unwrap();
            let settings = Settings { wave_speed: 1.5, ..config.settings.clone() };
            config.edit(settings.clone(), vec![], Instant::now());
            config.flush().unwrap();
            wait_for_save(&config.path, &settings).unwrap();
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_restores_a_missing_file_but_leaves_an_external_edit_alone() {
        if Page::embedded().is_err() || std::env::var_os("CROSSWAVE_PACK").is_none() {
            return eprintln!("skipped: needs CROSSWAVE_PACK and CROSSWAVE_PAGE");
        }
        let root = Path::new(env!("OUT_DIR")).join("export-deleted");
        let engine = root.join("engine");
        fs::create_dir_all(&engine).unwrap();
        let mut config = crate::config::Config::open(&root).unwrap();
        let settings = Settings { wave_speed: 1.5, ..Settings::default() };
        let mut display = crosswave_core::displays::Display::new("A", "Left");
        display.shown = false;
        config.edit(settings.clone(), vec![display], Instant::now());
        config.flush().unwrap();
        fs::remove_file(&config.path).unwrap();
        let _ = config.reload(false);
        let export = Export::at(Some(engine));
        let go = || {
            let step = export.go(HWND::default(), &settings, &config.displays, &root.join("presets.ini")).unwrap();
            if let Step::Saving(result) = &step {
                let start = Instant::now();
                while result.get().is_none() && start.elapsed() < Duration::from_secs(3) {
                    thread::sleep(Duration::from_millis(5));
                }
                matches!(result.get(), Some(Step::Done { .. }))
            } else {
                matches!(step, Step::Done { .. })
            }
        };
        assert!(go());
        assert_eq!(
            fs::read_to_string(&config.path).unwrap(),
            crosswave_core::displays::to_text(&settings, &config.displays)
        );
        fs::write(&config.path, "wave_speed = 0.5").unwrap();
        assert!(!go());
        assert_eq!(fs::read_to_string(&config.path).unwrap(), "wave_speed = 0.5");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_dialog_leads_through_an_export_and_its_removal() {
        let folder = Path::new(env!("OUT_DIR")).join("export-dialog");
        let _ = fs::remove_dir_all(&folder);
        let engine = folder.join("wallpaper_engine");
        fs::create_dir_all(&engine).unwrap();
        fs::write(engine.join("wallpaper64.exe"), "").unwrap();
        let mut export = Export::at(Some(engine.clone()));
        let settings = Settings::default();
        let library = Library::open(&folder.join("settings.ini"));
        let click = |export: &mut Export, id| {
            export.event(HWND::default(), id, Event::Click, &settings, &[], library.presets())
        };

        fs::write(folder.join("presets.ini"), "[New after opening]").unwrap();
        let start = Instant::now();
        assert!(click(&mut export, GO));
        eprintln!("first export {:?}", start.elapsed());
        // Only a build with the page, on a PC with wave data, can go on.
        match &export.step {
            Step::Done { updated: false, wallpaper } => {
                assert!(fs::read_to_string(wallpaper.join("project.json")).unwrap().contains("New after opening"));
                let full: String = (1..=1000).map(|i| format!("[Preset {i}]\n")).collect();
                fs::write(folder.join("presets.ini"), full).unwrap();
                export = Export::at(Some(engine.clone()));
                let start = Instant::now();
                assert!(click(&mut export, GO) && matches!(export.step, Step::Done { updated: true, .. }));
                eprintln!("update with 1,000 presets {:?}", start.elapsed());
                let wallpaper = Export::at(Some(engine.clone())).wallpaper.unwrap();
                assert!(fs::read_to_string(wallpaper.join("project.json")).unwrap().contains("Preset 1000"));
                assert!(wallpaper.starts_with(&engine) && Some(wallpaper.as_path()) == export.wallpaper());
            }
            Step::Failed { problem, next: GO } => {
                assert!(Page::embedded().is_err() || problem.message.contains("wave data"));
                fs::remove_dir_all(folder).unwrap();
                return;
            }
            _ => panic!("neither done nor failed"),
        }
        export = Export::at(Some(engine.clone()));
        assert!(click(&mut export, REMOVE) && matches!(export.step, Step::Remove));
        assert!(click(&mut export, DELETE) && matches!(export.step, Step::Removed));
        assert!(Export::at(Some(engine)).wallpaper.is_none());
        assert!(!click(&mut export, CLOSE));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn retry_after_a_failed_removal_only_removes() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = Path::new(env!("OUT_DIR")).join("export-retry");
        let engine = folder.join("engine");
        let place = engine.join(r"projects\myprojects\crosswave-export");
        fs::create_dir_all(&place).unwrap();
        fs::write(place.join("index.html"), include_bytes!("../../../../wallpaper-engine/index.html")).unwrap();
        let file = place.join("crosswave.js");
        fs::write(&file, "old").unwrap();
        let blocked = fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        let library = Library::open(&folder.join("settings.ini"));
        let mut export = Export::at(Some(engine));
        let mut click = |id| {
            export.event(HWND::default(), id, Event::Click, &Settings::default(), &[], library.presets());
            match export.step {
                Step::Remove => REMOVE,
                Step::Failed { next, .. } => next,
                Step::Removed => CLOSE,
                _ => panic!("unexpected step"),
            }
        };
        assert_eq!(click(REMOVE), REMOVE);
        let retry = click(DELETE);
        assert_eq!(retry, DELETE);
        drop(blocked);
        assert_eq!(click(retry), CLOSE);
        assert!(!place.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn export_waits_for_the_writer_and_refuses_unreadable_files() {
        let folder = Path::new(env!("OUT_DIR")).join("export-wait");
        let _ = fs::remove_dir_all(&folder);
        let engine = folder.join("engine");
        fs::create_dir_all(&engine).unwrap();
        let mut config = crate::config::Config::open(&folder).unwrap();
        let settings = Settings { wave_speed: 1.5, ..Settings::default() };
        config.edit(settings.clone(), vec![], Instant::now());
        let library = Library::open(&config.path);
        let mut export = Export::at(Some(engine.clone()));
        let click =
            |dialog: &mut Export| dialog.event(HWND::default(), GO, Event::Click, &settings, &[], library.presets());
        assert!(click(&mut export) && matches!(export.step, Step::Saving(_)));
        assert!(!engine.join("projects").exists());
        fs::write(folder.join("presets.ini"), [0xff]).unwrap();
        config.flush().unwrap();
        let start = Instant::now();
        while matches!(export.step(), Step::Saving(_)) && start.elapsed() < Duration::from_secs(3) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(export.step(), Step::Failed { problem, next: GO } if problem.message.contains("presets.ini")));
        fs::write(&config.path, [0xff]).unwrap();
        assert!(click(&mut export));
        assert!(
            matches!(export.step(), Step::Failed { problem, next: GO } if problem.message.contains("settings.ini"))
        );
        assert!(!engine.join("projects").exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
