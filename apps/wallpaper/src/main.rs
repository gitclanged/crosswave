#![windows_subsystem = "windows"]

mod activity;
mod align;
mod app;
mod args;
mod assets;
mod capture;
mod clock;
mod config;
mod cover;
mod desktop;
mod display;
mod gaming;
mod gpu;
mod import_ui;
mod log;
mod music;
mod pacing;
mod renderer;
mod settings_ui;
mod shaders;
mod shows;
mod startup;
mod stats;
mod tray;
mod vblank;
mod win;

use args::{Command, Mode};
use std::process::ExitCode;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn run() -> Result<()> {
    win::prepare()?;
    let dir = config::folder()?;
    log::init(&dir)?;
    let mode = args::parse(std::env::args_os().skip(1))?;
    let _com = win::Com::init()?;
    match mode {
        Mode::Live { command, window, stats, firmware } => {
            let new_data = firmware.is_some();
            if new_data && !import_ui::run(firmware)? {
                return Ok(());
            }
            // A copy that is already running only needs to hear about the new data.
            let Some(_instance) = win::claim(if new_data { Command::Assets } else { command })? else {
                return Ok(());
            };
            if command == Command::Exit {
                return Ok(());
            }
            log::truncate()?;
            log!("Crosswave {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH);
            let assets = match assets::load() {
                Ok(assets) => Some(assets),
                Err(e) => {
                    log!("no wave data: {e}");
                    if !import_ui::run(None)? {
                        return Ok(());
                    }
                    None
                }
            };
            let config = config::Config::open(&dir)?;
            app::run(assets, config, window, command, stats)
        }
        Mode::Capture { path, size, time, changes } => {
            // A capture may run alongside an existing live instance.
            let mut settings = config::Config::open(&dir)?.settings;
            for (key, value) in changes {
                settings.set(&key, &value).map_err(|e| format!("--set {key}={value}: {e}"))?;
            }
            capture::render(&settings, &path, size, time)
                .map_err(|e| format!("capture {} failed: {e}", path.display()).into())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log!("fatal: {e}");
            ExitCode::FAILURE
        }
    }
}
