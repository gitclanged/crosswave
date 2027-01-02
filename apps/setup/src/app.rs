//! Installs, updates and removes the app.
use crate::{
    Failure, Report, Result, cleanup, cli,
    firmware::Source,
    install::Plan,
    notify, payload, shell, start,
    ui::{self, Page, Product, Sheet},
};
use crosswave_ui::{Id, Tone, Window, glyph};
use std::{env, ffi::OsString, process::ExitCode};

const STARTUP: Id = ui::OWN;
const LAUNCH: Id = ui::OWN + 1;
const REMOVE: Id = ui::OWN + 2;

pub fn main() -> ExitCode {
    start(|argument| argument == "--quiet" || argument == "--finish-removal", run)
}

fn run(arguments: Vec<OsString>) -> Result<u8> {
    let exe = env::current_exe()?;
    if let [flag, pid, dir] = arguments.as_slice()
        && flag == "--finish-removal"
        && let Ok(pid) = pid.to_string_lossy().parse()
    {
        cleanup::finish(pid, dir.as_ref())?;
        return Ok(0);
    }
    let quiet = arguments.iter().any(|argument| argument == "--quiet");
    let Some(opts) = cli::Options::parse(&exe, arguments).map_err(|s| Failure::new(2, s, ""))? else {
        notify(cli::HELP, quiet);
        return Ok(0);
    };
    let _com = shell::Com::init()?;
    if !opts.uninstall {
        payload::selected()?;
    }
    let plan = Plan::new(opts, &exe)?;
    if plan.options.quiet {
        plan.run(&mut |_, _| true)?;
        Ok(0)
    } else {
        ui::run(plan)
    }
}

impl Product for Plan {
    const WINDOW: &str = "Crosswave setup";

    fn source(&mut self) -> &mut Source {
        &mut self.source
    }

    fn removes(&self) -> bool {
        self.options.uninstall
    }

    fn title(&self, page: Page) -> &'static str {
        match (page, self.options.uninstall) {
            (Page::Welcome, _) => "Welcome to Crosswave",
            (Page::Firmware, _) => "Choose your PS3 update file",
            (Page::Options, _) => "Choose how Crosswave starts",
            (Page::Confirm, _) => "Remove Crosswave?",
            (Page::Progress, false) => "Installing Crosswave",
            (Page::Progress, true) => "Removing Crosswave",
            (Page::Done, false) => "Crosswave is ready",
            (Page::Done, true) => "Crosswave was removed",
            (Page::Failed, false) => "Crosswave couldn’t be installed",
            (Page::Failed, true) => "Crosswave couldn’t be removed",
        }
    }

    fn page(&self, page: Page, sheet: &mut Sheet) {
        let folder = self.dir.display().to_string();
        match page {
            Page::Welcome => {
                sheet.say("Crosswave brings the flowing PS3 menu background to your Windows desktop.");
                sheet.say(self.source.hint());
            }
            Page::Options => {
                sheet.check(STARTUP, "Start with Windows", self.startup);
                sheet.check(LAUNCH, "Start Crosswave now", self.options.launch);
                sheet.space(12.);
                sheet.card(glyph::FOLDER, ("Install location", &folder), Tone::Secondary, None);
            }
            Page::Confirm => {
                sheet.say("Setup closes Crosswave and removes the program and its wave data.");
                sheet.card(glyph::FOLDER, ("Install location", &folder), Tone::Secondary, None);
                sheet.check(REMOVE, "Also remove my settings and presets", self.options.remove_settings);
            }
            Page::Done => sheet.say(match (self.options.uninstall, self.options.remove_settings) {
                (true, true) => "Setup removed Crosswave, your settings and your presets.",
                (true, false) => {
                    "Your settings and presets are still on this PC for the next time you install Crosswave."
                }
                _ => {
                    "You can open Crosswave from the Start menu. Right-click its icon in the notification area to change \
                     the wave."
                }
            }),
            _ => {}
        }
    }

    fn press(&mut self, _: &Window, id: Id) -> Option<Page> {
        match id {
            STARTUP => self.startup = !self.startup,
            LAUNCH => self.options.launch = !self.options.launch,
            REMOVE => self.options.remove_settings = !self.options.remove_settings,
            _ => {}
        }
        None
    }

    fn details(&self) -> String {
        format!("Folder: {}", self.dir.display())
    }

    fn run(&self, report: &mut Report) -> Result<Option<std::path::PathBuf>> {
        self.run(report).map(|()| None)
    }
}
