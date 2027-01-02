//! The asset pack: the parts of the user's `lines.qrc` that Crosswave needs, in one small file.
//!
//! Setup writes the pack once; the native app and the Wallpaper Engine build read it. It contains Sony's data, so it
//! stays on the PC it was made on.
//!
//! Layout (little-endian): the magic, the CRC-32 and the length of the unpacked body, then the body as a zlib stream.
//! The body is the firmware version followed by `(name, bytes)` records, every string and blob prefixed by its length.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crosswave_firmware::qrc::Archive;

pub mod lock;

/// File name of the pack inside the install folder.
pub const FILE_NAME: &str = "wave.cwpack";

const MAGIC: &[u8; 8] = b"CWPACK\x01\n";
const HEADER: usize = MAGIC.len() + 8;
/// Far above the real size (about 0.5 MB), low enough that a corrupt header cannot exhaust memory.
const MAX_BODY: usize = 16 << 20;

/// Members the scene cannot do without, besides the month pictures.
const REQUIRED: &[&str] = &[
    "BACKGROUND.mnu",
    "HDR.mnu",
    "LINE1.mnu",
    "PARTICLES.mnu",
    "override/day/LINE1.mnu",
    "override/night/LINE1.mnu",
    "override/yoake/LINE1.mnu",
    "override/higure/LINE1.mnu",
    "lib/moyou/back_colours0.fpo",
    "lib/moyou/lines1.vpo",
    "lib/moyou/lines1.fpo",
    "lib/particles/particles_quads.vpo",
    "lib/particles/particles_quads.fpo",
    "lib/particles/particles_second.vpo",
    "lib/particles/particles_second.fpo",
    "textures/TGA/freslut1.tga",
    "particles/proc_iridescent.tga",
];

/// The background picture of a month (1 to 12).
pub fn month_picture(month: u32, night: bool) -> String {
    format!("textures/month_bg/{}/{month:02}.dds", if night { "night" } else { "rgb" })
}

fn required() -> impl Iterator<Item = String> {
    let months = (1..=12).flat_map(|month| [month_picture(month, false), month_picture(month, true)]);
    REQUIRED.iter().map(|name| (*name).to_owned()).chain(months)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackError {
    /// The file is not a pack, or was written by an incompatible version.
    NotAPack,
    /// The file is a pack but its contents are damaged.
    Damaged,
    /// The firmware's archive lacks something the renderers need.
    Missing(String),
    /// The firmware's archive holds far more wave data than expected.
    TooLarge,
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAPack => f.write_str("this is not a Crosswave asset pack, or it was made by another version"),
            Self::Damaged => f.write_str("the asset pack is damaged; run setup again"),
            Self::Missing(name) => write!(f, "the firmware does not contain `{name}`"),
            Self::TooLarge => f.write_str("the firmware contains too much wave data"),
        }
    }
}

impl std::error::Error for PackError {}

/// Named files taken from `lines.qrc`, under their original names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assets {
    firmware_version: String,
    members: BTreeMap<String, Vec<u8>>,
}

impl Assets {
    /// Selects what Crosswave needs from the firmware's archive.
    pub fn from_archive(archive: &Archive, firmware_version: &str) -> Result<Self, PackError> {
        // All numbers are kept, because the settings of the modes lie in many small files.
        let needed: BTreeSet<String> = required().collect();
        let wanted = |(name, _): &(&str, &[u8])| name.ends_with(".mnu") || needed.contains(*name);
        // Half of what a pack may hold leaves room for the lengths and the version.
        if archive.iter().filter(wanted).map(|(name, data)| name.len() + data.len()).sum::<usize>() > MAX_BODY / 2 {
            return Err(PackError::TooLarge);
        }
        let members = archive.iter().filter(wanted).map(|(name, data)| (name.to_owned(), data.to_vec())).collect();
        Self { firmware_version: firmware_version.trim().to_owned(), members }.checked()
    }

    fn checked(self) -> Result<Self, PackError> {
        match required().find(|name| !self.members.contains_key(name)) {
            Some(name) => Err(PackError::Missing(name)),
            None => Ok(self),
        }
    }

    pub fn firmware_version(&self) -> &str {
        &self.firmware_version
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.members.get(name).map(Vec::as_slice)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.members.iter().map(|(name, data)| (name.as_str(), data.as_slice()))
    }

    /// Serialises the pack.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut body = Vec::new();
        let mut put = |bytes: &[u8]| {
            body.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            body.extend_from_slice(bytes);
        };
        put(self.firmware_version.as_bytes());
        for (name, data) in &self.members {
            put(name.as_bytes());
            put(data);
        }
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&crc32(&body).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&miniz_oxide::deflate::compress_to_vec_zlib(&body, 9));
        out
    }

    /// Reads a pack written by [`Assets::to_bytes`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, PackError> {
        let header = bytes.get(..HEADER).filter(|h| h.starts_with(MAGIC)).ok_or(PackError::NotAPack)?;
        let word = |at: usize| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
        let (crc, length) = (word(MAGIC.len()), word(MAGIC.len() + 4) as usize);
        if length > MAX_BODY {
            return Err(PackError::Damaged);
        }
        let body = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&bytes[HEADER..], length)
            .map_err(|_| PackError::Damaged)?;
        if body.len() != length || crc32(&body) != crc {
            return Err(PackError::Damaged);
        }

        let mut rest = body.as_slice();
        let mut take = || -> Option<&[u8]> {
            let (length, tail) = rest.split_first_chunk::<4>()?;
            let (data, tail) = tail.split_at_checked(u32::from_le_bytes(*length) as usize)?;
            rest = tail;
            Some(data)
        };
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).map_err(|_| PackError::Damaged);
        let firmware_version = text(take().ok_or(PackError::Damaged)?)?;
        let mut members = BTreeMap::new();
        while let Some(name) = take() {
            members.insert(text(name)?, take().ok_or(PackError::Damaged)?.to_vec());
        }
        if !rest.is_empty() {
            return Err(PackError::Damaged);
        }
        Self { firmware_version, members }.checked()
    }
}

/// The checksum of zip and PNG files.
pub fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut crc = i as u32;
            let mut bit = 0;
            while bit < 8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
                bit += 1;
            }
            table[i] = crc;
            i += 1;
        }
        table
    };
    !data.iter().fold(!0u32, |crc, byte| (crc >> 8) ^ TABLE[usize::from(crc as u8 ^ byte)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Assets {
        let mut members: BTreeMap<String, Vec<u8>> =
            required().enumerate().map(|(i, name)| (name, vec![i as u8; i * 7])).collect();
        members.insert("extra".to_owned(), (0..=255).collect());
        Assets { firmware_version: "4.93".to_owned(), members }
    }

    #[test]
    fn crc_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn packs_round_trip() {
        assert_eq!(Assets::from_bytes(&sample().to_bytes()), Ok(sample()));
    }

    #[test]
    fn damage_is_always_detected() {
        let good = sample().to_bytes();
        for length in 0..good.len() {
            assert!(Assets::from_bytes(&good[..length]).is_err(), "truncated to {length}");
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x10;
            // Some bits of a zlib stream carry no information; what is read must still be right.
            if let Ok(read) = Assets::from_bytes(&bad) {
                assert_eq!(read, sample(), "byte {at}");
            }
        }
    }

    #[test]
    fn a_missing_member_is_named() {
        let mut assets = sample();
        assets.members.remove("HDR.mnu");
        assert_eq!(Assets::from_bytes(&assets.to_bytes()), Err(PackError::Missing("HDR.mnu".to_owned())));
    }
}
