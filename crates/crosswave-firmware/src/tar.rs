//! A streaming reader for the USTAR archives used inside the update.
//!
//! Both the POSIX and the older GNU header flavour occur. GNU long names are understood; PAX
//! headers are skipped like any other special entry.

use std::fmt;

use crate::stream::{Stream, StreamError};

const BLOCK: usize = 512;
const MAX_LONG_NAME: u64 = 4096;

/// Why an archive could not be read.
#[derive(Debug)]
#[non_exhaustive]
pub enum TarError {
    /// A header block is invalid.
    BadHeader(&'static str),
    /// An entry is larger than the caller allows.
    TooLarge {
        /// Size of the entry.
        size: u64,
        /// Largest size the caller accepts.
        limit: u64,
    },
    /// Reading failed.
    Stream(StreamError),
}

impl fmt::Display for TarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadHeader(what) => write!(f, "invalid tar header ({what})"),
            Self::TooLarge { size, limit } => {
                write!(f, "tar entry of {size} bytes exceeds the limit of {limit}")
            }
            Self::Stream(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for TarError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Stream(e) => Some(e),
            _ => None,
        }
    }
}

impl From<StreamError> for TarError {
    fn from(e: StreamError) -> Self {
        Self::Stream(e)
    }
}

/// One archive entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Path as stored, with `/` separators.
    pub path: String,
    /// Content length in bytes.
    pub size: u64,
    /// Position of the content in the archive.
    pub offset: u64,
    /// False for directories, links and other special entries.
    pub is_file: bool,
}

/// Walks the entries of an archive in order.
#[derive(Debug)]
pub struct TarReader<S> {
    stream: S,
    pos: u64,
    /// Unread bytes of the current entry, including its padding.
    pending: u64,
    /// Unread content bytes of the current entry.
    content: u64,
}

impl<S: Stream> TarReader<S> {
    /// Starts at the beginning of `stream`.
    pub fn new(stream: S) -> Self {
        Self { stream, pos: 0, pending: 0, content: 0 }
    }

    /// Moves to the next entry, or returns `None` at the end of the archive.
    pub fn next_entry(&mut self) -> Result<Option<Entry>, TarError> {
        let mut long_name = None;
        loop {
            self.stream.skip(self.pending)?;
            self.pos = self.pos.saturating_add(self.pending);
            self.pending = 0;
            self.content = 0;

            let mut block = [0; BLOCK];
            match self.stream.read_up_to(&mut block)? {
                0 => return Ok(None),
                BLOCK => self.pos += BLOCK as u64,
                _ => return Err(StreamError::Ended.into()),
            }
            if block == [0; BLOCK] {
                return Ok(None);
            }
            let header = Header::parse(&block)?;
            self.content = header.size;
            self.pending = header.size.checked_next_multiple_of(BLOCK as u64).ok_or(TarError::BadHeader("size"))?;

            if header.kind == b'L' {
                let mut name = self.read_content(MAX_LONG_NAME)?;
                name.truncate(name.iter().position(|&b| b == 0).unwrap_or(name.len()));
                long_name = Some(String::from_utf8_lossy(&name).into_owned());
                continue;
            }
            return Ok(Some(Entry {
                path: long_name.unwrap_or(header.path),
                size: header.size,
                offset: self.pos,
                is_file: matches!(header.kind, b'0' | 0),
            }));
        }
    }

    /// Reads the rest of the current entry, refusing entries larger than `limit`.
    pub fn read_content(&mut self, limit: u64) -> Result<Vec<u8>, TarError> {
        const STEP: u64 = 256 * 1024;
        if self.content > limit {
            return Err(TarError::TooLarge { size: self.content, limit });
        }
        // Grow as data arrives so that a lying size field cannot reserve memory by itself.
        let mut out = Vec::new();
        while self.content > 0 {
            let start = out.len();
            let step = self.content.min(STEP.max(start as u64));
            out.reserve_exact(step as usize);
            out.resize(start + step as usize, 0);
            self.stream.read_exact(&mut out[start..])?;
            self.content -= step;
            self.pending -= step;
            self.pos += step;
        }
        Ok(out)
    }

    /// Returns the underlying stream at its current position.
    pub fn into_inner(self) -> S {
        self.stream
    }
}

struct Header {
    path: String,
    size: u64,
    kind: u8,
}

impl Header {
    fn parse(block: &[u8; BLOCK]) -> Result<Self, TarError> {
        if &block[257..262] != b"ustar" {
            return Err(TarError::BadHeader("signature"));
        }
        let stored = octal(&block[148..156]).ok_or(TarError::BadHeader("checksum"))?;
        let sum: u64 =
            block.iter().enumerate().map(|(i, &b)| u64::from(if (148..156).contains(&i) { b' ' } else { b })).sum();
        if sum != stored {
            return Err(TarError::BadHeader("checksum"));
        }
        let name = text(&block[..100]);
        // Only the POSIX flavour ("ustar\0") has a path prefix; GNU keeps timestamps there.
        let prefix = if block[262] == 0 { text(&block[345..500]) } else { String::new() };
        Ok(Self {
            path: if prefix.is_empty() { name } else { format!("{prefix}/{name}") },
            size: octal(&block[124..136]).ok_or(TarError::BadHeader("size"))?,
            kind: block[156],
        })
    }
}

fn text(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn octal(field: &[u8]) -> Option<u64> {
    let digits = field.trim_ascii_start();
    let end = digits.iter().position(|b| matches!(b, 0 | b' ')).unwrap_or(digits.len());
    let digits = &digits[..end];
    // At most 12 octal digits, so this cannot overflow.
    (!digits.is_empty() && digits.iter().all(|b| (b'0'..=b'7').contains(b)))
        .then(|| digits.iter().fold(0, |n, b| n * 8 + u64::from(b - b'0')))
}

/// Reports whether `block` begins with a plausible tar header.
pub(crate) fn looks_like_tar(block: &[u8; BLOCK]) -> bool {
    Header::parse(block).is_ok()
}
