//! Scalar interpreter for the SPU instructions in two SPURS task images.
//! Build with rustc --edition 2024 --crate-type cdylib -O core.rs. See spu.py for the device model.

type Quad = [u32; 4];
const MASK: u32 = 0x3fffc;

#[repr(C)]
pub struct State {
    r: [Quad; 128],
    pc: u32,
    ch: [u32; 128],
    count: u64,
    ls: [u8; 0x40000],
    hooks: [u8; 0x10000],
}

fn pack(x: Quad) -> u128 {
    ((x[0] as u128) << 96) | ((x[1] as u128) << 64) | ((x[2] as u128) << 32) | x[3] as u128
}
fn unpack(x: u128) -> Quad {
    [
        (x >> 96) as u32,
        (x >> 64) as u32,
        (x >> 32) as u32,
        x as u32,
    ]
}
fn scalar(x: u32) -> Quad {
    [x, 0, 0, 0]
}
fn mask(b: bool) -> u32 {
    0u32.wrapping_sub(b as u32)
}

// SPU single has no special values at exponent 255. Exact expansion to binary64.
fn single(x: u32) -> f64 {
    let mag = x & 0x7fffffff;
    if mag < 0x800000 {
        return 0.0;
    }
    f64::from_bits((((x >> 31) as u64) << 63) | ((mag as u64 + (896 << 23)) << 29))
}
fn truncate(x: f64) -> u32 {
    let m = x.abs().to_bits() >> 29;
    let sign = ((x.to_bits() >> 32) as u32) & 0x80000000;
    if m < 897 << 23 {
        0
    } else if m >= 1152 << 23 {
        sign | 0x7fffffff
    } else {
        sign | (m - (896 << 23)) as u32
    }
}
// A single product fits in 48 bits. At an exact truncation boundary the
// round-to-nearest f64 sum can hide a tiny opposite-signed addend. Recover
// the residual with FastTwoSum so even that case rounds toward zero.
fn add(a: f64, b: f64) -> u32 {
    let s = a + b;
    if s.to_bits() & ((1 << 29) - 1) == 0 && s != 0.0 {
        let err = if a.abs() >= b.abs() {
            b - (s - a)
        } else {
            a - (s - b)
        };
        if (s > 0.0 && err < 0.0) || (s < 0.0 && err > 0.0) {
            return truncate(f64::from_bits(s.to_bits() - 1));
        }
    }
    truncate(s)
}

// FREST / FRSQEST return a 13-bit base fraction and 10-bit step.
// The ISA gives the representation, not the Cell ROM contents. Generate
// near-minimax secants over 32 subintervals, shifted by half the midpoint
// error. FI uses 19 low bits, so adjacent halves share a local origin.
fn estimate(x: u32, sqrt: bool) -> u32 {
    let sign = if sqrt { 0 } else { x & 0x80000000 };
    let exp = (x >> 23) & 255;
    if exp == 0 {
        return sign | 0x7fffffff;
    }
    if !sqrt && exp >= 253 {
        return sign;
    }
    let idx = (x >> 18) & 31;
    let left = 1.0 + idx as f64 / 32.0;
    let f = |m: f64| {
        if sqrt {
            (if exp & 1 == 0 { 2.0 / m } else { 4.0 / m }).sqrt()
        } else {
            2.0 / m
        }
    };
    let (a, b) = (f(left), f(left + 1.0 / 32.0));
    let correction = ((a + b) * 0.5 - f(left + 1.0 / 64.0)) * 0.5;
    let slope = (a - b) * 2.0;
    let base = ((a + 0.5 * (idx & 1) as f64 * slope - correction - 1.0) * 8192.0).round() as u32;
    let step = (slope * 8192.0).round() as u32;
    let exponent = if sqrt { (380 - exp) / 2 } else { 253 - exp };
    sign | (exponent << 23) | (base.min(8191) << 10) | step.min(1023)
}

fn interpolate(x: u32, y: u32) -> u32 {
    let base = 8192 + ((y >> 10) & 8191);
    let step = y & 1023;
    let p = ((base as u64) << 19) - (step as u64) * (x & 0x7ffff) as u64;
    let v = p as f64 * 2f64.powi(((y >> 23) & 255) as i32 - 159);
    truncate(if y >> 31 != 0 { -v } else { v })
}

fn map_bytes(a: Quad, mut f: impl FnMut(usize, u8) -> u8) -> Quad {
    let mut buf = pack(a).to_be_bytes();
    for (j, x) in buf.iter_mut().enumerate() {
        *x = f(j, *x);
    }
    unpack(u128::from_be_bytes(buf))
}

fn step(s: &mut State) -> u32 {
    let pc = s.pc;
    let w = u32::from_be_bytes(s.ls[pc as usize..pc as usize + 4].try_into().unwrap());
    let op = w >> 21;
    let (t, ra, rb) = (
        (w & 127) as usize,
        ((w >> 7) & 127) as usize,
        ((w >> 14) & 127) as usize,
    );
    let (a, b, c) = (s.r[ra], s.r[rb], s.r[t]);
    let i7 = ((rb as i32) << 25 >> 25) as u32;
    let i10 = ((w as i32) << 8 >> 22) as u32;
    let i16 = (w >> 7) & 65535;
    let rel = pc.wrapping_add((i16 as i16 as u32) << 2) & MASK;
    let n = if op & 32 != 0 { i7 } else { b[0] };
    let mut dest = t;
    let next = (pc + 4) & MASK;
    s.pc = next;
    s.count += 1;
    let result = match op {
        0 => return 1,
        1..=3 | 0x90..=0x9f | 0x1ac | 0x201 => return 0,
        0xd => scalar(match ra {
            8 => s.ch[7].wrapping_sub(s.count as u32),
            12 => s.ch[1],
            _ => s.ch[ra],
        }),
        0xf => scalar(if ra == 21 { 16 } else { 1 }),
        0x10d => {
            s.ch[ra] = if ra == 7 {
                c[0].wrapping_add(s.count as u32)
            } else {
                c[0]
            };
            if ra == 23 {
                s.ch[24] = s.ch[22]
            }
            if ra == 21 || ra == 28 || ra == 30 {
                return 2;
            }
            return 0;
        }
        0x100..=0x103
        | 0x108..=0x10b
        | 0x110..=0x113
        | 0x118..=0x11b
        | 0x128..=0x129
        | 0x190..=0x193
        | 0x198..=0x19b
        | 0x1a8..=0x1a9 => {
            let taken = match op {
                0x100..=0x103 | 0x128 => c[0] == 0,
                0x108..=0x10b | 0x129 => c[0] != 0,
                0x110..=0x113 => c[0] as u16 == 0,
                0x118..=0x11b => c[0] as u16 != 0,
                _ => true,
            };
            if taken {
                s.pc = if matches!(op, 0x128 | 0x129 | 0x1a8 | 0x1a9) {
                    a[0] & MASK
                } else {
                    rel
                };
            }
            if matches!(op, 0x198..=0x19b | 0x1a9) {
                s.r[t] = scalar(next);
            }
            return 0;
        }
        0x104..=0x107 | 0x11c..=0x127 | 0x144 | 0x184..=0x187 | 0x19c..=0x1a7 | 0x1c4 => {
            let addr = (match op & !0x80 {
                0x104..=0x107 => i16 << 2,
                0x11c..=0x11f => rel,
                0x120..=0x127 => a[0].wrapping_add(i10 << 4),
                _ => a[0].wrapping_add(b[0]),
            } & 0x3fff0) as usize;
            let mem = &mut s.ls[addr..addr + 16];
            if op & 0x80 == 0 {
                mem.copy_from_slice(&pack(c).to_be_bytes());
                return 0;
            }
            unpack(u128::from_be_bytes(mem.try_into().unwrap()))
        }
        0x194..=0x197 => map_bytes(a, |j, _| mask(i16 & (32768 >> j) != 0) as u8),
        0x1b0..=0x1b1 => {
            let mut bits = 0;
            let size = if op == 0x1b0 { 4 } else { 2 };
            for x in pack(a).to_be_bytes().chunks_exact(size) {
                bits = bits * 2 + (x[size - 1] & 1) as u32
            }
            scalar(bits)
        }
        0x1b4 | 0x1b5 => {
            let len = if op == 0x1b4 { 4 } else { 2 };
            map_bytes(a, |j, _| mask(a[0] & (1 << ((15 - j) / len)) != 0) as u8)
        }
        0x1d4..=0x1d7 | 0x1f4..=0x1f7 => {
            let size = 1usize << (op & 3);
            let at = a[0].wrapping_add(n) as usize & (16 - size);
            map_bytes(a, |j, _| {
                if (at..at + size).contains(&j) {
                    (4usize.saturating_sub(size) + j - at) as u8
                } else {
                    16 + j as u8
                }
            })
        }
        0x1cc | 0x1cd | 0x1d8..=0x1df | 0x1f8..=0x1ff => {
            let count = if op <= 0x1cd { b[0] >> 3 } else { n };
            let bytes = op & 4 != 0;
            let scale = if bytes { 8 } else { 1 };
            let bits = if bytes { 31 } else { 7 };
            let x = pack(a);
            unpack(match op & 3 {
                0 => x.rotate_left((count & bits) * scale),
                1 => x
                    .checked_shr((count.wrapping_neg() & bits) * scale)
                    .unwrap_or(0),
                3 => x.checked_shl((count & bits) * scale).unwrap_or(0),
                _ => return 3,
            })
        }
        0x1f0 => scalar(a[0] | a[1] | a[2] | a[3]),
        0x204..=0x207 => [i16 as i16 as u32; 4],
        0x208..=0x20b => [i16 << 16; 4],
        0x20c..=0x20f => [i16 * 65537; 4],
        0x210..=0x21f => [(w >> 7) & 0x3ffff; 4],
        0x2e8..=0x2ef | 0x3c8 | 0x3e8..=0x3ef | 0xe8..=0xef | 0x7d | 0x7f | 0x2b6 => {
            let mut out = [0; 4];
            for j in 0..8 {
                let k = j / 2;
                let shift = j % 2 * 16;
                let x = (a[k] >> shift) as u16;
                let y = (b[k] >> shift) as u16;
                let val = match op {
                    0x7d => x.checked_shr(i7.wrapping_neg() & 31).unwrap_or(0),
                    0x7f => x.checked_shl(i7 & 31).unwrap_or(0),
                    0xe8..=0xef => x.wrapping_add(i10 as u16),
                    0x2b6 => x as i8 as u16,
                    0x3c8 => mask(x == y) as u16,
                    0x2e8..=0x2ef => mask(x > i10 as u16) as u16,
                    _ => mask(x == i10 as u16) as u16,
                };
                out[k] |= (val as u32) << shift;
            }
            out
        }
        0x2f0..=0x2f7 => map_bytes(a, |_, x| mask(x > i10 as u8) as u8),
        0x3f0..=0x3f7 => map_bytes(a, |_, x| mask(x == i10 as u8) as u8),
        0x3f8..=0x3ff => return if a[0] == i10 { 4 } else { 0 },
        0x580..=0x5ff => {
            dest = (op & 127) as usize;
            let x = pack(a).to_be_bytes();
            let y = pack(b).to_be_bytes();
            map_bytes(c, |_, v| match v {
                0..=127 => {
                    if v & 16 == 0 {
                        x[(v & 15) as usize]
                    } else {
                        y[(v & 15) as usize]
                    }
                }
                128..=191 => 0,
                192..=223 => 255,
                _ => 128,
            })
        }
        _ => {
            if op >= 0x400 {
                dest = (op & 127) as usize;
            }
            let mut out = [0; 4];
            for j in 0..4 {
                let (x, y, z) = (a[j], b[j], c[j]);
                let shift = if op & 32 == 0 { y } else { i7 };
                let rshift = shift.wrapping_neg() & 63;
                let scale = ((w >> 14) & 255) as i32;
                out[j] = match op {
                    0x20..=0x27 => x | i10,
                    0x40 => y.wrapping_sub(x),
                    0x41 => x | y,
                    0x49 => !(x | y),
                    0x58 => x.rotate_left(y),
                    0x59 | 0x79 => x.checked_shr(rshift).unwrap_or(0),
                    0x5a | 0x7a => ((x as i32) >> rshift.min(31)) as u32,
                    0x5b | 0x7b => x.checked_shl(shift & 63).unwrap_or(0),
                    0x60..=0x67 => i10.wrapping_sub(x),
                    0xa0..=0xa7 => x & i10,
                    0xb0..=0xb7 => x & ((i10 & 255) * 0x01010101),
                    0xc0 => x.wrapping_add(y),
                    0xc1 => x & y,
                    0xc2 => x.overflowing_add(y).1 as u32,
                    0xe0..=0xe7 => x.wrapping_add(i10),
                    0x1b8 => estimate(x, false),
                    0x1b9 => estimate(x, true),
                    0x220..=0x227 => x ^ i10,
                    0x240 => mask((x as i32) > (y as i32)),
                    0x241 => x ^ y,
                    0x260..=0x267 => mask((x as i32) > (i10 as i32)),
                    0x2a5 => x.leading_zeros(),
                    0x2ae => x as i16 as u32,
                    0x2c0 => mask(x > y),
                    0x2c1 => x & !y,
                    0x2c2 => mask(single(x) > single(y)),
                    0x2c4 => add(single(x), single(y)),
                    0x2c5 => add(single(x), -single(y)),
                    0x2c6 => truncate(single(x) * single(y)),
                    0x2ca => mask(single(x).abs() > single(y).abs()),
                    0x2e0..=0x2e7 => mask(x > i10),
                    0x304..=0x307 => z | i16,
                    0x340 => x.wrapping_add(y).wrapping_add(z & 1),
                    0x3a8..=0x3af => (x & 65535) * (i10 & 65535),
                    0x3b0..=0x3b1 => (single(x) * 2f64.powi(173 - scale)) as i32 as u32,
                    0x3b2..=0x3b3 => (single(x) * 2f64.powi(173 - scale)) as u32,
                    0x3b4..=0x3b5 => truncate((x as i32 as f64) * 2f64.powi(scale - 155)),
                    0x3b6..=0x3b7 => truncate((x as f64) * 2f64.powi(scale - 155)),
                    0x3c0 => mask(x == y),
                    0x3c2 => mask(single(x) == single(y)),
                    0x3c5 => (x & 0xffff0000).wrapping_mul(y),
                    0x3cc => (x & 65535) * (y & 65535),
                    0x3ce => (x >> 16) * (y >> 16),
                    0x3d4 => interpolate(x, y),
                    0x3e0..=0x3e7 => mask(x == i10),
                    0x400..=0x47f => (x & !z) | (y & z),
                    0x680..=0x6ff => add(-single(x) * single(y), single(z)),
                    0x700..=0x77f => add(single(x) * single(y), single(z)),
                    0x780..=0x7ff => add(single(x) * single(y), -single(z)),
                    _ => return 3,
                }
            }
            out
        }
    };
    s.r[dest] = result;
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn execute(s: &mut State, limit: u64) -> u32 {
    while s.count < limit {
        if s.pc > MASK || s.pc & 3 != 0 {
            return 7;
        }
        if s.hooks[(s.pc >> 2) as usize] != 0 {
            return 5;
        }
        let why = step(s);
        if why != 0 {
            return why;
        }
    }
    6
}
