//! Takes the page that `cargo xtask` has built. It needs another compiler target, so a plain `cargo build` does without.

use std::{env, fs, path::Path};

const PAGE: &str = "CROSSWAVE_PAGE";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={PAGE}");
    let page = env::var_os(PAGE).filter(|path| !path.is_empty()).map(|path| {
        println!("cargo:rerun-if-changed={}", Path::new(&path).display());
        fs::read(&path).unwrap_or_else(|e| panic!("{PAGE} ({}): {e}", Path::new(&path).display()))
    });
    // Always written, so that nothing is left of an earlier build.
    fs::write(Path::new(&env::var_os("OUT_DIR").unwrap()).join("page"), page.unwrap_or_default()).unwrap();
}
