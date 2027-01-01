//! Checks against a real update file. Skipped unless `CROSSWAVE_PUP` names one.
//!
//! `CROSSWAVE_LINES_QRC` may name a known good `lines.qrc`, and `CROSSWAVE_LINES_DIR` a folder
//! with its unpacked members; both are compared byte for byte.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use crosswave_firmware::dds::{Dds, PixelOrder};
use crosswave_firmware::extract::{self, LINES_PACKAGE, LINES_QRC, Options};
use crosswave_firmware::mnu::{Settings, Value};
use crosswave_firmware::pup::{MEMBER_UPDATE_FILES, Pup};
use crosswave_firmware::qrc::Archive;
use crosswave_firmware::tga::Tga;

fn variable(name: &str) -> Option<PathBuf> {
    let value = std::env::var_os(name);
    if value.is_none() {
        eprintln!("{name} is not set; skipping the checks that need it");
    }
    value.map(PathBuf::from)
}

#[test]
fn real_update() {
    let Some(path) = variable("CROSSWAVE_PUP") else {
        return;
    };
    let pup = Pup::open(&mut File::open(&path).unwrap()).unwrap();
    assert!(pup.member(MEMBER_UPDATE_FILES).is_some());
    assert!(pup.version.starts_with(|c: char| c.is_ascii_digit()), "{}", pup.version);

    let mut go = |_| ControlFlow::Continue(());
    let found = extract::lines_qrc_from_path(&path, &mut go).unwrap();
    assert!(found.package.starts_with(LINES_PACKAGE), "{}", found.package);
    // The package name is only a hint.
    let searched = Options { check_whole_update: false, try_first: None };
    let mut file = File::open(&path).unwrap();
    let again = extract::system_file(&mut file, LINES_QRC, searched, &mut go).unwrap();
    assert!(again.bytes == found.bytes && again.package == found.package);

    if let Some(expected) = variable("CROSSWAVE_LINES_QRC") {
        assert!(fs::read(expected).unwrap() == found.bytes, "lines.qrc differs");
    }
    let archive = Archive::parse(&found.bytes).unwrap();
    if let Some(folder) = variable("CROSSWAVE_LINES_DIR") {
        for (name, data) in archive.iter() {
            assert!(fs::read(folder.join(name)).unwrap() == data, "{name} differs");
        }
        let names: BTreeSet<String> = archive.iter().map(|(n, _)| n.to_owned()).collect();
        assert_eq!(names, files_below(&folder, &folder));
    }
    check_members(&archive);
}

fn files_below(root: &Path, folder: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            names.extend(files_below(root, &path));
        } else {
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            names.insert(name.replace('\\', "/"));
        }
    }
    names
}

fn check_members(archive: &Archive) {
    assert_eq!(archive.len(), 159);
    let (mut settings, mut textures, mut images) = (0, 0, 0);
    for (name, data) in archive.iter() {
        match name.rsplit_once('.').unwrap().1 {
            "mnu" => {
                let parsed = Settings::parse(data).unwrap();
                let keys: BTreeSet<_> = parsed.items.iter().map(|i| &i.key).collect();
                assert_eq!(keys.len(), parsed.items.len(), "{name} repeats a key");
                let known = |v: &Value| !matches!(v, Value::Other { .. });
                assert!(parsed.items.iter().all(|i| known(&i.value)), "{name}");
                settings += 1;
            }
            "dds" => {
                let dds = Dds::parse(data).unwrap();
                let sizes: Vec<_> = dds.mips.iter().map(|m| (m.width, m.height)).collect();
                assert_eq!(sizes, [(64, 32), (32, 16), (16, 8), (8, 4), (4, 2)]);
                assert_eq!(dds.order, PixelOrder::Bgra);
                let stored: usize = dds.mips.iter().map(|m| m.data.len()).sum();
                assert_eq!(stored + 128, data.len());
                assert!(dds.to_rgba(0).unwrap().chunks(4).all(|p| p[3] == 255));
                check_mip_order(name, &dds);
                textures += 1;
            }
            "tga" => {
                let image = Tga::parse(data).unwrap();
                let size = (image.width * image.height * 4) as usize;
                assert_eq!(image.pixels.len(), size);
                assert!(!image.top_down);
                images += 1;
            }
            _ => {}
        }
    }
    assert_eq!((settings, textures, images), (69, 24, 6));
    // This value is the console's, so the test does not name it. The file itself says whether it was read correctly.
    let wave = archive.get("LINE1.mnu").unwrap();
    let scale = Settings::parse(wave).unwrap().float("FFD SCALE1 X").unwrap();
    assert!((1.0..100.0).contains(&scale), "{scale}");
    let line = format!("FFD SCALE1 X:float:{scale}");
    assert!(str::from_utf8(wave).unwrap().lines().any(|l| l.trim() == line), "no line `{line}`");
}

/// A level that starts at the right place and has the right pitch resembles a reduced copy of the
/// one above it. The allowance is for the day textures, whose small levels were made with a wide filter.
fn check_mip_order(name: &str, dds: &Dds) {
    for pair in dds.mips.windows(2) {
        let (big, small) = (pair[0], pair[1]);
        let at = |m: &crosswave_firmware::dds::Mip, x: u32, y: u32, c: usize| {
            i32::from(m.data[((y * m.width + x) * 4) as usize + c])
        };
        let mut total = 0;
        for y in 0..small.height {
            for x in 0..small.width {
                for c in 0..3 {
                    let sum: i32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .iter()
                        .map(|(dx, dy)| at(&big, 2 * x + dx, 2 * y + dy, c))
                        .sum();
                    total += (sum / 4 - at(&small, x, y, c)).abs();
                }
            }
        }
        let mean = f64::from(total) / f64::from(small.width * small.height * 3);
        assert!(mean < 8.0, "{name}: {}x{} is off by {mean:.1}", small.width, small.height);
    }
}
