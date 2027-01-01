//! Unpacks the XMB background resources of an update file into a folder.
//!
//! `cargo run --release -p crosswave-firmware --example extract -- PS3UPDAT.PUP out [--quick] [--scan]`
//!
//! `--quick` skips checking the whole update. `--scan` searches the packages in order.

use std::error::Error;
use std::fs::{self, File};
use std::io::Write;
use std::ops::ControlFlow;
use std::path::{Component, Path};
use std::time::Instant;

use crosswave_firmware::extract::{self, LINES_PACKAGE, LINES_QRC, Options};
use crosswave_firmware::qrc::Archive;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (flags, paths): (Vec<_>, Vec<_>) = args.iter().partition(|a| a.starts_with("--"));
    let [pup, out] = paths[..] else {
        return Err("usage: extract <PS3UPDAT.PUP> <output folder> [--quick] [--scan]".into());
    };
    let has = |flag: &str| flags.iter().any(|f| *f == flag);

    let start = Instant::now();
    let mut shown = u32::MAX;
    let mut progress = |p: extract::Progress| {
        let percent = (p.fraction * 100.0) as u32;
        if percent != shown {
            shown = percent;
            eprint!("\r{percent:3}% {:?}          ", p.stage);
            let _ = std::io::stderr().flush();
        }
        ControlFlow::Continue(())
    };
    let options = Options { check_whole_update: !has("--quick"), try_first: (!has("--scan")).then_some(LINES_PACKAGE) };
    let found = extract::system_file(&mut File::open(pup)?, LINES_QRC, options, &mut progress)?;
    eprintln!();
    let extracted = start.elapsed();

    let archive = Archive::parse(&found.bytes)?;
    let out = Path::new(out);
    fs::create_dir_all(out)?;
    fs::write(out.join("lines.qrc"), &found.bytes)?;
    for (name, data) in archive.iter() {
        let name = Path::new(name);
        if !name.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(format!("unsafe file name in archive: {}", name.display()).into());
        }
        let target = out.join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(target, data)?;
    }
    println!(
        "firmware {}: {} files from {} ({} bytes) in {:.0} ms, {:.0} ms with writing",
        found.version,
        archive.len(),
        found.package,
        found.bytes.len(),
        extracted.as_secs_f64() * 1e3,
        start.elapsed().as_secs_f64() * 1e3,
    );
    Ok(())
}
