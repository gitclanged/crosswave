//! The part of both programs' build scripts that gives them an icon, version details and safe library loading.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

#[path = "../crates/crosswave-export/src/icon.rs"]
mod picture;

/// Libraries that the program lists by name come from Windows, never from the folder that the program was downloaded to.
pub fn search_only_system32(program: &str) {
    println!("cargo:rustc-link-arg-bin={program}=/DEPENDENTLOADFLAG:0x800");
}

/// Compiles the resources of `program`. `manifest` is the resource line for the file `manifest_file`.
pub fn embed(program: &str, description: &str, manifest: &str, manifest_file: &Path) {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../resources.rs");
    println!("cargo:rerun-if-changed=../../crates/crosswave-export/src/icon.rs");
    println!("cargo:rerun-if-changed={}", manifest_file.display());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("program.ico"), icon()).unwrap();
    let (script, compiled) = (format!("{program}.rc"), out.join(format!("{program}.res")));
    fs::copy(manifest_file, out.join(manifest_file.file_name().unwrap())).unwrap();
    let number = |part: &str| env::var(format!("CARGO_PKG_VERSION{part}")).unwrap();
    let version = number("");
    let numbers = format!("{},{},{},0", number("_MAJOR"), number("_MINOR"), number("_PATCH"));
    fs::write(
        out.join(&script),
        format!(
            r#"
1 ICON "program.ico"
{manifest}
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004L
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "Crosswave\0"
            VALUE "FileDescription", "{description}\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "OriginalFilename", "{program}.exe\0"
            VALUE "ProductName", "Crosswave\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END"#
        ),
    )
    .unwrap();
    let status = Command::new(resource_compiler())
        .current_dir(&out)
        .args(["/nologo", &script])
        .status()
        .expect("Install the Windows SDK to run rc.exe");
    assert!(status.success(), "rc.exe failed: {status}");
    println!("cargo:rustc-link-arg-bin={program}={}", compiled.display());
}

fn resource_compiler() -> PathBuf {
    let bin = env::var_os("WindowsSdkBinPath")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin").into());
    let mut versions: Vec<_> = fs::read_dir(bin).into_iter().flatten().flatten().map(|e| e.path()).collect();
    versions.sort();
    versions
        .iter()
        .rev()
        .flat_map(|dir| ["arm64", "x64", "x86"].map(|a| dir.join(a).join("rc.exe")))
        .find(|p| p.is_file() && (cfg!(target_arch = "aarch64") || !p.ends_with("arm64/rc.exe")))
        .unwrap_or_else(|| "rc.exe".into())
}

// ICO directory followed by bottom-up BGRA bitmaps and their padded AND masks.
fn icon() -> Vec<u8> {
    let sizes = [16u8, 24, 32, 48, 64];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = vec![];
    for n in sizes {
        let width = u32::from(n);
        let length = 40 + width * (width * 4 + width.div_ceil(32) * 4);
        let offset = 6 + 16 * sizes.len() + images.len();
        ico.extend([n, n, 0, 0, 1, 0, 32, 0]);
        ico.extend(length.to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        for value in [40, width, width * 2, 0x00200001, 0, 0, 0, 0, 0, 0] {
            images.extend(value.to_le_bytes());
        }
        for y in (0..n).rev() {
            for x in 0..n {
                images.extend(picture::pixel(x.into(), y.into(), width).to_le_bytes());
            }
        }
        images.resize(offset - 6 - 16 * sizes.len() + length as usize, 0);
    }
    ico.extend(images);
    ico
}
