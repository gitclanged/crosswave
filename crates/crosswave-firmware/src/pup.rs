//! The outer `SCEUF` update file: a header, a member table and a keyed digest for each.

use std::fmt;
use std::io::{Read, Seek, SeekFrom};
use std::ops::ControlFlow;

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

use crate::bytes::{array, be64};
use crate::stream::{Stream, StreamError, Window};

/// Member holding the firmware version as text.
pub const MEMBER_VERSION: u64 = 0x100;
/// Member holding `update_files.tar`.
pub const MEMBER_UPDATE_FILES: u64 = 0x300;

const MAGIC: &[u8; 8] = b"SCEUF\0\0\0";
const FIXED_HEADER: usize = 48;
const TABLE_ENTRY: usize = 32;
const HEADER_DIGEST: usize = 32;
const MAX_MEMBERS: u64 = 64;
const MAX_VERSION_TEXT: u64 = 64;

/// Public HMAC-SHA1 key of the update container.
pub const HMAC_KEY: [u8; 64] = [
    0xF4, 0x91, 0xAD, 0x94, 0xC6, 0x81, 0x10, 0x96, 0x91, 0x5F, 0xD5, 0xD2, 0x44, 0x81, 0xAE, 0xDC, 0xED, 0xED, 0xBE,
    0x6B, 0xE5, 0x13, 0x72, 0x4D, 0xD8, 0xF7, 0xB6, 0x91, 0xE8, 0x8A, 0x38, 0xF4, 0xB5, 0x16, 0x2B, 0xFB, 0xEC, 0xBE,
    0x3A, 0x62, 0x18, 0x5D, 0xD7, 0xC9, 0x4D, 0xA2, 0x22, 0x5A, 0xDA, 0x3F, 0xBF, 0xCE, 0x55, 0x5B, 0x9E, 0xA9, 0x64,
    0x98, 0x29, 0xEB, 0x30, 0xCE, 0x83, 0x66,
];

/// Why a file was not accepted as a PS3 update. The text is fit to show to a user.
#[derive(Debug)]
#[non_exhaustive]
pub enum PupError {
    /// The file is something else entirely.
    NotAPup,
    /// The file is a PS3 update but stops early, typically after an interrupted download.
    Truncated {
        /// Size the header promises.
        expected: u64,
        /// Size of the file.
        actual: u64,
    },
    /// The file is a PS3 update whose contents have changed since it was published.
    Damaged(&'static str),
    /// The caller stopped the operation.
    Cancelled,
    /// Reading failed.
    Stream(StreamError),
}

impl fmt::Display for PupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAPup => f.write_str("this is not a PS3 system software update file"),
            Self::Truncated { expected, actual } => {
                write!(f, "the PS3 update file is incomplete ({actual} of {expected} bytes)")
            }
            Self::Damaged(what) => write!(f, "the PS3 update file is damaged ({what})"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Stream(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for PupError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Stream(e) => Some(e),
            _ => None,
        }
    }
}

impl From<StreamError> for PupError {
    fn from(e: StreamError) -> Self {
        Self::Stream(e)
    }
}

/// One entry of the member table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Identifies the content, for example [`MEMBER_UPDATE_FILES`].
    pub id: u64,
    /// Position in the file.
    pub offset: u64,
    /// Length in bytes.
    pub size: u64,
    /// HMAC-SHA1 of the content.
    pub digest: [u8; 20],
}

/// A validated update header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pup {
    /// Firmware version such as `4.93`.
    pub version: String,
    /// Build number of the firmware image.
    pub image_version: u64,
    /// All members in file order.
    pub members: Vec<Member>,
}

impl Pup {
    /// Reads and authenticates the header and the version member.
    ///
    /// This touches under 4 KB, so it suits an immediate check when a user picks a file. It proves
    /// that the header is intact and the file is long enough; [`Pup::verify`] checks the contents.
    pub fn open<R: Read + Seek>(reader: &mut R) -> Result<Self, PupError> {
        let actual = reader.seek(SeekFrom::End(0)).map_err(StreamError::from)?;
        let mut window = Window::new(reader, 0, actual);
        let mut header = vec![0; FIXED_HEADER];
        let got = window.read_up_to(&mut header)?;
        if header.get(..MAGIC.len()) != Some(MAGIC) {
            return Err(PupError::NotAPup);
        }
        if got < FIXED_HEADER {
            return Err(PupError::Truncated { expected: FIXED_HEADER as u64, actual });
        }

        let field = |at| be64(&header, at).ok_or(PupError::Damaged("header"));
        let image_version = field(16)?;
        let count = field(24)?;
        let header_len = field(32)?;
        let data_len = field(40)?;
        if count == 0 || count > MAX_MEMBERS {
            return Err(PupError::Damaged("member count"));
        }
        let count = count as usize;
        let signed_len = FIXED_HEADER + 2 * TABLE_ENTRY * count;
        if header_len != (signed_len + HEADER_DIGEST) as u64 {
            return Err(PupError::Damaged("header size"));
        }
        if actual < header_len {
            return Err(PupError::Truncated { expected: header_len, actual });
        }
        header.resize(signed_len + HEADER_DIGEST, 0);
        window.read_exact(&mut header[FIXED_HEADER..])?;
        mac()
            .chain_update(&header[..signed_len])
            .verify_slice(&header[signed_len..signed_len + 20])
            .map_err(|_| PupError::Damaged("header checksum"))?;

        // The header is authentic from here on, so a short file is a short download.
        let expected = header_len.checked_add(data_len).ok_or(PupError::Damaged("size"))?;
        let members = read_members(&header, count, header_len, expected)?;
        if actual < expected {
            return Err(PupError::Truncated { expected, actual });
        }

        let mut pup = Self { version: String::new(), image_version, members };
        pup.version = pup.read_version(reader)?;
        Ok(pup)
    }

    /// Finds a member by id.
    pub fn member(&self, id: u64) -> Option<&Member> {
        self.members.iter().find(|m| m.id == id)
    }

    /// Checks a member against its digest. `progress` receives the bytes checked so far and can
    /// stop the operation.
    pub fn verify<R: Read + Seek>(
        reader: &mut R,
        member: &Member,
        progress: &mut dyn FnMut(u64) -> ControlFlow<()>,
    ) -> Result<(), PupError> {
        let mut window = Window::new(reader, member.offset, member.size);
        let mut mac = mac();
        let mut chunk = vec![0; member.size.min(256 * 1024) as usize];
        loop {
            if progress(member.size - window.remaining()).is_break() {
                return Err(PupError::Cancelled);
            }
            match window.read(&mut chunk)? {
                0 => break,
                got => mac.update(&chunk[..got]),
            }
        }
        mac.verify_slice(&member.digest).map_err(|_| PupError::Damaged("content checksum"))
    }

    fn read_version<R: Read + Seek>(&self, reader: &mut R) -> Result<String, PupError> {
        let member = self
            .member(MEMBER_VERSION)
            .filter(|m| m.size <= MAX_VERSION_TEXT)
            .ok_or(PupError::Damaged("version entry"))?;
        let mut text = vec![0; member.size as usize];
        Window::new(reader, member.offset, member.size).read_exact(&mut text)?;
        mac().chain_update(&text).verify_slice(&member.digest).map_err(|_| PupError::Damaged("version checksum"))?;
        let text = str::from_utf8(&text).map_err(|_| PupError::Damaged("version text"))?;
        Ok(text.trim_matches(['\0', ' ', '\r', '\n']).to_owned())
    }
}

fn mac() -> Hmac<Sha1> {
    Hmac::new(&HMAC_KEY.into())
}

fn read_members(header: &[u8], count: usize, header_len: u64, expected: u64) -> Result<Vec<Member>, PupError> {
    const BAD: PupError = PupError::Damaged("member table");
    let digests = FIXED_HEADER + TABLE_ENTRY * count;
    (0..count)
        .map(|index| {
            let at = FIXED_HEADER + TABLE_ENTRY * index;
            let id = be64(header, at).ok_or(BAD)?;
            let offset = be64(header, at + 8).ok_or(BAD)?;
            let size = be64(header, at + 16).ok_or(BAD)?;
            let end = offset.checked_add(size).ok_or(BAD)?;
            if offset < header_len || end > expected {
                return Err(BAD);
            }
            // Digest entries name the member they belong to by table position.
            let digest = (0..count)
                .map(|i| digests + TABLE_ENTRY * i)
                .find(|&d| be64(header, d) == Some(index as u64))
                .and_then(|d| array(header, d + 8))
                .ok_or(BAD)?;
            Ok(Member { id, offset, size, digest })
        })
        .collect()
}
