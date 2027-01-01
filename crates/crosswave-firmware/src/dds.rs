//! Uncompressed 32-bit DDS textures with mip levels, the format of the monthly backgrounds.

use std::fmt;

use crate::bytes::{array, le32};

const HEADER: usize = 128;
const MAX_SIDE: u32 = 16_384;
const FOURCC: u32 = 0x4;
const RGB: u32 = 0x40;

/// Why a texture could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DdsError {
    /// The data is not a DDS file.
    NotDds,
    /// The texture uses a feature this reader does not support.
    Unsupported(&'static str),
    /// The data ends before the last mip level.
    Truncated,
}

impl fmt::Display for DdsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotDds => f.write_str("not a DDS texture"),
            Self::Unsupported(what) => write!(f, "unsupported DDS texture ({what})"),
            Self::Truncated => f.write_str("the DDS texture is incomplete"),
        }
    }
}

impl std::error::Error for DdsError {}

/// Order of the four bytes of a pixel in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelOrder {
    /// Blue first, as in `DXGI_FORMAT_B8G8R8A8_UNORM`.
    Bgra,
    /// Red first, as in `DXGI_FORMAT_R8G8B8A8_UNORM`.
    Rgba,
}

/// One mip level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mip<'a> {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Pixels in rows of exactly `width * 4` bytes, in file order.
    pub data: &'a [u8],
}

/// A parsed texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dds<'a> {
    /// Byte order of every level.
    pub order: PixelOrder,
    /// Levels from largest to smallest. There is always at least one.
    pub mips: Vec<Mip<'a>>,
}

impl<'a> Dds<'a> {
    /// Parses a texture.
    ///
    /// Rows are tightly packed. The pitch field is ignored because writers disagree about it: the
    /// firmware's own files store a row pitch in some and a total size in others.
    pub fn parse(data: &'a [u8]) -> Result<Self, DdsError> {
        let word = |at| le32(data, at).ok_or(DdsError::NotDds);
        if array(data, 0) != Some(*b"DDS ") || word(4)? != 124 || word(76)? != 32 {
            return Err(DdsError::NotDds);
        }
        if data.len() < HEADER {
            return Err(DdsError::Truncated);
        }
        let (mut height, mut width) = (word(12)?, word(16)?);
        let levels = word(28)?.max(1);
        let format = word(80)?;
        if format & FOURCC != 0 || format & RGB == 0 || word(88)? != 32 {
            return Err(DdsError::Unsupported("pixel format"));
        }
        let order = match (word(92)?, word(96)?, word(100)?, word(104)?) {
            (0x00ff_0000, 0xff00, 0xff, 0xff00_0000) => PixelOrder::Bgra,
            (0xff, 0xff00, 0x00ff_0000, 0xff00_0000) => PixelOrder::Rgba,
            _ => return Err(DdsError::Unsupported("channel masks")),
        };
        if word(112)? != 0 {
            return Err(DdsError::Unsupported("cube or volume texture"));
        }
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return Err(DdsError::Unsupported("dimensions"));
        }
        if levels > width.max(height).ilog2() + 1 {
            return Err(DdsError::Unsupported("mip count"));
        }

        let mut rest = &data[HEADER..];
        let mut mips = Vec::with_capacity(levels as usize);
        for _ in 0..levels {
            let size = u64::from(width) * u64::from(height) * 4;
            let (level, tail) =
                usize::try_from(size).ok().and_then(|size| rest.split_at_checked(size)).ok_or(DdsError::Truncated)?;
            mips.push(Mip { width, height, data: level });
            rest = tail;
            width = (width / 2).max(1);
            height = (height / 2).max(1);
        }
        Ok(Self { order, mips })
    }

    /// Copies one level as RGBA bytes.
    pub fn to_rgba(&self, level: usize) -> Option<Vec<u8>> {
        let mut pixels = self.mips.get(level)?.data.to_vec();
        if self.order == PixelOrder::Bgra {
            pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
        }
        Some(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(width: u32, height: u32, levels: u32, masks: [u32; 4]) -> Vec<u8> {
        let mut file = vec![0; HEADER];
        file[..4].copy_from_slice(b"DDS ");
        let mut set = |at: usize, v: u32| file[at..at + 4].copy_from_slice(&v.to_le_bytes());
        set(4, 124);
        set(12, height);
        set(16, width);
        set(20, 0xdead); // Deliberately wrong pitch.
        set(28, levels);
        set(76, 32);
        set(80, 0x41);
        set(88, 32);
        for (i, mask) in masks.into_iter().enumerate() {
            set(92 + 4 * i, mask);
        }
        for level in 0..levels {
            let pixels = (width >> level).max(1) * (height >> level).max(1);
            for p in 0..pixels {
                file.extend([level as u8, p as u8, 0x33, 0x44]);
            }
        }
        file
    }

    const BGRA: [u32; 4] = [0xff0000, 0xff00, 0xff, 0xff000000];

    #[test]
    fn reads_levels_and_order() {
        let file = sample(8, 2, 4, BGRA);
        let dds = Dds::parse(&file).unwrap();
        let sizes: Vec<_> = dds.mips.iter().map(|m| (m.width, m.height)).collect();
        assert_eq!(sizes, [(8, 2), (4, 1), (2, 1), (1, 1)]);
        assert_eq!(dds.mips[1].data[..8], [1, 0, 0x33, 0x44, 1, 1, 0x33, 0x44]);
        assert_eq!(dds.to_rgba(1).unwrap()[4..8], [0x33, 1, 1, 0x44]);
        assert_eq!(dds.to_rgba(4), None);

        let rgba = sample(1, 1, 0, [0xff, 0xff00, 0xff0000, 0xff000000]);
        assert_eq!(Dds::parse(&rgba), Err(DdsError::Truncated));
        let rgba = sample(1, 1, 1, [0xff, 0xff00, 0xff0000, 0xff000000]);
        assert_eq!(Dds::parse(&rgba).unwrap().order, PixelOrder::Rgba);
    }

    #[test]
    fn rejects_what_it_cannot_read() {
        let good = sample(8, 2, 4, BGRA);
        for len in 0..good.len() {
            assert!(Dds::parse(&good[..len]).is_err(), "{len}");
        }
        let with = |at: usize, v: u32| {
            let mut bad = good.clone();
            bad[at..at + 4].copy_from_slice(&v.to_le_bytes());
            Dds::parse(&bad).map(|_| ())
        };
        assert_eq!(with(80, FOURCC), Err(DdsError::Unsupported("pixel format")));
        assert_eq!(with(92, 1), Err(DdsError::Unsupported("channel masks")));
        assert_eq!(with(28, 5), Err(DdsError::Unsupported("mip count")));
        assert_eq!(with(16, 0), Err(DdsError::Unsupported("dimensions")));
        assert_eq!(with(16, u32::MAX), Err(DdsError::Unsupported("dimensions")));
        assert_eq!(with(12, MAX_SIDE), Err(DdsError::Truncated));
    }
}
