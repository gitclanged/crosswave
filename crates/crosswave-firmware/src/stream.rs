//! Forward-only byte streams shared by the container readers.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};

/// Why a stream could not deliver the bytes it was asked for.
#[derive(Debug)]
#[non_exhaustive]
pub enum StreamError {
    /// The underlying reader failed.
    Io(io::Error),
    /// The stream ended before the requested bytes.
    Ended,
    /// Compressed data is invalid.
    Corrupt,
    /// Compressed data expands past the limit for one section.
    TooLarge,
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "reading failed: {e}"),
            Self::Ended => f.write_str("the data ends too early"),
            Self::Corrupt => f.write_str("compressed data is corrupt"),
            Self::TooLarge => f.write_str("compressed data expands past the size limit"),
        }
    }
}

impl std::error::Error for StreamError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for StreamError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::UnexpectedEof { Self::Ended } else { Self::Io(e) }
    }
}

/// A forward-only source of bytes that can skip cheaply when its medium allows it.
pub trait Stream {
    /// Reads at least one byte unless `buf` is empty or the stream has ended (`Ok(0)`).
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, StreamError>;

    /// Discards exactly `n` bytes.
    fn skip(&mut self, mut n: u64) -> Result<(), StreamError> {
        let mut sink = vec![0; n.min(32 * 1024) as usize];
        while n > 0 {
            let want = n.min(sink.len() as u64) as usize;
            match self.read(&mut sink[..want])? {
                0 => return Err(StreamError::Ended),
                got => n -= got as u64,
            }
        }
        Ok(())
    }

    /// Reads until `buf` is full or the stream ends, returning the number of bytes read.
    fn read_up_to(&mut self, buf: &mut [u8]) -> Result<usize, StreamError> {
        let mut filled = 0;
        while filled < buf.len() {
            match self.read(&mut buf[filled..])? {
                0 => break,
                got => filled += got,
            }
        }
        Ok(filled)
    }

    /// Fills `buf` completely.
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), StreamError> {
        if self.read_up_to(buf)? == buf.len() { Ok(()) } else { Err(StreamError::Ended) }
    }
}

/// A byte range of a seekable reader.
#[derive(Debug)]
pub struct Window<'a, R> {
    inner: &'a mut R,
    next: u64,
    end: u64,
    positioned: bool,
}

impl<'a, R: Read + Seek> Window<'a, R> {
    /// Covers `len` bytes from `offset`. The range is not compared with the reader's length;
    /// reading past it reports [`StreamError::Ended`].
    pub fn new(inner: &'a mut R, offset: u64, len: u64) -> Self {
        Self { inner, next: offset, end: offset.saturating_add(len), positioned: false }
    }

    /// Bytes left in the window.
    pub fn remaining(&self) -> u64 {
        self.end - self.next
    }
}

impl<R: Read + Seek> Stream for Window<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, StreamError> {
        let want = self.remaining().min(buf.len() as u64) as usize;
        if want == 0 {
            return Ok(0);
        }
        if !self.positioned {
            self.inner.seek(SeekFrom::Start(self.next))?;
            self.positioned = true;
        }
        loop {
            match self.inner.read(&mut buf[..want]) {
                // The window promises more bytes than the reader has.
                Ok(0) => return Err(StreamError::Ended),
                Ok(got) => {
                    self.next += got as u64;
                    return Ok(got);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn skip(&mut self, n: u64) -> Result<(), StreamError> {
        if n > self.remaining() {
            return Err(StreamError::Ended);
        }
        self.next += n;
        self.positioned &= n == 0;
        Ok(())
    }
}
