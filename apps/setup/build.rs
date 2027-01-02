use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[path = "../resources.rs"]
mod resources;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (arch, machine) in [("X64", 0x8664), ("ARM64", 0xaa64)] {
        let key = format!("CROSSWAVE_APP_{arch}");
        println!("cargo:rerun-if-env-changed={key}");
        let mut packed = Vec::new();
        if let Some(path) = env::var_os(&key).filter(|p| !p.is_empty()).map(PathBuf::from) {
            println!("cargo:rerun-if-changed={}", path.display());
            let exe = fs::read(&path).unwrap_or_else(|e| panic!("{key} ({}): {e}", path.display()));
            assert_eq!(pe_machine(&exe), Some(machine), "Expected a {arch} Windows app in {key}");
            packed = miniz_oxide::deflate::compress_to_vec_zlib(&exe, 9);
        }
        // Always overwrite both inputs, even when switching back to a development build.
        fs::write(out.join(arch), packed).unwrap();
    }
    for (program, description) in [
        ("crosswave-setup", "Crosswave setup"),
        ("crosswave-wallpaper-engine-setup", "Crosswave setup for Wallpaper Engine"),
    ] {
        resources::embed(program, description, "1 24 \"app.manifest\"", Path::new("app.manifest"));
        resources::search_only_system32(program);
    }
}

fn pe_machine(exe: &[u8]) -> Option<u16> {
    let offset = u32::from_le_bytes(exe.get(60..64)?.try_into().ok()?) as usize;
    let header = exe.get(offset..)?.strip_prefix(b"PE\0\0")?;
    Some(u16::from_le_bytes(header.first_chunk().copied()?))
}
