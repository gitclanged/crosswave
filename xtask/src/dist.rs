//! Builds both apps and the setup program that carries them.

use std::fmt::Write as _;
use std::process::Command;
use std::{env, fs};

use sha2::{Digest, Sha256};

use crate::{Result, release_flags, root, run, target_dir};

const X64: &str = "x86_64-pc-windows-msvc";
const ARM64: &str = "aarch64-pc-windows-msvc";
/// A 32-bit program is the only kind that runs on every supported PC, including Windows 10 on Arm.
pub const SETUP: &str = "i686-pc-windows-msvc";

const NOTICES: &str = "THIRD-PARTY-NOTICES.md";

pub fn run_dist() -> Result {
    let app = |target: &str| target_dir().join(target).join("release").join("crosswave.exe");
    let build = |package: &str, target: &str| {
        let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        command.args(["build", "--release", "--locked", "-p", package, "--target", target]);
        command.env("CARGO_ENCODED_RUSTFLAGS", release_flags());
        command
    };
    for target in [X64, ARM64] {
        run(&mut build("crosswave-wallpaper", target))?;
    }
    run(build("crosswave-setup", SETUP).env("CROSSWAVE_APP_X64", app(X64)).env("CROSSWAVE_APP_ARM64", app(ARM64)))?;

    let dist = root().join("dist");
    fs::create_dir_all(&dist)?;
    let version = env!("CARGO_PKG_VERSION");
    let files = [
        (
            target_dir().join(SETUP).join("release").join("crosswave-setup.exe"),
            format!("crosswave-setup-{version}.exe"),
        ),
        (app(X64), format!("crosswave-{version}-x64.exe")),
        (app(ARM64), format!("crosswave-{version}-arm64.exe")),
    ];
    let mut sums = String::new();
    for (source, name) in &files {
        let bytes = fs::read(source)?;
        fs::write(dist.join(name), &bytes)?;
        for byte in Sha256::digest(&bytes) {
            write!(sums, "{byte:02x}")?;
        }
        writeln!(sums, "  {name}")?;
        println!("{name}: {} KB", bytes.len() / 1024);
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
    }
}
