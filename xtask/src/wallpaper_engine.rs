//! Builds the Wallpaper Engine web wallpaper.
//!
//! The result contains the asset pack, and with it Sony's data. It is for the PC it was made on.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crosswave_assets::Assets;

use crate::{Result, cargo, default_pack, project_json, root, run as run_command, target_dir};

const TARGET: &str = "wasm32-unknown-unknown";
/// Where Steam installs Wallpaper Engine unless the user chose another library.
const MY_PROJECTS: &str = r"Steam\steamapps\common\wallpaper_engine\projects\myprojects";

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
    let pack = std::path::absolute(pack)?;
    let assets = fs::read(&pack).map_err(|e| format!("{}: {e}. Run `cargo xtask pack` first.", pack.display()))?;
    Assets::from_bytes(&assets)?;

    cargo(&["build", "--release", "-p", "crosswave-web", "--target", TARGET])?;
    let module = fs::read(target_dir().join(TARGET).join("release").join("crosswave_web.wasm"))?;

    let out = root().join("dist").join("wallpaper-engine");
    fs::create_dir_all(&out)?;
    for file in ["index.html", "crosswave.js"] {
        fs::copy(root().join("wallpaper-engine").join(file), out.join(file))?;
    }
    fs::write(out.join("project.json"), project_json::generate())?;
    let data = format!("const CROSSWAVE = {{ module: '{}', pack: '{}' }};\n", base64(&module), base64(&assets));
    fs::write(out.join("data.js"), data)?;
    preview(&out, &pack)?;
    println!("{}", out.display());

    if install {
        let target = my_projects()?.join("crosswave");
        fs::create_dir_all(&target)?;
        let project = target.join("project.json");
        if project.exists() {
            let merged = project_json::merge(&fs::read_to_string(&project)?, &project_json::generate())
                .ok_or_else(|| format!("{} is not a project of Wallpaper Engine.", project.display()))?;
            fs::write(&project, merged)?;
        } else {
            fs::copy(out.join("project.json"), &project)?;
        }
        for file in ["index.html", "crosswave.js", "data.js"] {
            fs::copy(out.join(file), target.join(file))?;
        }
        // The user may have chosen another picture.
        if !target.join("preview.png").exists() {
            fs::copy(out.join("preview.png"), target.join("preview.png"))?;
        }
        println!("{}", target.display());
    }
    Ok(())
}

/// Lets the desktop app draw the picture that Wallpaper Engine's library shows.
fn preview(out: &Path, pack: &Path) -> Result {
    let look = ["--size", "512x512", "--at", "5", "--set", "month=6", "--set", "time_of_day=day"];
    run_command(
        Command::new("cargo")
            .args(["run", "--release", "-p", "crosswave-wallpaper", "--", "--screenshot"])
            .arg(out.join("preview.png"))
            .args(look)
            .env("CROSSWAVE_PACK", pack),
    )
}

fn my_projects() -> Result<PathBuf> {
    let roots = ["ProgramFiles(x86)", "ProgramFiles"].into_iter().filter_map(std::env::var_os);
    roots.map(|root| PathBuf::from(root).join(MY_PROJECTS)).find(|path| path.is_dir()).ok_or_else(|| {
        "Wallpaper Engine was not found. Copy dist/wallpaper-engine into its `projects/myprojects`.".into()
    })
}

fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let bits = chunk.iter().fold(0, |bits, byte| bits << 8 | u32::from(*byte)) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            let digit = if i <= chunk.len() { DIGITS[(bits >> (18 - 6 * i)) as usize & 63] } else { b'=' };
            out.push(digit.into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        // Test vectors from RFC 4648.
        for (text, want) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] {
            assert_eq!(base64(text.as_bytes()), want);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }
}
