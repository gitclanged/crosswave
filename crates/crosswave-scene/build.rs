//! Leaves the comments and the indentation out of our shader texts. Every program carries several copies of some of them.

use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/glue");
    let out = env::var_os("OUT_DIR").unwrap();
    for file in fs::read_dir("src/glue").unwrap() {
        let path = file.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        let lines = text.lines().map(|line| line.split("//").next().unwrap().trim()).filter(|line| !line.is_empty());
        let short: String = lines.flat_map(|line| [line, "\n"]).collect();
        fs::write(Path::new(&out).join(path.file_name().unwrap()), short).unwrap();
    }
}
