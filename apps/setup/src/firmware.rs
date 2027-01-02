use crate::{Failure, Report, Result, shell};
use crosswave_assets::{Assets, FILE_NAME};
use crosswave_scene::import::{self, Problems};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use windows::Win32::UI::Shell::FOLDERID_Downloads;

/// Where the wave comes from.
#[derive(Clone, Default)]
pub struct Source {
    /// The chosen update file.
    pub pup: Option<PathBuf>,
    /// A file picked by the user takes precedence over a suggestion.
    pub chosen: bool,
    /// There is wave data on this PC already.
    pub known: bool,
    /// Use that instead of the file.
    pub keep: bool,
}

impl Source {
    /// Without a choice, this takes what is there already, and offers an update file that is close by.
    pub fn new(pup: Option<PathBuf>, known: bool, exe: &Path) -> Self {
        let keep = known && pup.is_none();
        let downloads = || shell::folder(&FOLDERID_Downloads).ok();
        Self {
            chosen: pup.is_some(),
            pup: pup.or_else(|| import::suggest(&[exe.parent(), downloads().as_deref()])),
            known,
            keep,
        }
    }

    /// What people need for the next step.
    pub fn hint(&self) -> &'static str {
        if self.keep {
            "You can keep the wave data that is already on this PC."
        } else {
            "You need your PS3 update file to get started. You can download it from Sony for free."
        }
    }

    /// Makes a pack from the update file.
    pub fn build(&self, report: &mut Report) -> Result<Vec<u8>> {
        let pup = self.pup.as_ref().ok_or_else(|| {
            let message = "Choose your PS3 update file. In quiet mode use --pup PATH.";
            Failure::new(4, message, "No PS3UPDAT.PUP selected.")
        })?;
        build(pup, report)
    }
}

impl From<Problems> for Failure {
    fn from(problem: Problems) -> Self {
        if problem.cancelled { Self::cancelled() } else { Self::new(4, problem.message, problem.details) }
    }
}

/// The pack in a folder, if there is a good one.
pub fn read(dir: &Path) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    // Bound input as well as the inflater's output, even if the file grows during the read.
    const LIMIT: u64 = 17 << 20;
    let file = File::open(dir.join(FILE_NAME)).ok()?;
    if file.take(LIMIT + 1).read_to_end(&mut data).ok()? as u64 > LIMIT {
        return None;
    }
    Assets::from_bytes(&data).ok()?;
    Some(data)
}

pub fn installed(dir: &Path) -> Option<u64> {
    read(dir).map(|data| data.len() as u64)
}

pub fn build(path: &Path, report: &mut Report) -> Result<Vec<u8>> {
    Ok(import::build(path, &mut |share, label| report((share * 84.) as u8, label))?)
}
