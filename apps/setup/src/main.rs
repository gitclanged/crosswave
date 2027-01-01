#![windows_subsystem = "windows"]

mod cleanup;
mod cli;
mod firmware;
mod install;
mod payload;
mod registry;
mod shell;
mod ui;

use std::{env, fmt::Display, io, process::ExitCode};
use windows::{
    Win32::{
        System::{Console::*, LibraryLoader::*},
        UI::WindowsAndMessaging::*,
    },
    core::HSTRING,
};

#[derive(Debug)]
struct Failure {
    code: u8,
    message: String,
    details: String,
}
type Result<T> = std::result::Result<T, Failure>;
impl Failure {
    fn new(code: u8, message: impl Into<String>, details: impl Display) -> Self {
        Self { code, message: message.into(), details: details.to_string() }
    }
    fn cancelled() -> Self {
        Self::new(1, "Cancelled.", "")
    }
    fn description(&self) -> String {
        format!("{}\r\n{}", self.message, self.details)
    }
}
impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        let message = match error.kind() {
            io::ErrorKind::PermissionDenied => {
                "Windows denied access. Close any open Crosswave files and check folder permissions."
            }
            io::ErrorKind::StorageFull => "The drive is full. Free some space and run setup again.",
            io::ErrorKind::AlreadyExists | io::ErrorKind::NotADirectory => {
                "A file is blocking the setup folder. Check the path in the details and choose another folder."
            }
            io::ErrorKind::IsADirectory => {
                "A folder has the same name as a Crosswave file. Check the path in the details and move that folder."
            }
            _ => "Windows couldn’t change the files. Check folder permissions and close any open Crosswave files.",
        };
        Self::new(6, message, error)
    }
}
impl From<windows::core::Error> for Failure {
    fn from(error: windows::core::Error) -> Self {
        Self::new(6, "Windows couldn’t complete setup. Restart Windows and try again.", error)
    }
}
fn notify(text: &str, quiet: bool) {
    // SAFETY: Attach only if standard output was not inherited. Strings live until the dialog closes.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_ok() || AttachConsole(ATTACH_PARENT_PROCESS).is_ok() {
            use std::io::Write;
            let _ = writeln!(io::stdout(), "{text}");
        } else if !quiet {
            MessageBoxW(None, &HSTRING::from(text), windows::core::w!("Crosswave setup"), MB_OK);
        }
    }
}

fn run() -> Result<u8> {
    // SAFETY: Called before anything loads a library by name. Other files in the download folder must not run.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)? };
    shell::keep_outputs();
    let exe = env::current_exe()?;
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if let [flag, pid, dir] = args.as_slice()
        && flag == "--finish-removal"
        && let Ok(pid) = pid.to_string_lossy().parse()
    {
        cleanup::finish(pid, dir.as_ref())?;
        return Ok(0);
    }
    let Some(opts) = cli::Options::parse(&exe, args).map_err(|s| Failure::new(2, s, ""))? else {
        notify(cli::HELP, env::args_os().any(|s| s == "--quiet"));
        return Ok(0);
    };
    let _com = shell::Com::init()?;
    if !opts.uninstall {
        payload::selected()?;
    }
    let plan = install::Plan::new(opts, &exe)?;
    if plan.options.quiet {
        plan.run(&mut |_, _| true)?;
        Ok(0)
    } else {
        ui::run(plan)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code.into(),
        Err(e) => {
            notify(&e.description(), env::args_os().any(|s| s == "--quiet" || s == "--finish-removal"));
            e.code.into()
        }
    }
}
