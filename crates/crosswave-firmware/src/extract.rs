//! Finds one system file inside an update file.

use std::fmt;
use std::fs::File;
use std::io::{Read, Seek};
use std::ops::ControlFlow;
use std::path::Path;

use crate::pup::{MEMBER_UPDATE_FILES, Pup, PupError};
use crate::sce::{Package, SceError};
use crate::stream::{Stream, StreamError, Window};
use crate::tar::{self, TarError, TarReader};

/// Path of the XMB background resources in the console's file system.
pub const LINES_QRC: &str = "dev_flash/vsh/resource/qgl/lines.qrc";

/// Start of the name of the package that holds [`LINES_QRC`] in firmware 4.93.
///
/// Meant for [`Options::try_first`]: other firmware may keep the file elsewhere.
pub const LINES_PACKAGE: &str = "dev_flash_013.";

const MAX_PACKAGES: usize = 4096;
const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Share of the progress bar given to checking the update file.
const CHECK_SHARE: f32 = 0.9;

/// What the extractor is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    /// Comparing the update file with its checksum.
    Checking,
    /// Looking for the file in the system packages.
    Searching,
    /// Finished.
    Done,
}

/// A progress report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    /// Overall progress from 0 to 1. Never decreases.
    pub fraction: f32,
    /// Current stage.
    pub stage: Stage,
}

/// Receives progress reports. Return [`ControlFlow::Break`] to cancel.
pub type OnProgress<'a> = &'a mut dyn FnMut(Progress) -> ControlFlow<()>;

/// How to extract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options<'a> {
    /// Check the whole file collection against the update's own checksum first.
    ///
    /// This reads the entire file once. Without it the package holding the result is still
    /// checked, so the output is trustworthy either way; only damage elsewhere goes unnoticed.
    pub check_whole_update: bool,
    /// Packages whose name starts with this are searched before the others.
    pub try_first: Option<&'a str>,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self { check_whole_update: true, try_first: None }
    }
}

/// An extracted system file.
#[derive(Clone, Debug)]
pub struct Extracted {
    /// Firmware version of the update, such as `4.93`.
    pub version: String,
    /// Name of the package that held the file.
    pub package: String,
    /// The file.
    pub bytes: Vec<u8>,
}

/// Broad cause of a failure, for choosing a message or a recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Problem {
    /// The user picked some other file.
    NotAPup,
    /// The download is incomplete.
    Truncated,
    /// The download is corrupt.
    Damaged,
    /// An intact update that this crate cannot use.
    Unsupported,
    /// The disk or file system reported an error.
    Io,
    /// The caller cancelled.
    Cancelled,
}

/// Why extraction failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum ExtractError {
    /// The update file itself was rejected.
    Pup(PupError),
    /// An archive inside the update is invalid.
    Tar(TarError),
    /// A package inside the update is invalid.
    Sce(SceError),
    /// The update does not contain the file.
    NotFound(String),
}

impl ExtractError {
    /// Classifies the error.
    pub fn problem(&self) -> Problem {
        let stream = match self {
            Self::NotFound(_) | Self::Sce(SceError::Unsupported(_)) => return Problem::Unsupported,
            Self::Pup(PupError::NotAPup) => return Problem::NotAPup,
            Self::Pup(PupError::Truncated { .. }) => return Problem::Truncated,
            Self::Pup(PupError::Cancelled) => return Problem::Cancelled,
            Self::Pup(PupError::Stream(e)) | Self::Tar(TarError::Stream(e)) | Self::Sce(SceError::Stream(e)) => e,
            Self::Pup(_) | Self::Tar(_) | Self::Sce(_) => return Problem::Damaged,
        };
        match stream {
            StreamError::Io(_) => Problem::Io,
            _ => Problem::Damaged,
        }
    }
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pup(e) => e.fmt(f),
            Self::Tar(e) => e.fmt(f),
            Self::Sce(e) => e.fmt(f),
            Self::NotFound(path) => write!(f, "this update does not contain {path}"),
        }
    }
}

impl std::error::Error for ExtractError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Pup(e) => Some(e),
            Self::Tar(e) => Some(e),
            Self::Sce(e) => Some(e),
            Self::NotFound(_) => None,
        }
    }
}

impl From<PupError> for ExtractError {
    fn from(e: PupError) -> Self {
        Self::Pup(e)
    }
}

impl From<TarError> for ExtractError {
    fn from(e: TarError) -> Self {
        Self::Tar(e)
    }
}

impl From<SceError> for ExtractError {
    fn from(e: SceError) -> Self {
        Self::Sce(e)
    }
}

impl From<StreamError> for ExtractError {
    fn from(e: StreamError) -> Self {
        Self::Pup(PupError::Stream(e))
    }
}

/// Extracts [`LINES_QRC`] from the update file at `path` after checking the whole update.
pub fn lines_qrc_from_path(path: impl AsRef<Path>, on_progress: OnProgress) -> Result<Extracted, ExtractError> {
    let mut file = File::open(path).map_err(StreamError::Io)?;
    lines_qrc(&mut file, on_progress)
}

/// Extracts [`LINES_QRC`] from an update file after checking the whole update.
pub fn lines_qrc<R: Read + Seek>(reader: &mut R, on_progress: OnProgress) -> Result<Extracted, ExtractError> {
    let options = Options { try_first: Some(LINES_PACKAGE), ..Options::default() };
    system_file(reader, LINES_QRC, options, on_progress)
}

/// Extracts any file of the console's system partition, such as `dev_flash/vsh/etc/version.txt`.
///
/// Packages are decrypted one after another until the file turns up.
pub fn system_file<R: Read + Seek>(
    reader: &mut R,
    path: &str,
    options: Options,
    on_progress: OnProgress,
) -> Result<Extracted, ExtractError> {
    let mut report = |stage, fraction: f32| match on_progress(Progress { fraction, stage }) {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(()) => Err(PupError::Cancelled),
    };

    let pup = Pup::open(reader)?;
    let files = pup.member(MEMBER_UPDATE_FILES).ok_or(PupError::Damaged("no system files"))?;
    let mut base = 0.0;
    if options.check_whole_update {
        base = CHECK_SHARE;
        let total = files.size.max(1) as f32;
        Pup::verify(reader, files, &mut |done| match report(Stage::Checking, CHECK_SHARE * done as f32 / total) {
            Ok(()) => ControlFlow::Continue(()),
            Err(_) => ControlFlow::Break(()),
        })?;
    }

    let mut packages = list_packages(reader, files.offset, files.size)?;
    if let Some(prefix) = options.try_first {
        // Stable, so the rest stay in their original order.
        packages.sort_by_key(|p| !p.path.starts_with(prefix));
    }
    let count = packages.len() as f32;
    for (index, package) in packages.into_iter().enumerate() {
        let fraction = base + (1.0 - base) * index as f32 / count;
        let mut poll = || report(Stage::Searching, fraction);
        poll()?;
        let offset = files.offset + package.offset;
        if let Some(bytes) = search_package(reader, offset, package.size, path, &mut poll)? {
            report(Stage::Done, 1.0)?;
            return Ok(Extracted { version: pup.version, package: package.path, bytes });
        }
    }
    Err(ExtractError::NotFound(path.to_owned()))
}

/// Lists the packages that make up the system partition.
fn list_packages<R: Read + Seek>(reader: &mut R, offset: u64, size: u64) -> Result<Vec<tar::Entry>, TarError> {
    let mut archive = TarReader::new(Window::new(reader, offset, size));
    let mut packages = Vec::new();
    while let Some(entry) = archive.next_entry()? {
        if entry.is_file && entry.path.starts_with("dev_flash") && entry.path.contains(".tar.") {
            if packages.len() == MAX_PACKAGES {
                return Err(TarError::BadHeader("too many packages"));
            }
            packages.push(entry);
        }
    }
    Ok(packages)
}

fn search_package<R: Read + Seek>(
    reader: &mut R,
    offset: u64,
    size: u64,
    path: &str,
    poll: &mut dyn FnMut() -> Result<(), PupError>,
) -> Result<Option<Vec<u8>>, ExtractError> {
    let package = Package::open(reader, offset, size)?;
    for section in &package.sections {
        // The first sections describe the package; the archive is recognised by its content.
        let mut head = [0; 512];
        let got = package.section(reader, section).read_up_to(&mut head)?;
        if got < head.len() || !tar::looks_like_tar(&head) {
            continue;
        }
        let mut archive = TarReader::new(package.section(reader, section));
        while let Some(entry) = archive.next_entry()? {
            poll()?;
            if entry.is_file && entry.path == path {
                let bytes = archive.read_content(MAX_FILE)?;
                archive.into_inner().verify()?;
                return Ok(Some(bytes));
            }
        }
    }
    Ok(None)
}
