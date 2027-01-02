//! Two small programs with the same wizard: one installs the app, the other puts the wave into Wallpaper Engine.
#![cfg(windows)]

pub mod app;
mod cleanup;
mod cli;
mod firmware;
mod install;
mod payload;
mod registry;
mod shell;
mod ui;
pub mod wallpaper_engine;

use std::{env, ffi::OsString, fmt::Display, io, process::ExitCode};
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
        Self::new(1, "Canceled.", "")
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
/// Receives the percentage and the present step. The answer `false` cancels the work.
type Report<'a> = dyn FnMut(u8, &'static str) -> bool + 'a;

fn step(report: &mut Report, percent: u8, label: &'static str) -> Result<()> {
    if report(percent, label) { Ok(()) } else { Err(Failure::cancelled()) }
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

/// Runs one of the programs. `quiet` says whether its arguments forbid windows.
fn start(quiet: fn(&OsString) -> bool, run: fn(Vec<OsString>) -> Result<u8>) -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let quiet = arguments.iter().any(quiet);
    // SAFETY: Called before anything loads a library by name. Other files in the download folder must not run.
    let safe = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    shell::keep_outputs();
    match safe.map_err(Failure::from).and_then(|()| run(arguments)) {
        Ok(code) => code.into(),
        Err(e) => {
            notify(&e.description(), quiet);
            e.code.into()
        }
    }
}
