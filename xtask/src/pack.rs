//! Builds the asset pack from a firmware file, as setup does on a user's PC.

use std::fs;
use std::ops::ControlFlow;
use std::path::Path;

use crosswave_assets::Assets;
use crosswave_firmware::{extract, qrc::Archive};

use crate::Result;

pub fn run(pup: &Path, output: &Path) -> Result {
    let found = extract::lines_qrc_from_path(pup, &mut |_| ControlFlow::Continue(()))?;
    let assets = Assets::from_archive(&Archive::parse(&found.bytes)?, &found.version)?;
    let bytes = assets.to_bytes();
    if let Some(folder) = output.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(output, &bytes)?;
    println!("firmware {}: wrote {} ({} KB)", assets.firmware_version(), output.display(), bytes.len() / 1024);
    Ok(())
}
