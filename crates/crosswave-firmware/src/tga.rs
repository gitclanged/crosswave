//! True-colour TGA images, plain or run-length encoded.

use std::fmt;

use crate::bytes::{le16, le32};

const HEADER: usize = 18;
const FOOTER: usize = 26;
const FOOTER_SIGNATURE: &[u8; 18] = b"TRUEVISION-XFILE.\0";
/// Far above the real sizes. Repeated pixels take almost no space in the file, so this limits the memory.
const MAX_SIDE: u16 = 4096;
const PLAIN: u8 = 2;
const RUN_LENGTH: u8 = 10;
const MAX_RUN: usize = 128;

/// Why an image could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TgaError {
    /// The image uses a feature this reader does not support, or is not a TGA file.
    Unsupported(&'static str),
    /// The data ends before the last pixel.
    Truncated,
}

impl fmt::Display for TgaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(what) => write!(f, "unsupported TGA image ({what})"),
            Self::Truncated => f.write_str("the TGA image is incomplete"),
        }
    }
}

impl std::error::Error for TgaError {}

/// A decoded image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tga {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Whether the first stored row is the top of the picture. Every file in the firmware's
    /// archive says it is the bottom.
    pub top_down: bool,
    /// Whether the file had an alpha channel. Without one, alpha is 255.
    pub has_alpha: bool,
    /// RGBA bytes in the order the file stores its rows.
    pub pixels: Vec<u8>,
}

impl Tga {
    /// Decodes an image.
    pub fn parse(data: &[u8]) -> Result<Self, TgaError> {
        let header = data.get(..HEADER).ok_or(TgaError::Truncated)?;
        let kind = header[2];
        if kind != PLAIN && kind != RUN_LENGTH {
            return Err(TgaError::Unsupported("image type"));
        }
        let size = |at| {
            le16(header, at).filter(|side| (1..=MAX_SIDE).contains(side)).ok_or(TgaError::Unsupported("dimensions"))
        };
        let (width, height) = (size(12)?, size(14)?);
        let depth = match header[16] {
            24 => 3,
            32 => 4,
            _ => return Err(TgaError::Unsupported("pixel depth")),
        };
        let descriptor = header[17];
        if descriptor & 0xd0 != 0 {
            return Err(TgaError::Unsupported("pixel order"));
        }

        // An unused palette may still be present and has to be stepped over.
        let palette = match header[1] {
            0 => 0,
            _ => {
                let entries = usize::from(le16(header, 5).ok_or(TgaError::Truncated)?);
                entries * usize::from(header[7]).div_ceil(8)
            }
        };
        let start = HEADER + usize::from(header[0]) + palette;
        let source = data.get(start..content_end(data)).ok_or(TgaError::Truncated)?;

        let count = usize::from(width) * usize::from(height);
        // Checked before allocating the output.
        let most =
            if kind == PLAIN { source.len() / depth } else { (source.len() / (1 + depth)).saturating_mul(MAX_RUN) };
        if count > most {
            return Err(TgaError::Truncated);
        }
        let mut pixels = Vec::with_capacity(count * 4);
        if kind == PLAIN {
            push_pixels(&mut pixels, &source[..count * depth], depth);
        } else {
            unpack_runs(&mut pixels, source, depth, count)?;
        }
        Ok(Self {
            width: width.into(),
            height: height.into(),
            top_down: descriptor & 0x20 != 0,
            has_alpha: depth == 4,
            pixels,
        })
    }
}

/// End of the pixel data: where the optional version 2 footer, or an area it points to, begins.
fn content_end(data: &[u8]) -> usize {
    let Some(footer) = data.len().checked_sub(FOOTER) else {
        return data.len();
    };
    if &data[footer + 8..] != FOOTER_SIGNATURE {
        return data.len();
    }
    [footer, footer + 4]
        .into_iter()
        .filter_map(|at| le32(data, at))
        .map(|offset| offset as usize)
        .filter(|&offset| offset != 0)
        .fold(footer, usize::min)
}

fn push_pixels(out: &mut Vec<u8>, source: &[u8], depth: usize) {
    for p in source.chunks_exact(depth) {
        out.extend([p[2], p[1], p[0], p.get(3).copied().unwrap_or(255)]);
    }
}

fn unpack_runs(out: &mut Vec<u8>, mut source: &[u8], depth: usize, count: usize) -> Result<(), TgaError> {
    let mut left = count;
    while left > 0 {
        let (&packet, rest) = source.split_first().ok_or(TgaError::Truncated)?;
        // Some writers let the last packet run past the image.
        let run = (usize::from(packet & 0x7f) + 1).min(left);
        let repeated = packet & 0x80 != 0;
        let stored = if repeated { depth } else { run * depth };
        let (pixels, rest) = rest.split_at_checked(stored).ok_or(TgaError::Truncated)?;
        for _ in 0..if repeated { run } else { 1 } {
            push_pixels(out, pixels, depth);
        }
        source = rest;
        left -= run;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(kind: u8, width: u16, height: u16, depth: u8, descriptor: u8) -> Vec<u8> {
        let mut h = vec![0; HEADER];
        h[2] = kind;
        h[12..14].copy_from_slice(&width.to_le_bytes());
        h[14..16].copy_from_slice(&height.to_le_bytes());
        h[16] = depth;
        h[17] = descriptor;
        h
    }

    fn footer(extension: u32) -> Vec<u8> {
        let mut f = extension.to_le_bytes().to_vec();
        f.extend([0; 4]);
        f.extend(FOOTER_SIGNATURE);
        f
    }

    #[test]
    fn reads_plain_images() {
        let mut file = header(PLAIN, 2, 1, 24, 0);
        file[0] = 1; // One byte of image id.
        file.extend([0xee, 1, 2, 3, 4, 5, 6]);
        let image = Tga::parse(&file).unwrap();
        assert_eq!(image.pixels, [3, 2, 1, 255, 6, 5, 4, 255]);
        assert!(!image.top_down && !image.has_alpha);

        let mut file = header(PLAIN, 1, 1, 32, 0x28);
        file[1] = 1; // An unused palette of two 16-bit entries.
        file[5] = 2;
        file[7] = 16;
        file.extend([9, 9, 9, 9, 1, 2, 3, 4]);
        let image = Tga::parse(&file).unwrap();
        assert_eq!(image.pixels, [3, 2, 1, 4]);
        assert!(image.top_down && image.has_alpha);
    }

    #[test]
    fn reads_runs_across_rows() {
        let mut file = header(RUN_LENGTH, 3, 2, 24, 0);
        file.extend([0x83, 1, 2, 3]); // Four repeats.
        file.extend([0x05, 4, 5, 6, 7, 8, 9]); // Six literals, of which two fit.
        assert_eq!(Tga::parse(&file), Ok(run_result()));
        file.extend(footer(0));
        assert_eq!(Tga::parse(&file), Ok(run_result()));
    }

    fn run_result() -> Tga {
        let mut pixels = [3, 2, 1, 255].repeat(4);
        pixels.extend([6, 5, 4, 255, 9, 8, 7, 255]);
        Tga { width: 3, height: 2, top_down: false, has_alpha: false, pixels }
    }

    #[test]
    fn does_not_read_metadata_as_pixels() {
        let mut file = header(PLAIN, 4, 1, 32, 8);
        file.extend([7; 12]); // One pixel short.
        file.extend(footer(0));
        assert_eq!(Tga::parse(&file), Err(TgaError::Truncated));

        let mut file = header(PLAIN, 1, 1, 24, 0);
        file.extend([1, 2, 3]);
        file.extend([0xaa; 40]);
        file.extend(footer(21));
        assert_eq!(Tga::parse(&file).unwrap().pixels, [3, 2, 1, 255]);
        let end = file.len() - FOOTER;
        file[end] = 20; // The extension area now overlaps the pixel.
        assert_eq!(Tga::parse(&file), Err(TgaError::Truncated));
    }

    #[test]
    fn rejects_what_it_cannot_read() {
        for (at, value) in [(2, 1), (2, 0), (16, 16), (17, 0x10), (12, 0), (13, 0xff)] {
            let mut file = header(PLAIN, 1, 1, 24, 0);
            file.extend([1, 2, 3]);
            file[at] = value;
            let error = Tga::parse(&file).unwrap_err();
            assert!(matches!(error, TgaError::Unsupported(_)), "{at}");
        }
        let huge = header(RUN_LENGTH, MAX_SIDE, MAX_SIDE, 32, 0);
        assert_eq!(Tga::parse(&huge), Err(TgaError::Truncated));
    }
}
