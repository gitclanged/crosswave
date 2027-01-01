//! Build automation: `cargo xtask <command>`.

mod android;
mod dist;
mod pack;
mod project_json;
mod wallpaper_engine;

use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage: cargo xtask <command>

  check                              Format check, lints and tests for everything
  android                            Build the Android live wallpaper APK into dist/
  pack <PS3UPDAT.PUP> [output]       Build the asset pack for development (target/wave.cwpack)
  dist                               Build the setup program for all PCs into dist/
  wallpaper-engine [--pack FILE] [--install]
                                     Build the Wallpaper Engine folder into dist/; --install also copies it
                                     into Wallpaper Engine's `myprojects` folder";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["check"] => check(),
        ["android"] => android::build(),
        ["pack", pup] => pack::run(Path::new(pup), &default_pack()),
        ["pack", pup, output] => pack::run(Path::new(pup), Path::new(output)),
        ["dist"] => dist::run_dist(),
        ["wallpaper-engine", options @ ..] => wallpaper_engine::run(options),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn check() -> Result {
    cargo(&["fmt", "--all", "--check"])?;
    cargo(&["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])?;
    cargo(&["clippy", "-p", "crosswave-web", "--target", "wasm32-unknown-unknown", "--", "-D", "warnings"])?;
    // Setup is a 32-bit program.
    cargo(&["clippy", "-p", "crosswave-ui", "--target", dist::SETUP, "--", "-D", "warnings"])?;
    cargo(&["test", "--workspace"])
}

fn cargo(args: &[&str]) -> Result {
    run(Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into())).args(args))
}

/// Flags for programs that go to other people. Without them, messages in the programs would name folders of this PC, and with
/// those the user's account. They replace those in `.cargo/config.toml`, so the C runtime has to be asked for again.
fn release_flags() -> String {
    let home = env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| env::home_dir().map(|home| home.join(".cargo")));
    let hide = |folder: PathBuf, name: &str| format!("\x1f--remap-path-prefix={}={name}", folder.display());
    let mut flags = "-Ctarget-feature=+crt-static".to_owned();
    flags += &home.map(|home| hide(home, "cargo")).unwrap_or_default();
    flags + &hide(root(), "crosswave")
}

fn run(command: &mut Command) -> Result {
    eprintln!("> {command:?}");
    let status = command.current_dir(root()).status()?;
    if status.success() { Ok(()) } else { Err(format!("{:?} failed ({status})", command.get_program()).into()) }
}

/// The repository root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask is one level below the root").to_owned()
}

/// Cargo's output folder, which `CARGO_TARGET_DIR` may move.
fn target_dir() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR").map_or_else(|| root().join("target"), PathBuf::from)
}

fn default_pack() -> PathBuf {
    target_dir().join(crosswave_assets::FILE_NAME)
}
