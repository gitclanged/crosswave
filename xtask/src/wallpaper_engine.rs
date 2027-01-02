//! Builds the page for Wallpaper Engine, and the wallpaper for this PC.
//!
//! The page has nothing of Sony's, so the programs carry it. The wallpaper has the asset pack in it, locked for the
//! folder where it was made.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use crosswave_core::{presets::Presets, settings::Settings};
use crosswave_export::Page;

use crate::{Result, default_pack, private_paths, root, run as run_command, target_dir};

const TARGET: &str = "wasm32-unknown-unknown";

pub fn run(options: &[&str]) -> Result {
    let (mut pack, mut install) = (default_pack(), false);
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match *option {
            "--pack" => pack = options.next().ok_or("--pack needs a file")?.into(),
            "--install" => install = true,
            other => return Err(format!("unknown option {other}").into()),
        }
    }
    let pack = fs::read(&pack).map_err(|e| format!("{}: {e}. Run `cargo xtask pack` first.", pack.display()))?;
    crosswave_assets::Assets::from_bytes(&pack)?;
    let (page, look, presets) = (build()?, Settings::default(), Presets::default());
    let folder = if install {
        let engine = crosswave_export::engines().into_iter().next().ok_or("Wallpaper Engine was not found.")?;
        crosswave_export::export(&page, &engine, &pack, &look, &presets)
            .map_err(|problem| format!("{} {}", problem.message, problem.details))?
    } else {
        crosswave_export::write_dist(&page, &root(), &pack, &look, &presets)
            .map_err(|problem| format!("{} {}", problem.message, problem.details))?
    };
    println!("{}", folder.display());
    Ok(())
}

/// Puts the page into one compressed file, whose path the programs take as `CROSSWAVE_PAGE`.
pub fn page() -> Result<PathBuf> {
    let page = build()?.pack()?;
    let path = target_dir().join("wallpaper-engine.page");
    fs::write(&path, &page)?;
    println!("{}: {} bytes", path.display(), page.len());
    Ok(path)
}

fn build() -> Result<Page> {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.args(["build", "--release", "--locked", "-p", "crosswave-web", "--target", TARGET]);
    command.env("CARGO_ENCODED_RUSTFLAGS", private_paths().trim_start_matches('\x1f'));
    // The programs carry the module, so its size counts. What runs for every image has a level of its own in Cargo.toml.
    command.env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "z");
    run_command(&mut command)?;
    let source = |file: &str| fs::read(root().join("wallpaper-engine").join(file));
    Ok(Page {
        document: source("index.html")?,
        script: source("crosswave.js")?,
        module: fs::read(target_dir().join(TARGET).join("release").join("crosswave_web.wasm"))?,
    })
}
