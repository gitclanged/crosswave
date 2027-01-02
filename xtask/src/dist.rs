//! Builds the apps, the setup program that carries them and the one for Wallpaper Engine.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use sha2::{Digest, Sha256};

use crate::{Result, release_flags, root, run, target_dir, wallpaper_engine};

const X64: &str = "x86_64-pc-windows-msvc";
const ARM64: &str = "aarch64-pc-windows-msvc";
/// A 32-bit program is the only kind that runs on every supported PC, including Windows 10 on Arm.
pub const SETUP: &str = "i686-pc-windows-msvc";

const NOTICES: &str = "THIRD-PARTY-NOTICES.md";

/// People choose between these files by name alone. All of them start with the version and then say what they are for.
macro_rules! file {
    ($purpose:literal) => {
        concat!("crosswave-", env!("CARGO_PKG_VERSION"), "-", $purpose)
    };
}
const WINDOWS_SETUP: &str = file!("windows-setup.exe");
const PORTABLE_X64: &str = file!("windows-portable-x64.exe");
const PORTABLE_ARM64: &str = file!("windows-portable-arm64.exe");
const WALLPAPER_ENGINE_SETUP: &str = file!("wallpaper-engine-setup.exe");
pub const ANDROID: &str = file!("android.apk");

/// The folder for finished builds. Only the present version stays at the top, earlier ones move to `old`.
pub fn folder() -> Result<PathBuf> {
    let dist = root().join("dist");
    fs::create_dir_all(&dist)?;
    put_away(&dist)?;
    Ok(dist)
}

fn put_away(dist: &Path) -> Result {
    const PRESENT: [&str; 5] = [WINDOWS_SETUP, PORTABLE_X64, PORTABLE_ARM64, WALLPAPER_ENGINE_SETUP, ANDROID];
    let old = dist.join("old");
    for entry in fs::read_dir(dist)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let build = name.starts_with("crosswave") && (name.ends_with(".exe") || name.ends_with(".apk"));
        if build && !PRESENT.contains(&name.as_str()) && entry.file_type()?.is_file() {
            fs::create_dir_all(&old)?;
            fs::rename(entry.path(), old.join(entry.file_name()))?;
        }
    }
    Ok(())
}

pub fn run_dist() -> Result {
    let app = |target: &str| target_dir().join(target).join("release").join("crosswave.exe");
    let page = wallpaper_engine::page()?;
    let build = |package: &str, target: &str| {
        let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        command.args(["build", "--release", "--locked", "-p", package, "--target", target]);
        command.env("CARGO_ENCODED_RUSTFLAGS", release_flags()).env("CROSSWAVE_PAGE", &page);
        command
    };
    for target in [X64, ARM64] {
        run(&mut build("crosswave-wallpaper", target))?;
    }
    run(build("crosswave-setup", SETUP).env("CROSSWAVE_APP_X64", app(X64)).env("CROSSWAVE_APP_ARM64", app(ARM64)))?;

    let dist = folder()?;
    let setup = |name: &str| target_dir().join(SETUP).join("release").join(format!("{name}.exe"));
    let files = [
        (setup("crosswave-setup"), WINDOWS_SETUP),
        (setup("crosswave-wallpaper-engine-setup"), WALLPAPER_ENGINE_SETUP),
        (app(X64), PORTABLE_X64),
        (app(ARM64), PORTABLE_ARM64),
    ];
    let mut sums = String::new();
    for (source, name) in &files {
        let bytes = fs::read(source)?;
        fs::write(dist.join(name), &bytes)?;
        for byte in Sha256::digest(&bytes) {
            write!(sums, "{byte:02x}")?;
        }
        writeln!(sums, "  {name}")?;
        println!("{name}: {} bytes", bytes.len());
    }
    fs::write(dist.join("SHA256SUMS"), sums)?;
    for name in [NOTICES, "LICENSE"] {
        fs::copy(root().join(name), dist.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_versions_move_out_of_the_way() {
        let dist = target_dir().join(format!("dist-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dist);
        fs::create_dir_all(dist.join("wallpaper-engine")).unwrap();
        let earlier = ["Crosswave.apk", "crosswave-0.0.1-windows-setup.exe", "crosswave-setup-0.0.1.exe"];
        let stays = [WINDOWS_SETUP, ANDROID, "SHA256SUMS", "wave.cwpack"];
        for name in earlier.iter().chain(&stays) {
            fs::write(dist.join(name), name).unwrap();
        }
        put_away(&dist).unwrap();
        put_away(&dist).unwrap();
        assert!(stays.iter().all(|name| dist.join(name).is_file()) && dist.join("wallpaper-engine").is_dir());
        for name in earlier {
            assert!(!dist.join(name).exists());
            assert_eq!(fs::read(dist.join("old").join(name)).unwrap(), name.as_bytes());
        }
        fs::remove_dir_all(&dist).unwrap();
    }

    /// The licences of the libraries ask for their text to travel with the programs.
    #[test]
    fn each_library_in_the_programs_has_its_notice() {
        // These only run while the programs are built, or are not part of them.
        const TOOLS: [&str; 5] = ["proc-macro2", "quote", "syn", "unicode-ident", "sha2"];
        let notices = fs::read_to_string(root().join(NOTICES)).unwrap();
        let lock = fs::read_to_string(root().join("Cargo.lock")).unwrap();
        for package in lock.split("[[package]]").filter(|package| package.contains("\nsource = ")) {
            let name = package.split('"').nth(1).unwrap();
            let web = name.starts_with("wasm") || name.starts_with("js-") || name.starts_with("web-");
            assert!(notices.contains(name) || web || TOOLS.contains(&name), "{name}");
        }
        // Gradle's list only has the libraries that the app asks for, so their families have to do.
        let gradle = fs::read_to_string(root().join("apps/android/gradle/libs.versions.toml")).unwrap();
        for line in gradle.lines().filter(|line| line.contains("module = ") && !line.starts_with("junit")) {
            let group = line.split('"').nth(1).and_then(|module| module.split(':').next()).unwrap();
            assert!(group.starts_with("androidx.") || notices.contains(&format!("`{group}`")), "{group}");
        }
    }
}
