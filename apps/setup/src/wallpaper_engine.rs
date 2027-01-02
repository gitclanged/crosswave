//! Puts the wave into Wallpaper Engine without the app.
use crate::{
    Failure, Report, Result,
    firmware::{self, Source},
    notify, registry, shell, start, step,
    ui::{self, Page, Product, Sheet},
};
use crosswave_core::{presets::Presets, settings::Settings};
use crosswave_export::{Existing, FIND, NOTE, PERSONAL, Problem};
use crosswave_ui::{Id, Tone, Window, files, glyph};
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
};
use windows::Win32::UI::Shell::FOLDERID_LocalAppData;

const HELP: &str = r"Crosswave setup for Wallpaper Engine

crosswave-<version>-wallpaper-engine-setup.exe [options]

--quiet        Run without windows or prompts
--pup PATH     Choose PS3UPDAT.PUP. Omit to reuse wave data that is on this PC
               or look beside this program and in Downloads.
--dir PATH     Choose the folder of Wallpaper Engine. Omit to find it
               through Steam.
--uninstall    Remove the wallpaper and its wave data
--help         Show this message

Exit codes
0   Success
1   Canceled
2   Invalid arguments
3   Wallpaper Engine not found, or a build without the wallpaper
4   Missing or unusable PS3 update or wave data
6   Windows or file error";

const FOLDER: Id = ui::OWN;
const REMOVE: Id = ui::OWN + 1;
const SHOW: Id = ui::OWN + 2;

#[derive(Clone, Default)]
struct Plan {
    quiet: bool,
    removing: bool,
    source: Source,
    /// The folder of Wallpaper Engine.
    engine: Option<PathBuf>,
    found: Existing,
    /// There is more than one on this PC.
    several: bool,
    /// Where the app keeps its settings, if it was ever used here, and its wave data.
    app: Vec<PathBuf>,
    /// Setup has installed the app. The portable one doesnâ€™t count.
    installed: bool,
    /// For people: why the last choice of a folder did not work.
    problem: String,
}

pub fn main() -> ExitCode {
    start(|argument| argument == "--quiet", run)
}

fn run(arguments: Vec<OsString>) -> Result<u8> {
    let quiet = arguments.iter().any(|argument| argument == "--quiet");
    let engines = crosswave_export::engines();
    let Some(mut plan) = Plan::parse(arguments, &engines)? else {
        notify(HELP, quiet);
        return Ok(0);
    };
    let _com = shell::Com::init()?;
    crosswave_export::Page::embedded().map_err(|problem| failure(3, problem))?;
    plan.detect(engines);
    plan.app = [Some(shell::folder(&FOLDERID_LocalAppData)?.join("Crosswave")), registry::location(registry::PREFIX)]
        .into_iter()
        .flatten()
        .collect();
    plan.installed = registry::location(registry::PREFIX).is_some_and(|folder| folder.join("crosswave.exe").is_file());
    if !plan.removing {
        plan.source = Source::new(plan.source.pup.take(), false, &env::current_exe()?);
    }
    if let Err(problem) = plan.refresh() {
        if plan.quiet {
            return Err(failure(6, problem));
        }
        plan.clear(problem.message.to_owned());
    }
    if plan.quiet { plan.run(&mut |_, _| true).map(|_| 0) } else { ui::run(plan) }
}

fn failure(code: u8, problem: Problem) -> Failure {
    Failure::new(code, problem.message, problem.details)
}

impl Plan {
    fn detect(&mut self, engines: Vec<PathBuf>) {
        self.several = engines.len() > 1;
        if self.engine.is_some() {
            return;
        }
        let mut unreadable = None;
        if self.removing && self.several {
            for engine in &engines {
                match crosswave_export::existing(engine) {
                    Ok(found) if found.wallpaper.is_some() => {
                        self.engine = Some(engine.clone());
                        return;
                    }
                    Err(_) if unreadable.is_none() => unreadable = Some(engine.clone()),
                    _ => {}
                }
            }
        }
        // If no wallpaper was found, refresh must report any folder we couldn't check.
        self.engine = unreadable.or_else(|| engines.into_iter().next());
    }

    fn parse(arguments: Vec<OsString>, engines: &[PathBuf]) -> Result<Option<Self>> {
        let mut plan = Self::default();
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            let flag = argument.to_string_lossy();
            let mut path = || {
                let next =
                    arguments.next().filter(|path| !path.is_empty() && !path.to_string_lossy().starts_with("--"));
                next.map(PathBuf::from).ok_or_else(|| Failure::new(2, format!("Choose a path after {flag}."), ""))
            };
            match flag.as_ref() {
                "--help" | "-h" | "/?" => return Ok(None),
                "--quiet" => plan.quiet = true,
                "--uninstall" => plan.removing = true,
                "--pup" if plan.source.pup.is_none() => plan.source.pup = Some(path()?),
                "--dir" if plan.engine.is_none() => {
                    let folder = path()?;
                    let engine = crosswave_export::engine_at(&folder, engines);
                    plan.engine = Some(engine.ok_or_else(|| failure(3, Problem::elsewhere(&folder)))?);
                }
                _ => {
                    let message = format!("Unknown or repeated option {flag}. Run this program with --help.");
                    return Err(Failure::new(2, message, ""));
                }
            }
        }
        if plan.removing && plan.source.pup.is_some() {
            return Err(Failure::new(2, "Use --pup only to install the wallpaper.", ""));
        }
        Ok(Some(plan))
    }

    fn refresh(&mut self) -> std::result::Result<(), Problem> {
        let Some(engine) = &self.engine else { return Ok(()) };
        self.found = crosswave_export::existing(engine)?;
        if !self.removing {
            self.source.known = self.known().ok().flatten().is_some();
            self.source.keep = self.source.known && !self.source.chosen;
        }
        Ok(())
    }

    fn known(&self) -> std::result::Result<Option<Vec<u8>>, Problem> {
        if let Some(pack) = self.app.iter().find_map(|folder| firmware::read(folder)) {
            return Ok(Some(pack));
        }
        match &self.engine {
            Some(engine) if self.found.wallpaper.is_some() => crosswave_export::pack(engine),
            _ => Ok(None),
        }
    }

    fn look(&self) -> Result<(Settings, Presets)> {
        let Some(folder) = self.app.first() else { return Ok(Default::default()) };
        let problem = |p| failure(6, p);
        let settings = crosswave_export::read_settings(&folder.join("settings.ini")).map_err(problem)?;
        let (presets, _) = crosswave_export::read_presets(&folder.join("presets.ini")).map_err(problem)?;
        Ok((settings, presets))
    }

    fn has_app(&self) -> bool {
        self.app.iter().any(|folder| folder.join("settings.ini").is_file())
    }

    /// A card with the folder of Wallpaper Engine, or with what is wrong about it.
    fn place(&self, sheet: &mut Sheet) {
        let (mut text, tone) = match &self.engine {
            _ if !self.problem.is_empty() => (self.problem.clone(), Tone::Critical),
            None => (Problem::missing().message.to_owned(), Tone::Critical),
            Some(engine) if self.removing => match (&self.found.wallpaper, &self.found.workshop) {
                (Some(folder), _) => (folder.display().to_string(), Tone::Secondary),
                (_, Some(folder)) => {
                    (format!("{}\n{}", folder.display(), Problem::workshop(folder).message), Tone::Critical)
                }
                _ => (format!("{}\nThere is no Crosswave wallpaper in this folder.", engine.display()), Tone::Critical),
            },
            Some(engine) => (engine.display().to_string(), Tone::Secondary),
        };
        if self.several && self.engine.is_some() {
            text.push_str("\nThere is another one on this PC.");
        }
        let title = if self.removing { "Wallpaper folder" } else { "Wallpaper Engine" };
        sheet.card(glyph::FOLDER, (title, &text), tone, Some((FOLDER, "Browse")));
    }

    fn clear(&mut self, message: String) {
        self.engine = None;
        self.found = Existing::default();
        self.several = false;
        self.problem = message;
        self.source.keep = false;
        self.source.known = false;
    }

    fn select(&mut self, folder: &Path, engines: &[PathBuf]) {
        self.clear(String::new());
        self.engine = crosswave_export::engine_at(folder, engines);
        self.several = engines.len() > 1;
        if self.engine.is_none() {
            self.clear(Problem::elsewhere(folder).message.to_owned());
        } else if let Err(problem) = self.refresh() {
            self.clear(problem.message.to_owned());
        }
    }

    fn choose(&mut self, window: &Window) {
        match files::choose_folder(window.hwnd(), "Choose the folder of Wallpaper Engine") {
            Ok(Some(folder)) => self.select(&folder, &crosswave_export::engines()),
            Ok(None) => {}
            Err(e) => self.clear(e.to_string()),
        }
    }
}

impl Product for Plan {
    const WINDOW: &str = "Crosswave setup for Wallpaper Engine";

    fn source(&mut self) -> &mut Source {
        &mut self.source
    }

    fn removes(&self) -> bool {
        self.removing
    }

    fn back_from_removal(&mut self) {
        self.removing = false;
        if let Err(problem) = self.refresh() {
            self.clear(problem.message.to_owned());
        }
    }

    fn ready(&self) -> bool {
        self.engine.is_some() && (!self.removing || self.found.wallpaper.is_some())
    }

    fn title(&self, page: Page) -> &'static str {
        match (page, self.removing) {
            (Page::Welcome, _) => "Crosswave for Wallpaper Engine",
            (Page::Firmware, _) => "Choose your PS3 update file",
            (Page::Options, _) => "Before you install the wallpaper",
            (Page::Confirm, _) => "Remove the wallpaper?",
            (Page::Progress, false) => "Making the wallpaper",
            (Page::Progress, true) => "Removing the wallpaper",
            (Page::Done, false) => "The wallpaper is ready",
            (Page::Done, true) => "The wallpaper was removed",
            (Page::Failed, false) => "The wallpaper couldn’t be installed",
            (Page::Failed, true) => "The wallpaper couldn’t be removed",
        }
    }

    fn page(&self, page: Page, sheet: &mut Sheet) {
        match page {
            Page::Welcome => {
                // Both setups look alike, and people who want the app can pick this one by mistake.
                sheet.say("This adds the wave to Wallpaper Engine. The Crosswave app has its own setup.");
                self.place(sheet);
                if self.engine.is_some() {
                    sheet.say(self.source.hint());
                }
                if self.found.wallpaper.is_some() {
                    sheet.link(REMOVE, "Remove the wallpaper");
                } else if self.found.workshop.is_some() {
                    sheet.say("Your Workshop project will stay in place. Setup will make a separate copy.");
                }
            }
            Page::Options => {
                sheet.say(NOTE);
                sheet.say(PERSONAL);
            }
            Page::Confirm => {
                sheet.say("This deletes the wallpaper and its wave data.");
                self.place(sheet);
            }
            Page::Done if self.removing => sheet.say("Wallpaper Engine no longer has it."),
            Page::Done => {
                sheet.say("It is called “Crosswave” in Wallpaper Engine, where you can also change its look.");
                if self.has_app() {
                    sheet.say("Exit the Crosswave app before you use it, or both will draw the wave.");
                }
                if !self.installed {
                    sheet.say(concat!(
                        "This didnâ€™t install the Crosswave app. To get the app, run crosswave-",
                        env!("CARGO_PKG_VERSION"),
                        "-windows-setup.exe."
                    ));
                }
                if self.found.wallpaper.as_deref().is_some_and(crosswave_export::can_show) {
                    sheet.button(SHOW, "Open in Wallpaper Engine");
                } else {
                    sheet.say(FIND);
                }
            }
            _ => {}
        }
    }

    fn press(&mut self, window: &Window, id: Id) -> Option<Page> {
        match id {
            FOLDER => self.choose(window),
            REMOVE => {
                self.removing = true;
                return Some(Page::Confirm);
            }
            SHOW => {
                if let (Some(engine), Some(wallpaper)) = (&self.engine, &self.found.wallpaper) {
                    crosswave_export::show(engine, wallpaper);
                }
            }
            _ => {}
        }
        None
    }

    fn details(&self) -> String {
        format!("Folder: {}", self.engine.as_ref().map(|engine| engine.display().to_string()).unwrap_or_default())
    }

    fn finished(&mut self, folder: Option<PathBuf>) {
        self.found.wallpaper = folder;
    }

    fn run(&self, report: &mut Report) -> Result<Option<PathBuf>> {
        let engine = self.engine.as_deref().ok_or_else(|| failure(3, Problem::missing()))?;
        if self.removing {
            step(report, 50, "Removing the wallpaper")?;
            return crosswave_export::remove(engine, self.found.wallpaper.as_deref())
                .map(|()| None)
                .map_err(|problem| failure(6, problem));
        }
        let page = crosswave_export::Page::embedded().map_err(|problem| failure(3, problem))?;
        let (settings, presets) = self.look()?;
        let pack = if self.source.keep {
            let missing = "The wave data on this PC is missing or damaged. Choose PS3UPDAT.PUP again.";
            self.known().map_err(|problem| failure(6, problem))?.ok_or_else(|| Failure::new(4, missing, ""))?
        } else {
            self.source.build(report)?
        };
        step(report, 90, "Making the wallpaper")?;
        let made = crosswave_export::export(&page, engine, &pack, &settings, &presets);
        made.map(Some).map_err(|problem| failure(6, problem))
    }
}

#[cfg(test)]
mod tests;
