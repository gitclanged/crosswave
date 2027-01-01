//! `QRCC` / `QRCF` resource archives.
//!
//! `QRCF` is a binary XML tree of `file` elements. Each has a `src` attribute (offset and exact
//! length in the data area) and an `id` attribute (its path). `QRCC` wraps the same in zlib.

use std::fmt;
use std::ops::Range;

use miniz_oxide::inflate::decompress_slice_iter_to_slice;

use crate::bytes::{be32, be64};

const MAX_IMAGE: usize = 64 * 1024 * 1024;
const MAX_FILES: usize = 65_536;
const MAX_NAME: usize = 1024;
/// Deflate cannot expand data by more than about 1032 to 1.
const MAX_RATIO: usize = 1040;
const HEADER: usize = 64;
const NODE: usize = 28;
const ATTRIBUTE: usize = 16;
const TYPE_FILE: u32 = 6;
const TYPE_ID: u32 = 7;
const NONE: u32 = u32::MAX;

/// Why a resource archive could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum QrcError {
    /// The data is not a resource archive.
    NotAnArchive,
    /// The compressed form does not unpack to the promised size.
    Corrupt,
    /// The archive is larger than any real one.
    TooLarge,
    /// A table or reference is out of range.
    Damaged(&'static str),
}

impl fmt::Display for QrcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnArchive => f.write_str("not a QRC resource archive"),
            Self::Corrupt => f.write_str("the resource archive is corrupt"),
            Self::TooLarge => f.write_str("the resource archive is too large"),
            Self::Damaged(what) => write!(f, "the resource archive is damaged ({what})"),
        }
    }
}

impl std::error::Error for QrcError {}

/// Where a file's name and content lie in the image.
#[derive(Clone)]
struct Member {
    name: Range<usize>,
    content: Range<usize>,
}

/// An unpacked archive.
#[derive(Clone)]
pub struct Archive {
    image: Vec<u8>,
    files: Vec<Member>,
}

impl fmt::Debug for Archive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter().map(|(name, data)| (name, data.len()))).finish()
    }
}

impl Archive {
    /// Unpacks an archive in either form.
    pub fn parse(data: &[u8]) -> Result<Self, QrcError> {
        let image = match data.get(..4) {
            Some(b"QRCF") if data.len() > MAX_IMAGE => return Err(QrcError::TooLarge),
            Some(b"QRCF") => data.to_vec(),
            Some(b"QRCC") => inflate(data)?,
            _ => return Err(QrcError::NotAnArchive),
        };
        let files = read_tree(&image)?;
        Ok(Self { image, files })
    }

    /// Number of files.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether the archive has no files.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Returns the content of the file called `name`, for example `textures/month_bg/rgb/01.dds`.
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.iter().find(|(n, _)| *n == name).map(|(_, data)| data)
    }

    /// Iterates over names and contents in archive order.
    ///
    /// Names come from the archive. Check them before using them as file system paths.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files.iter().map(|file| {
            // Validated while parsing.
            let name = str::from_utf8(&self.image[file.name.clone()]).unwrap_or_default();
            (name, &self.image[file.content.clone()])
        })
    }
}

fn inflate(data: &[u8]) -> Result<Vec<u8>, QrcError> {
    let size = be32(data, 4).ok_or(QrcError::Corrupt)? as usize;
    let packed = &data[8..];
    if size > MAX_IMAGE {
        return Err(QrcError::TooLarge);
    }
    if size / MAX_RATIO > packed.len() {
        return Err(QrcError::Corrupt);
    }
    let mut image = vec![0; size];
    match decompress_slice_iter_to_slice(&mut image, std::iter::once(packed), true, false) {
        Ok(got) if got == size => Ok(image),
        _ => Err(QrcError::Corrupt),
    }
}

/// A table of the archive, addressed by offsets relative to its start.
struct Table<'a> {
    start: usize,
    bytes: &'a [u8],
}

impl<'a> Table<'a> {
    fn new(image: &'a [u8], field: usize) -> Option<Self> {
        let place = be64(image, field)?;
        let (start, len) = ((place >> 32) as usize, (place & 0xffff_ffff) as usize);
        let bytes = image.get(start..start.checked_add(len)?)?;
        Some(Self { start, bytes })
    }

    /// Range within the image of the NUL-terminated UTF-8 text at `at`.
    fn text(&self, at: usize) -> Option<Range<usize>> {
        let rest = self.bytes.get(at..)?;
        // The limit keeps the time for many unterminated texts low.
        let text = &rest[..rest.iter().take(MAX_NAME + 1).position(|&b| b == 0)?];
        str::from_utf8(text).ok()?;
        let start = self.start + at;
        Some(start..start + text.len())
    }

    fn is(&self, at: u32, expected: &str) -> bool {
        let rest = self.bytes.get(at as usize..).and_then(|rest| rest.strip_prefix(expected.as_bytes()));
        rest.is_some_and(|rest| rest.first() == Some(&0))
    }
}

fn read_tree(image: &[u8]) -> Result<Vec<Member>, QrcError> {
    if image.len() < HEADER || &image[..4] != b"QRCF" {
        return Err(QrcError::Damaged("header"));
    }
    let table = |field, what| Table::new(image, field).ok_or(QrcError::Damaged(what));
    let tree = table(8, "tree")?;
    let ids = table(16, "names")?;
    let strings = table(24, "strings")?;
    let data = table(48, "data")?;

    let mut files = Vec::new();
    // Files that share content could make a small archive expand without limit when somebody copies them.
    let mut left = data.bytes.len();
    // Nodes are stored back to back in document order, so a linear walk visits each one exactly
    // once whatever its links say.
    let mut at = 0;
    while at < tree.bytes.len() {
        let word = |n: usize| be32(tree.bytes, at + 4 * n).ok_or(QrcError::Damaged("tree"));
        let element = word(0)?;
        let attributes = word(1)? as usize;
        let next = attributes
            .checked_mul(ATTRIBUTE)
            .and_then(|n| n.checked_add(at + NODE))
            .filter(|&end| end <= tree.bytes.len())
            .ok_or(QrcError::Damaged("tree"))?;
        if strings.is(element, "file") {
            let (mut name, mut content) = (None, None);
            for i in 0..attributes {
                let field = NODE / 4 + i * ATTRIBUTE / 4;
                let (key, kind) = (word(field)?, word(field + 1)?);
                let (first, second) = (word(field + 2)?, word(field + 3)?);
                if kind == TYPE_ID && strings.is(key, "id") {
                    // An id record is the owning node's offset followed by the text.
                    let record = first as usize;
                    if first == NONE || be32(ids.bytes, record) != u32::try_from(at).ok() {
                        return Err(QrcError::Damaged("name reference"));
                    }
                    name = ids.text(record + 4);
                } else if kind == TYPE_FILE && strings.is(key, "src") {
                    let (offset, len) = (first as usize, second as usize);
                    content = offset
                        .checked_add(len)
                        .filter(|&end| end <= data.bytes.len())
                        .map(|end| data.start + offset..data.start + end);
                }
            }
            match (name, content) {
                (Some(name), Some(content)) if files.len() < MAX_FILES && content.len() <= left => {
                    left -= content.len();
                    files.push(Member { name, content });
                }
                _ => return Err(QrcError::Damaged("file entry")),
            }
        }
        at = next;
    }
    Ok(files)
}
