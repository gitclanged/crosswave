//! Writes the app's icon as a BMP file. `apps/ios/build.sh` turns it into the PNG file that Xcode wants.
#[path = "../../crosswave-export/src/icon.rs"]
mod icon;

/// The only size that Xcode asks for.
const SIDE: u32 = 1024;

fn main() -> std::io::Result<()> {
    let path = std::env::args_os().nth(1).expect("Name the file to write");
    let length = SIDE * SIDE * 4;
    let mut out = b"BM".to_vec();
    out.extend(
        [54 + length, 0, 54, 40, SIDE, SIDE, 1 | 32 << 16, 0, length, 0, 0, 0, 0].map(u32::to_le_bytes).concat(),
    );
    // BMP files begin with the bottom row. iOS rounds the corners itself, so the icon has to fill its square.
    for y in (0..SIDE).rev() {
        out.extend((0..SIDE).flat_map(|x| (icon::pixel(x, y, SIDE) | 0xff00_0000).to_le_bytes()));
    }
    std::fs::write(path, out)
}
