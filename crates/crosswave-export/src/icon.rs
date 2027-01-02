//! The programs' icon, which is also on the wallpaper's preview. The build scripts of the programs use this file too.

/// A pixel of the icon at the size `n`, as 0xAARRGGBB.
pub fn pixel(x: u32, y: u32, n: u32) -> u32 {
    let coord = |i: u32| (i as f32 + 0.5) / n as f32;
    let (u, v) = (coord(x), coord(y));
    let edge = |t: f32| ((t - 0.5).abs() - 0.28).max(0.);
    let alpha = ((0.20 - edge(u).hypot(edge(v))) * n as f32 + 0.5).clamp(0., 1.);
    wave(u, v, 0.06) | ((alpha * 255.) as u32) << 24
}

/// Two ribbons over a blue sea. Returns 0xRRGGBB.
fn wave(x: f32, y: f32, stroke: f32) -> u32 {
    let a = 0.53 + 0.19 * (x * 6.1 - 0.6).sin();
    let b = 0.50 + 0.14 * (x * 7.4 + 0.6).sin();
    let line = |center: f32| (1. - (y - center).abs() / stroke).max(0.);
    let ribbon = if (y - a) * (y - b) < 0. { 0.18 } else { 0. };
    let light = (0.83 * line(a) + 0.56 * line(b) + ribbon + 0.2 * (1. - (y - a).abs() * 3.).max(0.)).min(1.);
    let mix = |start: f32, end: f32| {
        let base = start + (end - start) * (x * 0.85 + (1. - y) * 0.15);
        (base + (255. - base) * light) as u32
    };
    (mix(15., 3.) << 16) | (mix(64., 166.) << 8) | mix(152., 159.)
}
