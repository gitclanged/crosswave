//! Reference model of the menu background's composite, tone curve, glare and dither, in plain CPU code.
//!
//! Compare a renderer against it, or reproduce the error table in docs/reverse-engineering/frame-pipeline.md:
//!
//!     rustc -O --edition 2024 -o refframe refframe.rs
//!     refframe report LINES_DIR                      error table of the cheaper pipelines
//!     refframe image LINES_DIR 1280 720 day out.ppm  one frame of the synthetic test picture as the console draws it
//!     refframe eval                                  single values for verify.py, which runs the real microcode
//!
//! LINES_DIR is an unpacked lines.qrc from your own firmware file. Only the tone and glare settings of the presets are
//! read from it. The test picture is synthetic.

use std::f32::consts::{PI, TAU};
use std::io::{BufRead, Write};
use std::path::Path;

/// Glare pyramid of the console: fixed size over the whole picture, whatever the output resolution.
const GLARE_W: usize = 128;
const GLARE_H: usize = 64;
const LEVELS: usize = 6;

// ------------------------------------------------------------------------------------------------ settings

#[derive(Clone, Copy)]
struct Hdr {
    exposure: f32,
    white: f32,
    level: f32,
    thresh: f32,
    sigma: [f32; 3],
    sum_pow: f32,
}

impl Hdr {
    const ZERO: Hdr = Hdr { exposure: 0.0, white: 0.0, level: 0.0, thresh: 0.0, sigma: [0.0; 3], sum_pow: 0.0 };

    /// The settings of a preset: the general file first, then the one in the preset's folder, which replaces the keys
    /// it contains.
    fn load(lines: &str, preset: &str) -> Hdr {
        let files = [Path::new(lines).join("HDR.mnu"), Path::new(lines).join("override").join(preset).join("HDR.mnu")];
        let text =
            files.map(|f| std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()))).join("\n");
        let value = |key: &str| -> f32 {
            let found =
                text.lines().rev().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix(":float:")?.parse().ok());
            found.unwrap_or_else(|| panic!("no {key} in the settings of {preset}"))
        };
        Hdr {
            exposure: value("EXPOSURE"),
            white: value("WHITE LEVEL"),
            level: value("GLARE LEVEL"),
            thresh: value("GLARE THRESH"),
            sigma: ["GAUSSIAN RAD R", "GAUSSIAN RAD G", "GAUSSIAN RAD B"].map(value),
            sum_pow: value("GLARE SUM POW"),
        }
    }
}

// ------------------------------------------------------------------------------------------------ tone curve

/// Extended Reinhard curve on a linear input.
fn curve(v: f32, s: &Hdr) -> f32 {
    let x = v * s.exposure;
    x * (1.0 + x / (s.white * s.white)) / (1.0 + x)
}

/// Strength of the glare source that the composite writes into alpha. Negative below the threshold.
/// The plug-in divides t by t clamped to 1, which makes entry 0 of its table a NaN. This is the limit instead.
fn bright(t: f32, s: &Hdr) -> f32 {
    t.max(1.0) * (t - s.thresh) / 8.0
}

/// The tables have 127 entries over 0..16 but are read with texel coordinates at 1/8 per texel. Entry i therefore
/// sits at (i + 0.5) / 8: the picture is offset by 1/16 and stretched by 128/127.
fn table_position(v: f32) -> (usize, f32) {
    let u = (v * 8.0 - 0.5).clamp(0.0, 126.0);
    let i = (u as usize).min(125);
    (i, u - i as f32)
}

fn entry(i: usize, s: &Hdr) -> f32 {
    curve(i as f32 / 127.0 * 16.0, s)
}

/// The plug-in drops the low mantissa bits instead of rounding when it fills the tables.
fn truncate_half(x: f32) -> f32 {
    if x.abs() < 6.1e-5 { 0.0 } else { f32::from_bits(x.to_bits() & !0x1fff) }
}

fn tone(v: f32, s: &Hdr) -> f32 {
    let (i, t) = table_position(v);
    truncate_half(entry(i, s)) * (1.0 - t) + truncate_half(entry(i + 1, s)) * t
}

/// The strength table is two-dimensional: blue against the larger of red and green. Its texels hold the value for
/// the larger index, so the filter reads too much where both fall between the same two entries, as greys do.
fn glare_alpha(c: [f32; 3], s: &Hdr) -> f32 {
    let ((i, fu), (j, fv)) = (table_position(c[2]), table_position(c[0].max(c[1])));
    let at = |a: usize, b: usize| truncate_half(bright(entry(a.max(b), s), s));
    (at(i, j) * (1.0 - fu) + at(i + 1, j) * fu) * (1.0 - fv) + (at(i, j + 1) * (1.0 - fu) + at(i + 1, j + 1) * fu) * fv
}

/// What a shader would use instead of `tone` and `glare_alpha`.
fn tone_closed(v: f32, s: &Hdr) -> f32 {
    curve(((v - 1.0 / 16.0) * (128.0 / 127.0)).max(0.0), s)
}

fn glare_alpha_closed(c: [f32; 3], s: &Hdr) -> f32 {
    let m = c[0].max(c[1]).max(c[2]);
    let plain = bright(tone_closed(m, s), s);
    let ((i, fu), (j, fv)) = (table_position(c[2]), table_position(c[0].max(c[1])));
    if i != j {
        return plain;
    }
    let step = bright(entry(i + 1, s), s) - bright(entry(i, s), s);
    plain + step * fu.min(fv) * (1.0 - fu.max(fv))
}

/// The obvious version, without the filter's excess on greys.
fn glare_alpha_plain(c: [f32; 3], s: &Hdr) -> f32 {
    bright(tone_closed(c[0].max(c[1]).max(c[2]), s), s)
}

// ------------------------------------------------------------------------------------------------ images

#[derive(Clone)]
struct Image {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Image {
    fn new(w: usize, h: usize) -> Self {
        Image { w, h, px: vec![[0.0; 4]; w * h] }
    }

    fn from_fn(w: usize, h: usize, mut f: impl FnMut(usize, usize) -> [f32; 4]) -> Self {
        let mut im = Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                im.px[y * w + x] = f(x, y);
            }
        }
        im
    }

    /// Bilinear sample at normalised coordinates. `border` selects GL_CLAMP with a black border: the coordinate
    /// stops at the edge, where half of the filter already sees the border. Otherwise the edge texel repeats.
    fn sample(&self, s: f32, t: f32, border: bool) -> [f32; 4] {
        let u = s.clamp(0.0, 1.0) * self.w as f32 - 0.5;
        let v = t.clamp(0.0, 1.0) * self.h as f32 - 0.5;
        let (iu, iv) = (u.floor(), v.floor());
        let (fu, fv) = (u - iu, v - iv);
        let fetch = |x: i32, y: i32| -> [f32; 4] {
            let inside = x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32;
            if border && !inside {
                return [0.0; 4];
            }
            let x = x.clamp(0, self.w as i32 - 1) as usize;
            let y = y.clamp(0, self.h as i32 - 1) as usize;
            self.px[y * self.w + x]
        };
        let (x, y) = (iu as i32, iv as i32);
        let (a, b, c, d) = (fetch(x, y), fetch(x + 1, y), fetch(x, y + 1), fetch(x + 1, y + 1));
        std::array::from_fn(|k| (a[k] * (1.0 - fu) + b[k] * fu) * (1.0 - fv) + (c[k] * (1.0 - fu) + d[k] * fu) * fv)
    }

    /// Exact area average, used where the console uses 16x anisotropic filtering as a box filter.
    fn shrink(&self, w: usize, h: usize) -> Image {
        self.shrink_rows(h).transpose().shrink_rows(w).transpose()
    }

    fn transpose(&self) -> Image {
        Image::from_fn(self.h, self.w, |x, y| self.px[x * self.w + y])
    }

    fn shrink_rows(&self, h: usize) -> Image {
        let mut out = Image::new(self.w, h);
        let step = self.h as f64 / h as f64;
        for y in 0..h {
            let (from, to) = (y as f64 * step, (y + 1) as f64 * step);
            for sy in from as usize..(to.ceil() as usize).min(self.h) {
                let part = ((to.min(sy as f64 + 1.0) - from.max(sy as f64)) / step) as f32;
                for x in 0..self.w {
                    let p = self.px[sy * self.w + x];
                    for k in 0..4 {
                        out.px[y * self.w + x][k] += p[k] * part;
                    }
                }
            }
        }
        out
    }
}

// ------------------------------------------------------------------------------------------------ test picture

/// Wave intensity at normalised picture coordinates: a soft sheet, folds and lines about 1.5 pixels thick at 1080
/// lines, reaching the saturation value of the wave target in a few places. `shift` moves it sideways.
fn wave_intensity(x: f32, y: f32, shift: f32) -> f32 {
    let x = x + shift;
    let centre = 0.52 + 0.13 * (TAU * 0.55 * x + 0.4).sin() + 0.04 * (TAU * 1.7 * x).sin();
    let half = 0.10 + 0.05 * (TAU * 0.8 * x + 2.0).sin();
    let d = (y - centre) / half;
    if d.abs() > 3.0 {
        return 0.0;
    }
    let sheet = 0.10 * (-d * d * 1.5).exp();
    let mut total = sheet * (1.0 + 0.5 * (9.0 * d + TAU * 1.3 * x).sin());
    for k in 0..28 {
        let f = k as f32;
        let phase = f * 0.37;
        let at = (TAU * (0.45 + 0.02 * f) * x + phase).sin() * 0.95;
        let width = (0.75 / 1080.0) * (1.0 + 0.6 * (f * 1.7).sin().abs()) / half;
        let r = (d - at) / width;
        if r.abs() < 4.0 {
            total += (0.10 + 0.25 * (TAU * 0.9 * x + f).sin().max(0.0)) * (-0.5 * r * r).exp();
        }
    }
    total.min(0.53125)
}

fn background(name: &str) -> Image {
    let (top, bottom) = match name {
        "day" => ([0.36, 0.46, 0.66], [0.52, 0.62, 0.70]),
        "grey" => ([0.58; 3], [0.70; 3]),
        _ => ([0.05, 0.07, 0.16], [0.2, 0.3, 0.5]),
    };
    Image::from_fn(64, 32, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / 64.0, (y as f32 + 0.5) / 32.0);
        let glow = 0.06 * (PI * u).sin();
        std::array::from_fn(|k| if k < 3 { top[k] * (1.0 - v) + bottom[k] * v + glow } else { 1.0 })
    })
}

// ------------------------------------------------------------------------------------------------ console frame

#[derive(Clone, Copy, PartialEq)]
enum WaveMode {
    /// Two samples per pixel and axis, resolved with the 3 x 3 tent: the console at 720 lines and below.
    Double,
    /// One sample per pixel, softened with the same tent: the console at 1080 lines.
    NativeTent,
    Native,
    /// Half the output size, bilinear.
    Half,
}

fn wave_image(w: usize, h: usize, shift: f32, mode: WaveMode) -> Vec<f32> {
    let render = |w: usize, h: usize| -> Vec<f32> {
        let mut v = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                v.push(wave_intensity((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32, shift));
            }
        }
        v
    };
    let tent = |src: &[f32], sw: usize, sh: usize, cx: usize, cy: usize| -> f32 {
        let mut sum = 0.0;
        for (j, wy) in [0.25, 0.5, 0.25].into_iter().enumerate() {
            for (i, wx) in [0.25, 0.5, 0.25].into_iter().enumerate() {
                let x = (cx + i).saturating_sub(1).min(sw - 1);
                let y = (cy + j).saturating_sub(1).min(sh - 1);
                sum += src[y * sw + x] * wx * wy;
            }
        }
        sum
    };
    let gather = |f: &dyn Fn(usize, usize) -> f32| (0..w * h).map(|i| f(i % w, i / w)).collect::<Vec<_>>();
    match mode {
        WaveMode::Native => render(w, h),
        WaveMode::NativeTent => {
            let s = render(w, h);
            gather(&|x, y| tent(&s, w, h, x, y))
        }
        WaveMode::Double => {
            let s = render(2 * w, 2 * h);
            gather(&|x, y| tent(&s, 2 * w, 2 * h, 2 * x + 1, 2 * y + 1))
        }
        WaveMode::Half => {
            let (sw, sh) = (w / 2, h / 2);
            let s = render(sw, sh);
            let im = Image { w: sw, h: sh, px: s.iter().map(|&v| [v, 0.0, 0.0, 0.0]).collect() };
            gather(&|x, y| im.sample((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32, false)[0])
        }
    }
}

#[derive(Clone, Copy)]
struct Tint {
    top: [f32; 3],
    bottom: [f32; 3],
    left: [f32; 3],
    right: [f32; 3],
}

/// Made up, like the rest of the test picture.
const TINT: Tint = Tint { top: [1.0; 3], bottom: [1.0; 3], left: [0.8; 3], right: [0.95; 3] };

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| a[k] * (1.0 - t) + b[k] * t)
}

/// Light before the tone curve, per channel.
fn light(d: f32, back: [f32; 4], x: f32, y: f32, tint: &Tint) -> [f32; 3] {
    let (h, v) = (mix(tint.left, tint.right, x), mix(tint.top, tint.bottom, y));
    std::array::from_fn(|k| d * h[k] + back[k] * v[k])
}

#[derive(Clone, Copy)]
struct Precision {
    /// 8-bit targets, and the 32 x 32 noise tile with values 0..7 in units of 1/8 of an output step.
    eight_bit: bool,
    closed_form: bool,
}

fn quantise(v: f32) -> f32 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5).floor() / 255.0
}

fn noise(x: usize, y: usize) -> f32 {
    let mut h = ((y & 31) * 32 + (x & 31)) as u32 ^ 0x9e37_79b9;
    h = (h ^ (h >> 16)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    ((h ^ (h >> 16)) & 7) as f32 / 8.0 / 255.0
}

fn composite(wave: &[f32], w: usize, h: usize, back: &Image, s: &Hdr, p: Precision) -> Image {
    Image::from_fn(w, h, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
        let c = light(wave[y * w + x], back.sample(u, v, false), u, v, &TINT);
        let n = if p.eight_bit { noise(x, y) } else { 0.0 };
        let (t, a): (fn(f32, &Hdr) -> f32, fn([f32; 3], &Hdr) -> f32) =
            if p.closed_form { (tone_closed, glare_alpha_closed) } else { (tone, glare_alpha) };
        // The noise tile is zero in alpha, so the glare strength is quantised without dither.
        let out = [t(c[0], s) + n, t(c[1], s) + n, t(c[2], s) + n, a(c, s)];
        out.map(|v| if p.eight_bit { quantise(v) } else { v.clamp(0.0, 1.0) })
    })
}

/// Colour times strength. The console filters both before it multiplies them.
fn glare_light(c: [f32; 4]) -> [f32; 4] {
    [8.0 * c[0] * c[3], 8.0 * c[1] * c[3], 8.0 * c[2] * c[3], 0.0]
}

fn glare_source(screen: &Image) -> Image {
    let mut g1 = screen.shrink(GLARE_W, screen.h / 2);
    g1.px.iter_mut().for_each(|p| *p = glare_light(*p));
    g1.shrink(GLARE_W, GLARE_H)
}

// ------------------------------------------------------------------------------------------------ glare pyramid

/// Half width of the blur for one channel. It is cut well before three standard deviations.
fn taps(sigma: f32) -> i32 {
    (((3.0 * sigma) as i32) - 1).clamp(0, 7)
}

fn kernel(sigma: f32) -> Vec<f32> {
    let n = taps(sigma);
    let raw: Vec<f32> = (-n..=n).map(|k| (-(k * k) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = raw.iter().sum();
    raw.iter().map(|v| v / sum).collect()
}

/// The plug-in multiplies by the glare level twice: when it prepares the weights and again when it sets them.
fn level_weight(i: usize, s: &Hdr) -> f32 {
    let sum: f32 = (0..LEVELS).map(|j| s.sum_pow.powi(j as i32)).sum();
    s.level * s.level * s.sum_pow.powi(i as i32) / sum
}

fn blur(src: &Image, sigma: &[f32; 3], dx: f32, dy: f32, border: bool) -> Image {
    let kernels = sigma.map(kernel);
    Image::from_fn(src.w, src.h, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / src.w as f32, (y as f32 + 0.5) / src.h as f32);
        let mut out = [0.0; 4];
        let reach = kernels.iter().map(|k| k.len() as i32 / 2).max().unwrap();
        for t in -reach..=reach {
            let p = src.sample(u + t as f32 * dx, v + t as f32 * dy, border);
            for k in 0..3 {
                let half = kernels[k].len() as i32 / 2;
                if t.abs() <= half {
                    out[k] += p[k] * kernels[k][(t + half) as usize];
                }
            }
        }
        out
    })
}

fn add_scaled(to: &mut Image, from: &Image, weight: f32, border: bool) {
    let (w, h) = (to.w, to.h);
    for y in 0..h {
        for x in 0..w {
            let p = from.sample((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32, border);
            for k in 0..3 {
                to.px[y * w + x][k] += p[k] * weight;
            }
        }
    }
}

fn pyramid(source: &Image, s: &Hdr, border: bool) -> Vec<Image> {
    let mut level = source.clone();
    let mut out = Vec::new();
    for i in 0..LEVELS {
        if i > 0 {
            level = level.shrink(level.w / 2, level.h / 2);
        }
        let horizontal = blur(&level, &s.sigma, 1.0 / level.w as f32, 0.0, border);
        out.push(blur(&horizontal, &s.sigma, 0.0, 1.0 / level.h as f32, border));
    }
    out
}

fn glare(source: &Image, s: &Hdr, border: bool) -> Image {
    let mut sum = Image::new(source.w, source.h);
    for (i, level) in pyramid(source, s, border).iter().enumerate().rev() {
        add_scaled(&mut sum, level, level_weight(i, s), border);
    }
    sum
}

/// Adds each level into the next larger one instead of adding all of them at full size.
fn glare_progressive(source: &Image, s: &Hdr, border: bool) -> Image {
    let levels = pyramid(source, s, border);
    let mut sum = Image::new(levels[LEVELS - 1].w, levels[LEVELS - 1].h);
    for i in (0..LEVELS).rev() {
        if i < LEVELS - 1 {
            let mut up = Image::new(levels[i].w, levels[i].h);
            add_scaled(&mut up, &sum, 1.0, false);
            sum = up;
        }
        add_scaled(&mut sum, &levels[i], level_weight(i, s), false);
    }
    sum
}

/// Final addition on the screen. The noise of the composite is taken out again where there is glare.
///
/// The console reads its display buffer without undoing that buffer's inverted rows, so the glare lands upside down.
fn add_glare(screen: &Image, glare: &Image, eight_bit: bool, border: bool) -> Image {
    Image::from_fn(screen.w, screen.h, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / screen.w as f32, (y as f32 + 0.5) / screen.h as f32);
        let (c, g) = (screen.px[y * screen.w + x], glare.sample(u, 1.0 - v, border));
        std::array::from_fn(|k| {
            if k == 3 {
                0.0
            } else if eight_bit {
                (c[k] + quantise(g[k] - noise(x, y))).min(1.0)
            } else {
                (c[k] + g[k]).min(1.0)
            }
        })
    })
}

/// The glare as a pipeline that keeps its rows in order would add it.
fn turned_over(glare: &Image) -> Image {
    Image { w: glare.w, h: glare.h, px: glare.px.chunks(glare.w).rev().flatten().copied().collect() }
}

fn console_frame(w: usize, h: usize, shift: f32, s: &Hdr, back: &Image, p: Precision, border: bool) -> (Image, Image) {
    let mode = if h > 720 { WaveMode::NativeTent } else { WaveMode::Double };
    let screen = composite(&wave_image(w, h, shift, mode), w, h, back, s, p);
    let g = glare(&glare_source(&screen), s, border);
    (add_glare(&screen, &g, p.eight_bit, border), g)
}

// ------------------------------------------------------------------------------------------------ cheaper frame

/// The wave reduced with four bilinear taps per pixel, which is what one cheap pass can do.
fn reduce(wave: &Image, w: usize, h: usize) -> Image {
    Image::from_fn(w, h, |x, y| {
        let mut sum = 0.0;
        for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
            sum += wave.sample((x as f32 + dx) / w as f32, (y as f32 + dy) / h as f32, false)[0];
        }
        [sum / 4.0, 0.0, 0.0, 0.0]
    })
}

/// Glare source from a reduced wave image: average the wave first, then shade. No full-size picture is read back.
fn glare_source_low(low: &Image, back: &Image, s: &Hdr, strength: fn([f32; 3], &Hdr) -> f32, quantised: bool) -> Image {
    let (w, h) = (low.w, low.h);
    let shaded = Image::from_fn(w, h, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
        let c = light(low.px[y * w + x][0], back.sample(u, v, false), u, v, &TINT);
        let a = strength(c, s).clamp(0.0, 1.0);
        glare_light([
            tone_closed(c[0], s).min(1.0),
            tone_closed(c[1], s).min(1.0),
            tone_closed(c[2], s).min(1.0),
            if quantised { quantise(a) } else { a },
        ])
    });
    shaded.shrink(GLARE_W, GLARE_H)
}

// ------------------------------------------------------------------------------------------------ report

struct Error {
    mean: f32,
    rms: f32,
    p99: f32,
    max: f32,
}

/// Differences in output steps (1/255).
fn compare(a: &Image, b: &Image) -> Error {
    let mut d = Vec::with_capacity(a.px.len() * 3);
    let mut signed = 0.0f64;
    for (p, q) in a.px.iter().zip(&b.px) {
        for k in 0..3 {
            let e = (p[k] - q[k]) * 255.0;
            signed += e as f64;
            d.push(e.abs());
        }
    }
    let n = d.len();
    let rms = (d.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / n as f64).sqrt() as f32;
    let (_, p99, _) = d.select_nth_unstable_by(n * 99 / 100, f32::total_cmp);
    let p99 = *p99;
    Error { mean: (signed / n as f64) as f32, rms, p99, max: d.iter().copied().fold(0.0, f32::max) }
}

fn line(name: &str, e: Error) {
    println!("  {name:<58} {:>7.3} {:>7.3} {:>7.3} {:>7.3}", e.mean, e.rms, e.p99, e.max);
}

fn report(w: usize, h: usize, name: &str, s: &Hdr) {
    let back = background(name);
    let exact = Precision { eight_bit: false, closed_form: false };
    let (ideal, g) = console_frame(w, h, 0.0, s, &back, exact, true);
    let peak = g.px.iter().flat_map(|p| p[..3].to_vec()).fold(0.0, f32::max);
    let mean = g.px.iter().map(|p| p[0] + p[1] + p[2]).sum::<f32>() / (3 * g.px.len()) as f32;
    let label = if name == "grey" { "gray" } else { name };
    println!("{w}x{h} {label}: glare mean {:.2}, peak {:.2} (1/255)", mean * 255.0, peak * 255.0);
    println!("  {:<58} {:>7} {:>7} {:>7} {:>7}", "against the unquantized console frame", "mean", "rms", "p99", "max");

    let eight = Precision { eight_bit: true, closed_form: false };
    let (real, real_glare) = console_frame(w, h, 0.0, s, &back, eight, true);
    line("console with 8-bit targets and noise", compare(&real, &ideal));
    line("  its glare alone", compare(&real_glare, &g));

    let mode = if h > 720 { WaveMode::NativeTent } else { WaveMode::Double };
    let wave = wave_image(w, h, 0.0, mode);
    let closed = composite(&wave, w, h, &back, s, Precision { eight_bit: false, closed_form: true });
    line("tone curve as a formula", compare(&add_glare(&closed, &g, false, true), &ideal));

    let wave_px = Image { w, h, px: wave.iter().map(|&v| [v, 0.0, 0.0, 0.0]).collect() };
    for (lw, lh) in [(1024, 512), (512, 256), (256, 128), (128, 64)] {
        let low = glare(&glare_source_low(&wave_px.shrink(lw, lh), &back, s, glare_alpha_closed, false), s, true);
        line(
            &format!("one full-size pass, glare from a {lw}x{lh} wave"),
            compare(&add_glare(&closed, &low, false, true), &ideal),
        );
    }
    for (quantised, name) in [(true, "quantized"), (false, "not quantized")] {
        let low =
            glare(&glare_source_low(&wave_px.shrink(1024, 512), &back, s, glare_alpha_closed, quantised), s, true);
        line(&format!("  1024x512, strength {name}: glare against 8-bit glare"), compare(&low, &real_glare));
    }
    let plain = glare(&glare_source_low(&wave_px.shrink(1024, 512), &back, s, glare_alpha_plain, false), s, true);
    line("  1024x512, strength from the plain maximum", compare(&add_glare(&closed, &plain, false, true), &ideal));

    let cheap = |v: &[f32]| {
        let px = Image { w, h, px: v.iter().map(|&v| [v, 0.0, 0.0, 0.0]).collect() };
        let g = glare(&glare_source_low(&reduce(&px, 1024, 512), &back, s, glare_alpha_closed, false), s, true);
        let c = composite(v, w, h, &back, s, Precision { eight_bit: false, closed_form: true });
        add_glare(&c, &g, false, true)
    };
    line("RECOMMENDED: one full-size pass, 1024x512 with 4 taps", compare(&cheap(&wave), &ideal));
    line("  the same with a half-size wave", compare(&cheap(&wave_image(w, h, 0.0, WaveMode::Half)), &ideal));

    let source = glare_source(&composite(&wave, w, h, &back, s, exact));
    let screen = composite(&wave, w, h, &back, s, exact);
    let open = add_glare(&screen, &glare(&source, s, false), false, false);
    line("glare without the black border", compare(&open, &ideal));
    let progressive = add_glare(&screen, &glare_progressive(&source, s, false), false, false);
    line("  the same, levels added progressively, against it", compare(&progressive, &open));
    line("glare the right way up", compare(&add_glare(&screen, &turned_over(&g), false, true), &ideal));
    line("no glare at all", compare(&screen, &ideal));
    for (name, shift) in
        [("glare one step old, wave moved 1/500 of the width", 0.002), ("glare late by 1/100 of the width", 0.01)]
    {
        let (_, late) = console_frame(w, h, shift, s, &back, exact, true);
        line(name, compare(&add_glare(&screen, &late, false, true), &ideal));
    }
    for (name, m) in [
        ("wave at native size, no tent", WaveMode::Native),
        ("wave at native size with tent", WaveMode::NativeTent),
        ("wave at half size", WaveMode::Half),
    ] {
        if m != mode {
            let c = composite(&wave_image(w, h, 0.0, m), w, h, &back, s, exact);
            line(name, compare(&add_glare(&c, &g, false, true), &ideal));
        }
    }
}

// ------------------------------------------------------------------------------------------------ entry points

fn hdr(v: &[f32]) -> Hdr {
    Hdr { exposure: v[0], white: v[1], thresh: v[2], ..Hdr::ZERO }
}

/// Reads one request per line and prints the values that verify.py compares with the microcode.
fn eval() {
    let mut out = std::io::stdout().lock();
    for request in std::io::stdin().lock().lines() {
        let request = request.expect("stdin");
        let (kind, rest) = request.split_once(' ').unwrap_or((&request, ""));
        let v: Vec<f32> = rest.split_whitespace().map(|n| n.parse().expect("number")).collect();
        let answer: Vec<f32> = match kind {
            // exposure white thresh | wave | light rgb already tinted | noise step
            "composite" => {
                let s = hdr(&v);
                let n = v[6] / 8.0 / 255.0;
                vec![tone(v[3], &s) + n, tone(v[4], &s) + n, tone(v[5], &s) + n, glare_alpha([v[3], v[4], v[5]], &s)]
            }
            "source" => glare_light([v[0], v[1], v[2], v[3]]).to_vec(),
            "table" => {
                let s = hdr(&v);
                let t = curve(v[3] / 127.0 * 16.0, &s);
                vec![truncate_half(t), truncate_half(bright(t, &s))]
            }
            "kernel" => {
                let k = kernel(v[0]);
                k[k.len() / 2..].to_vec()
            }
            "weights" => {
                let s = Hdr { level: v[0], sum_pow: v[1], ..Hdr::ZERO };
                (0..LEVELS).map(|i| level_weight(i, &s)).collect()
            }
            _ => panic!("unknown request {kind}"),
        };
        let text: Vec<String> = answer.iter().map(|a| format!("{a:?}")).collect();
        writeln!(out, "{}", text.join(" ")).expect("stdout");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match arg(0) {
        "eval" => eval(),
        "image" => {
            let (w, h) = (arg(2).parse().expect("width"), arg(3).parse().expect("height"));
            let s = Hdr::load(arg(1), if arg(4) == "night" { "night" } else { "day" });
            let p = Precision { eight_bit: true, closed_form: false };
            let (frame, _) = console_frame(w, h, 0.0, &s, &background(arg(4)), p, true);
            let mut bytes = format!("P6 {w} {h} 255\n").into_bytes();
            bytes.extend(frame.px.iter().flat_map(|p| [p[0], p[1], p[2]].map(|v| (v * 255.0).round() as u8)));
            std::fs::write(arg(5), bytes).expect("write");
        }
        "report" => {
            let (day, night) = (Hdr::load(arg(1), "day"), Hdr::load(arg(1), "night"));
            let steps = || (0..20_000).map(|i| i as f32 / 10_000.0);
            let worst = |f: &dyn Fn(f32) -> f32| steps().map(|v| f(v).abs()).fold(0.0, f32::max);
            for (name, s) in [("day", day), ("night", night)] {
                println!(
                    "{name}: formula against table for gray light 0..2: color {:.3}/255, 8 x strength {:.4}, without the excess {:.4}",
                    worst(&|v| (tone(v, &s) - tone_closed(v, &s)) * 255.0),
                    worst(&|v| (glare_alpha([v; 3], &s) - glare_alpha_closed([v; 3], &s)) * 8.0),
                    worst(&|v| (glare_alpha([v; 3], &s) - glare_alpha_plain([v; 3], &s)) * 8.0),
                );
            }
            let sizes: &[(usize, usize)] =
                if arg(2) == "quick" { &[(1280, 720)] } else { &[(1280, 720), (1920, 1080), (2880, 1800)] };
            for &(w, h) in sizes {
                report(w, h, "day", &day);
                report(w, h, "grey", &day);
                report(w, h, "night", &night);
            }
        }
        _ => {
            eprintln!(
                "usage: refframe report LINES_DIR [quick] | image LINES_DIR WIDTH HEIGHT day|grey|night OUT.ppm | eval"
            );
            std::process::exit(2);
        }
    }
}
