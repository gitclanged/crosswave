//! Encrypted `SCE\0` packages (header type 3), the form in which the update ships system files.
//!
//! The package key unlocks a small block holding a second key, which unlocks the section table,
//! which in turn holds a key for every section. Sections are AES-128-CTR, usually over zlib.

use std::fmt;
use std::io::{Read, Seek};

use aes::cipher::{Block, BlockCipherDecrypt, KeyInit, KeyIvInit, StreamCipher};
use aes::{Aes128, Aes256};
use hmac::{Hmac, Mac};
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};
use sha1::Sha1;

use crate::bytes::{array, be16, be32, be64};
use crate::stream::{Stream, StreamError, Window};

/// Public package key (AES-256) of firmware update packages.
pub const PACKAGE_KEY: [u8; 32] = [
    0xA9, 0x78, 0x18, 0xBD, 0x19, 0x3A, 0x67, 0xA1, 0x6F, 0xE8, 0x3A, 0x85, 0x5E, 0x1B, 0xE9, 0xFB, 0x56, 0x40, 0x93,
    0x8D, 0x4D, 0xBC, 0xB2, 0xCB, 0x52, 0xC5, 0xA2, 0xF8, 0xB0, 0x2B, 0x10, 0x31,
];
/// Public initialisation vector that belongs to [`PACKAGE_KEY`].
pub const PACKAGE_IV: [u8; 16] =
    [0x4A, 0xCE, 0xF0, 0x12, 0x24, 0xFB, 0xEE, 0xDF, 0x82, 0x45, 0xF8, 0xFF, 0x10, 0x21, 0x1E, 0x6E];

const FIXED_HEADER: usize = 32;
const METADATA_INFO: usize = 64;
const METADATA_HEADER: usize = 32;
const SECTION_HEADER: usize = 48;
const TYPE_PACKAGE: u16 = 3;
const DEBUG_REVISION: u16 = 0x8000;
const MAX_HEADER: u64 = 64 * 1024;
const MAX_SECTIONS: usize = 64;
const MAX_KEYS: usize = 1024;
const MAX_INFLATED: u64 = 512 * 1024 * 1024;
const INPUT_BUFFER: u64 = 64 * 1024;

type Ctr128 = ctr::Ctr128BE<Aes128>;

/// Why a package could not be read.
#[derive(Debug)]
#[non_exhaustive]
pub enum SceError {
    /// The data is not an `SCE\0` container.
    NotAPackage,
    /// The container is valid but of a kind this crate does not read.
    Unsupported(&'static str),
    /// A header or table contradicts itself.
    Damaged(&'static str),
    /// Reading failed.
    Stream(StreamError),
}

impl fmt::Display for SceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAPackage => f.write_str("not a system package"),
            Self::Unsupported(what) => write!(f, "unsupported system package ({what})"),
            Self::Damaged(what) => write!(f, "damaged system package ({what})"),
            Self::Stream(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Stream(e) => Some(e),
            _ => None,
        }
    }
}

impl From<StreamError> for SceError {
    fn from(e: StreamError) -> Self {
        Self::Stream(e)
    }
}

/// One section of a package, with its keys resolved.
#[derive(Clone)]
pub struct Section {
    /// Position in the package.
    pub offset: u64,
    /// Stored (compressed) length.
    pub size: u64,
    /// Whether the content is a zlib stream.
    pub compressed: bool,
    cipher: Option<([u8; 16], [u8; 16])>,
    digest: Option<([u8; 64], [u8; 20])>,
}

impl fmt::Debug for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Section")
            .field("offset", &self.offset)
            .field("size", &self.size)
            .field("compressed", &self.compressed)
            .field("encrypted", &self.cipher.is_some())
            .field("authenticated", &self.digest.is_some())
            .finish()
    }
}

/// A package whose section table has been decrypted.
#[derive(Clone, Debug)]
pub struct Package {
    offset: u64,
    /// All sections in table order.
    pub sections: Vec<Section>,
}

impl Package {
    /// Decrypts the headers of the package stored in `len` bytes from `offset`.
    pub fn open<R: Read + Seek>(reader: &mut R, offset: u64, len: u64) -> Result<Self, SceError> {
        let mut window = Window::new(reader, offset, len);
        let mut header = vec![0; FIXED_HEADER];
        if window.read_up_to(&mut header)? < FIXED_HEADER || &header[..4] != b"SCE\0" {
            return Err(SceError::NotAPackage);
        }
        let field = SceError::Damaged("header");
        let (Some(revision), Some(kind), Some(metadata), Some(header_len)) =
            (be16(&header, 8), be16(&header, 10), be32(&header, 12), be64(&header, 16))
        else {
            return Err(field);
        };
        if kind != TYPE_PACKAGE {
            return Err(SceError::Unsupported("type"));
        }
        if revision & DEBUG_REVISION != 0 {
            return Err(SceError::Unsupported("debug package"));
        }
        let info_at = FIXED_HEADER as u64 + u64::from(metadata);
        let table_at = info_at + METADATA_INFO as u64;
        if header_len > MAX_HEADER.min(len) || table_at + METADATA_HEADER as u64 > header_len {
            return Err(field);
        }
        header.resize(header_len as usize, 0);
        window.read_exact(&mut header[FIXED_HEADER..])?;

        let (info_at, table_at) = (info_at as usize, table_at as usize);
        let (key, iv) = unlock_metadata(&mut header[info_at..table_at])?;
        let table = &mut header[table_at..];
        Ctr128::new(&key.into(), &iv.into()).apply_keystream(table);
        Ok(Self { offset, sections: read_sections(table, len)? })
    }

    /// Opens one section for reading.
    pub fn section<'a, R: Read + Seek>(&self, reader: &'a mut R, section: &Section) -> SectionReader<'a, R> {
        SectionReader {
            source: Window::new(reader, self.offset.saturating_add(section.offset), section.size),
            cipher: section.cipher.map(|(key, iv)| Ctr128::new(&key.into(), &iv.into())),
            digest: section.digest.map(|(key, expected)| (Hmac::new(&key.into()), expected)),
            input: vec![0; section.size.min(INPUT_BUFFER) as usize],
            start: 0,
            end: 0,
            inflater: section.compressed.then(|| InflateState::new_boxed(DataFormat::Zlib)),
            finished: false,
            produced: 0,
        }
    }
}

/// Decrypts the metadata info block (AES-256-CBC) and returns the key and IV inside it.
fn unlock_metadata(info: &mut [u8]) -> Result<([u8; 16], [u8; 16]), SceError> {
    let cipher = Aes256::new(&PACKAGE_KEY.into());
    let mut previous = PACKAGE_IV;
    for chunk in info.as_chunks_mut::<16>().0 {
        let encrypted = *chunk;
        let mut block: Block<Aes256> = encrypted.into();
        cipher.decrypt_block(&mut block);
        *chunk = std::array::from_fn(|i| block[i] ^ previous[i]);
        previous = encrypted;
    }
    // Each value is followed by 16 zero bytes, which tells a wrong key from a right one.
    match (array(info, 0), array(info, 16), array(info, 32), array(info, 48)) {
        (Some(key), Some(pad), Some(iv), Some(tail)) if pad == [0; 16] && tail == pad => Ok((key, iv)),
        _ => Err(SceError::Damaged("package key")),
    }
}

fn read_sections(table: &[u8], package_len: u64) -> Result<Vec<Section>, SceError> {
    const BAD: SceError = SceError::Damaged("section table");
    let section_count = be32(table, 12).ok_or(BAD)? as usize;
    let key_count = be32(table, 16).ok_or(BAD)? as usize;
    if section_count > MAX_SECTIONS || key_count > MAX_KEYS {
        return Err(BAD);
    }
    let keys_at = METADATA_HEADER + SECTION_HEADER * section_count;
    let keys = table.get(keys_at..keys_at + 16 * key_count).ok_or(BAD)?;
    let key = |index: u32| array::<16>(keys, (index as usize).checked_mul(16)?);

    (0..section_count)
        .map(|i| {
            let at = METADATA_HEADER + SECTION_HEADER * i;
            let word = |n: usize| be32(table, at + 16 + 4 * n).ok_or(BAD);
            let offset = be64(table, at).ok_or(BAD)?;
            let size = be64(table, at + 8).ok_or(BAD)?;
            if offset.checked_add(size).is_none_or(|end| end > package_len) {
                return Err(BAD);
            }
            // Words: type, index, hashed, digest slot, encrypted, key slot, IV slot, compressed.
            let cipher = match word(4)? {
                3 => Some((key(word(5)?).ok_or(BAD)?, key(word(6)?).ok_or(BAD)?)),
                _ => None,
            };
            // A 20-byte digest padded to two slots, then a 64-byte HMAC key in four.
            let digest = match word(2)? {
                2 => {
                    let at = (word(3)? as usize).checked_mul(16).ok_or(BAD)?;
                    Some((array(keys, at.checked_add(32).ok_or(BAD)?).ok_or(BAD)?, array(keys, at).ok_or(BAD)?))
                }
                _ => None,
            };
            Ok(Section { offset, size, compressed: word(7)? == 2, cipher, digest })
        })
        .collect()
}

/// Decrypts and inflates a section on the fly.
pub struct SectionReader<'a, R> {
    source: Window<'a, R>,
    cipher: Option<Ctr128>,
    digest: Option<(Hmac<Sha1>, [u8; 20])>,
    input: Vec<u8>,
    start: usize,
    end: usize,
    inflater: Option<Box<InflateState>>,
    finished: bool,
    produced: u64,
}

impl<R: Read + Seek> SectionReader<'_, R> {
    /// Loads the next piece of decrypted input. Returns false at the end of the section.
    fn refill(&mut self) -> Result<bool, StreamError> {
        let got = self.source.read(&mut self.input)?;
        let data = &mut self.input[..got];
        if let Some(cipher) = &mut self.cipher {
            cipher.apply_keystream(data);
        }
        if let Some((mac, _)) = &mut self.digest {
            mac.update(data);
        }
        self.start = 0;
        self.end = got;
        Ok(got > 0)
    }

    /// Reads whatever is left of the section and checks its digest.
    ///
    /// Returns false when the section carries no digest to check against.
    pub fn verify(mut self) -> Result<bool, SceError> {
        if self.digest.is_none() {
            return Ok(false);
        }
        while self.refill()? {}
        match self.digest {
            Some((mac, expected)) => {
                mac.verify_slice(&expected).map(|()| true).map_err(|_| SceError::Damaged("section checksum"))
            }
            None => Ok(false),
        }
    }
}

impl<R: Read + Seek> Stream for SectionReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, StreamError> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let more = self.start < self.end || (!self.finished && self.refill()?);
            let available = &self.input[self.start..self.end];
            let Some(inflater) = &mut self.inflater else {
                let n = available.len().min(buf.len());
                buf[..n].copy_from_slice(&available[..n]);
                self.start += n;
                return Ok(n);
            };
            if self.finished {
                return Ok(0);
            }
            let step = inflate(inflater, available, buf, MZFlush::None);
            self.start += step.bytes_consumed;
            self.produced += step.bytes_written as u64;
            match step.status {
                Ok(MZStatus::StreamEnd) => self.finished = true,
                Ok(_) | Err(MZError::Buf) => {}
                Err(_) => return Err(StreamError::Corrupt),
            }
            if self.produced > MAX_INFLATED {
                return Err(StreamError::TooLarge);
            }
            if step.bytes_written > 0 || self.finished {
                return Ok(step.bytes_written);
            }
            if !more {
                return Err(StreamError::Ended);
            }
        }
    }
}
