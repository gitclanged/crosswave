//! Turns the PS3 update file that a person chose into the asset pack that the scene is made from.

use std::fmt::Display;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use crosswave_assets::Assets;
use crosswave_firmware::extract::{self, ExtractError, Problem, Stage};
use crosswave_firmware::pup::{MEMBER_UPDATE_FILES, Pup, PupError};
use crosswave_firmware::qrc::Archive;
use crosswave_firmware::stream::StreamError;

use crate::{Scene, pass::Language};

/// Where Sony offers the update file.
pub const DOWNLOAD_PAGE: &str = "https://www.playstation.com/en-us/support/hardware/ps3/system-software/";
pub const UPDATE_FILE: &str = "PS3UPDAT.PUP";

/// Why a file cannot be used, in words for the person who chose it.
#[derive(Debug)]
pub struct Problems {
    pub message: &'static str,
    pub details: String,
    /// The person stopped it. Nothing is wrong.
    pub cancelled: bool,
}

impl Problems {
    fn new(message: &'static str, details: impl ToString) -> Self {
        Self { message, details: details.to_string(), cancelled: false }
    }

    fn cancelled() -> Self {
        Self { cancelled: true, ..Self::new("Cancelled.", "") }
    }
}

/// An update file in one of these folders, so that nobody has to look for it.
pub fn suggest(folders: &[Option<&Path>]) -> Option<PathBuf> {
    folders.iter().flatten().map(|folder| folder.join(UPDATE_FILE)).find(|file| file.is_file())
}

fn explain(file: &dyn Display, error: &ExtractError) -> Problems {
    let message = match error.problem() {
        Problem::NotAPup => "This isn’t a PS3 update. Choose PS3UPDAT.PUP.",
        Problem::Truncated => "The download is incomplete. Wait for it to finish or download it again.",
        Problem::Damaged => "The update file is damaged. Download a fresh copy from Sony.",
        Problem::Unsupported => "This update lacks the required wave data. Try PS3 update 4.93.",
        Problem::Cancelled => return Problems::cancelled(),
        Problem::Io => match error {
            ExtractError::Pup(PupError::Stream(StreamError::Io(io))) => match io.kind() {
                ErrorKind::NotFound => "The file is missing. Choose PS3UPDAT.PUP again.",
                ErrorKind::PermissionDenied => "Access was denied. Copy the file to Downloads and try again.",
                _ => "The file couldn’t be read. Check the drive and try again.",
            },
            _ => "The update couldn’t be read. Try a local copy.",
        },
        _ => "The update couldn’t be read. Download a fresh copy.",
    };
    Problems::new(message, format!("{file}: {error}"))
}

/// Looks at the beginning of a file. Returns the version of the update.
pub fn inspect(path: &Path) -> Result<String, Problems> {
    let name = path.display();
    let mut file = File::open(path).map_err(|e| explain(&name, &StreamError::Io(e).into()))?;
    let pup = Pup::open(&mut file).map_err(|e| explain(&name, &e.into()))?;
    if pup.member(MEMBER_UPDATE_FILES).is_none() {
        return Err(explain(&name, &PupError::Damaged("no system files").into()));
    }
    Ok(pup.version)
}

/// Makes a pack and checks that the scene can use it. `report` gets a share from 0 to 1 with what is happening, and
/// returns whether to go on.
pub fn build(path: &Path, report: &mut dyn FnMut(f32, &'static str) -> bool) -> Result<Vec<u8>, Problems> {
    let name = path.display();
    let mut file = File::open(path).map_err(|e| explain(&name, &StreamError::Io(e).into()))?;
    build_from(&mut file, &name, Language::Hlsl, report)
}

/// Like [`build`], for a file that has no path. `name` only appears in the details of problems.
pub fn build_from(
    file: &mut (impl Read + Seek),
    name: &dyn Display,
    language: Language,
    report: &mut dyn FnMut(f32, &'static str) -> bool,
) -> Result<Vec<u8>, Problems> {
    let found = extract::lines_qrc(file, &mut |p| {
        let label = if p.stage == Stage::Checking { "Checking the PS3 update file" } else { "Reading the wave data" };
        if report(p.fraction * 0.95, label) { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
    })
    .map_err(|e| explain(name, &e))?;
    if !report(0.97, "Preparing the wave data") {
        return Err(Problems::cancelled());
    }
    let archive = Archive::parse(&found.bytes)
        .map_err(|e| Problems::new("The wave data is damaged. Download a fresh update file.", e))?;
    let assets = Assets::from_archive(&archive, &found.version)
        .map_err(|e| Problems::new("Some wave data is missing. Try PS3 update 4.93.", e))?;
    let pack = assets.to_bytes();
    // A pack that the app cannot use must not replace one that works.
    let check = Assets::from_bytes(&pack).map_err(|e| e.to_string());
    check
        .and_then(|assets| Scene::new(&assets, language).map_err(|e| e.to_string()))
        .map_err(|e| Problems::new("This update has different wave data. Try PS3 update 4.93.", e))?;
    Ok(pack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_files_get_an_explanation() {
        let missing = inspect(Path::new("no such file")).unwrap_err();
        assert!(missing.message.contains("missing") && !missing.cancelled);
        let other = inspect(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))).unwrap_err();
        assert!(other.message.contains("isn’t a PS3 update"), "{other:?}");
        assert!(build(Path::new("no such file"), &mut |_, _| true).is_err());
    }
}
