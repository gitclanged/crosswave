//! The picture in Wallpaper Engine's library: our icon on a gradient. A picture of the wave would show Sony's design.

use crate::icon;

const SIDE: u32 = 384;
const ICON: u32 = 216;
const TOP: [f32; 3] = [20., 74., 128.];
const BOTTOM: [f32; 3] = [6., 16., 38.];

/// Draws the picture and returns it as a PNG file.
pub fn png() -> Vec<u8> {
    let inside = (SIDE - ICON) / 2..(SIDE + ICON) / 2;
    let mut rows = Vec::with_capacity((SIDE * (SIDE * 3 + 1)) as usize);
    for y in 0..SIDE {
        // Each row starts with the number of its filter, which is none.
        rows.push(0);
        for x in 0..SIDE {
            let share = (y as f32 + 0.2 * x as f32) / (1.2 * SIDE as f32);
            let icon = if inside.contains(&x) && inside.contains(&y) {
                icon::pixel(x - inside.start, y - inside.start, ICON)
            } else {
                0
            };
            let alpha = (icon >> 24) as f32 / 255.;
            rows.extend::<[u8; 3]>(std::array::from_fn(|i| {
                let below = TOP[i] + (BOTTOM[i] - TOP[i]) * share;
                (below + ((icon >> (16 - 8 * i) & 0xff) as f32 - below) * alpha) as u8
            }));
        }
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend([name, data].concat());
        let check = crosswave_assets::crc32(&out[start..]);
        out.extend(check.to_be_bytes());
    };
    let side = SIDE.to_be_bytes();
    // Eight bits for each of red, green and blue.
    chunk(b"IHDR", &[&side[..], &side, &[8, 2, 0, 0, 0]].concat());
    chunk(b"IDAT", &zlib(&rows));
    chunk(b"IEND", &[]);
    out
}

/// Wraps data for a PNG file without compressing it. A compressor would make the programs larger than it makes the file
/// smaller.
fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 1];
    let blocks = data.chunks(0xffff);
    let last = blocks.len() - 1;
    for (i, block) in blocks.enumerate() {
        let length = block.len() as u16;
        out.push((i == last).into());
        out.extend([length.to_le_bytes(), (!length).to_le_bytes()].concat());
        out.extend(block);
    }
    let (a, b) = data.iter().fold((1, 0), |(a, b), byte| {
        let a = (a + u32::from(*byte)) % 65521;
        (a, (a + b) % 65521)
    });
    out.extend((b << 16 | a).to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_is_a_png_file() {
        let png = png();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\x80\0\0\x01\x80\x08\x02"));
        // The checksum of an empty end chunk is known.
        assert!(png.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82"));
        let length = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        let rows = miniz_oxide::inflate::decompress_to_vec_zlib(&png[41..41 + length]).unwrap();
        assert_eq!(rows.len(), (SIDE * (SIDE * 3 + 1)) as usize);
    }
}
