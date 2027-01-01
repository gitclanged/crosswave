//! Pictures from the firmware, and the small tables that the console computes when it starts.

use crosswave_assets::Assets;
use crosswave_firmware::{dds::Dds, tga::Tga};

use crate::Error;
use crate::pass::{Filter, Format, Size, Source, Texture, Wrap};

pub(crate) const MONTHS: usize = 12;

fn member<'a>(assets: &'a Assets, name: &str) -> Result<&'a [u8], Error> {
    assets.get(name).ok_or_else(|| Error::Missing(name.to_owned()))
}

/// The background of one month, by day or by night.
pub(crate) fn month(assets: &Assets, month: usize, night: bool) -> Result<Texture, Error> {
    let name = crosswave_assets::month_picture(month as u32 + 1, night);
    let damaged = || Error::Damaged(name.clone());
    let dds = Dds::parse(member(assets, &name)?).map_err(|_| damaged())?;
    let first = dds.mips.first().ok_or_else(damaged)?;
    let levels = (0..dds.mips.len()).map(|i| dds.to_rgba(i)).collect::<Option<_>>().ok_or_else(damaged)?;
    Ok(Texture {
        name: "month",
        size: Size::Fixed(first.width, first.height),
        format: Format::Rgba8,
        filter: Filter::Mipmaps,
        wrap: Wrap::Clamp,
        source: Source::Fixed(levels),
    })
}

pub(crate) fn tga(assets: &Assets, file: &str, name: &'static str, wrap: Wrap) -> Result<Texture, Error> {
    let tga = Tga::parse(member(assets, file)?).map_err(|_| Error::Damaged(file.to_owned()))?;
    Ok(Texture {
        name,
        size: Size::Fixed(tga.width, tga.height),
        format: Format::Rgba8,
        filter: Filter::Linear,
        wrap,
        source: Source::Fixed(vec![tga.pixels]),
    })
}

/// `_Stripes`: how the ribbon's light falls off across a fold.
pub(crate) fn stripes() -> Texture {
    let data = (0..4)
        .flat_map(|row| (0..16).map(move |column| (row as f32 / 3.0, column as f32 / 15.0 - 0.5)))
        .flat_map(|(y, d)| {
            let value = (0.5 * y + 0.5) * (1.01 - 4.0 * d * d).powf(20.0 * y.powi(3));
            [(255.0 * value.min(1.0)) as u8; 4]
        })
        .collect();
    fixed("stripes", (16, 4), Format::Rgba8, data)
}

/// `_Encode`: splits a brightness into two bytes, so that light can add up in an 8-bit texture.
///
/// The brightness runs from 0 to 1, and everything above 0.5 counts as 0.5. We round where the console truncates, which
/// avoids steps of half a shade.
pub(crate) fn encode() -> Texture {
    let data = (0..ENCODE_STEPS)
        .flat_map(|i| {
            let value = i as f32 / (ENCODE_STEPS - 1) as f32 * 128.0;
            let (fine, coarse) = (value.fract() / 4.0, value.floor() / 64.0);
            [fine, coarse].map(|part| (255.0 * part).round().min(255.0) as u8)
        })
        .collect();
    fixed("encode", (ENCODE_STEPS, 1), Format::Rg8, data)
}

const ENCODE_STEPS: u32 = 4096;

fn fixed(name: &'static str, (width, height): (u32, u32), format: Format, data: Vec<u8>) -> Texture {
    Texture {
        name,
        size: Size::Fixed(width, height),
        format,
        filter: Filter::Linear,
        wrap: Wrap::Clamp,
        source: Source::Fixed(vec![data]),
    }
}

/// A texture that gets new contents for each image.
pub(crate) fn uploaded(name: &'static str, width: u32, height: u32) -> Texture {
    Texture {
        name,
        size: Size::Fixed(width, height),
        format: Format::Rgba32F,
        filter: Filter::Nearest,
        wrap: Wrap::Clamp,
        source: Source::Uploaded,
    }
}

/// A texture that passes draw into.
pub(crate) fn drawn(name: &'static str, size: Size, format: Format) -> Texture {
    Texture { name, size, format, filter: Filter::Linear, wrap: Wrap::Clamp, source: Source::Drawn }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(texture: Texture) -> Vec<u8> {
        match texture.source {
            Source::Fixed(mut levels) => levels.remove(0),
            _ => panic!("not fixed"),
        }
    }

    #[test]
    fn encoded_brightness_decodes_to_itself() {
        // The same sum as in `glue/tone.glsl`.
        for (i, pair) in bytes(encode()).as_chunks::<2>().0.iter().enumerate().take(2048) {
            let value = f32::from(pair[0]) / 255.0 / 32.0 + f32::from(pair[1]) / 255.0 * 0.5;
            assert!((value - i as f32 / 4095.0).abs() < 1.1e-3, "{i}: {value}");
        }
    }

    #[test]
    fn stripes_are_even_at_the_bottom_and_narrow_at_the_top() {
        let data = bytes(stripes());
        let at = |column: usize, row: usize| data[(row * 16 + column) * 4];
        assert!((0..16).all(|column| at(column, 0) == 127));
        assert_eq!(at(0, 3), at(15, 3));
        assert!(at(0, 3) < 2 && at(7, 3) > 200);
    }
}
