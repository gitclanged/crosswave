//! Single-invocation reference machine. No implicit texture filtering or coordinate
//! normalisation. The callback gets projected, but still texel-space, RECT positions.
use super::{decode::*, *};
use std::array::from_fn;

pub type Inputs = [Vector; 16];
#[derive(Debug, Clone, Copy)]
pub enum Lookup {
    Implicit,
    Bias(f32),
    Lod(f32),
    Grad(Vector, Vector),
}
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub unit: u8,
    pub coord: Vector,
    pub lookup: Lookup,
}
#[derive(Debug, Clone, Default)]
pub struct Output {
    /// FP colour targets 0..3, or raw VP output registers 0..15.
    pub registers: [Vector; 16],
    pub killed: bool,
    pub depth: Option<f32>,
}
struct Machine {
    r: [[u32; 4]; 64],
    cc: [Vector; 2],
    addr: [[i32; 4]; 2],
    out: Output,
}
fn half_bits(f: f32) -> u32 {
    let v = f.to_bits();
    let sign = (v >> 16) & 0x8000;
    let abs = v & 0x7fff_ffff;
    let exponent = abs >> 23;
    let mantissa = abs & 0x7f_ffff;
    if exponent == 255 {
        return sign | if mantissa != 0 { 0x7e00 } else { 0x7c00 };
    }
    if exponent >= 143 {
        return sign | 0x7c00;
    }
    if exponent < 102 {
        return sign;
    }
    let (bits, shift) = if exponent < 113 { (mantissa | 0x80_0000, 126 - exponent) } else { (abs - 0x3800_0000, 13) };
    // Round once at the normal/subnormal boundary, ties to even.
    sign | ((bits + ((1 << (shift - 1)) - 1) + ((bits >> shift) & 1)) >> shift)
}
fn half(v: u32) -> f32 {
    let s = (v & 0x8000) << 16;
    let m = v & 1023;
    match v >> 10 & 31 {
        0 => f32::from_bits(s | (m as f32 * (1.0 / 16777216.0)).to_bits()),
        31 => f32::from_bits(s | 0x7f80_0000 | m << 13),
        e => f32::from_bits(s | (e + 112) << 23 | m << 13),
    }
}
fn precision(x: f32, p: u8) -> f32 {
    match p {
        1 => x.clamp(-65504., 65504.),
        2 => x.clamp(-2., 1.9990234),
        3 => x.clamp(-1., 1.),
        4 if x.is_nan() => 0.,
        4 => x.clamp(0., 1.),
        _ => x,
    }
}
fn test(test: u8, x: f32) -> bool {
    match test {
        0 => false,
        1 => x < 0.,
        2 => x == 0.,
        3 => x <= 0.,
        4 => x > 0.,
        5 => x != 0.,
        6 => x >= 0.,
        _ => true,
    }
}
impl Machine {
    fn address(&self, n: u8) -> i32 {
        self.addr[(n / 4) as usize][(n % 4) as usize]
    }
    fn read(&self, reg: Reg, p: &CgProgram, v: &Inputs, u: &[Vector]) -> Vector {
        match reg {
            Reg::R(n) => self.r[n as usize].map(f32::from_bits),
            Reg::H(n) => from_fn(|i| half(self.r[n as usize / 2][(n % 2) as usize * 2 + i / 2] >> (16 * (i % 2)))),
            Reg::Literal(x) => x,
            Reg::Uniform(i) => u[i],
            Reg::Input(n) => v[n as usize],
            Reg::IndexedInput(n, addr) => v[(i32::from(n) + self.address(addr)).clamp(0, 15) as usize],
            Reg::Constant(n, addr) => {
                let key = (i32::from(n) + self.address(addr)) as u32;
                match p.constants.get(&key) {
                    Some(Reg::Literal(x)) => *x,
                    Some(Reg::Uniform(i)) => u[*i],
                    _ => [0.; 4],
                }
            }
            Reg::Output(n) => self.out.registers[n as usize],
            Reg::Addr(n) => self.addr[n as usize].map(|x| x as f32),
            Reg::Cc(n) => self.cc[n as usize],
        }
    }
    fn write(&mut self, dst: Reg, i: usize, x: f32) {
        match dst {
            Reg::R(n) => self.r[n as usize][i] = x.to_bits(),
            Reg::H(n) => {
                let word = &mut self.r[n as usize / 2][(n % 2) as usize * 2 + i / 2];
                let shift = (i % 2) * 16;
                *word = (*word & !(65535 << shift)) | (half_bits(x) << shift);
            }
            Reg::Addr(n) => self.addr[n as usize][i] = x.clamp(-32768., 32767.) as i32,
            Reg::Output(n) => self.out.registers[n as usize][i] = x,
            Reg::Cc(n) => self.cc[n as usize][i] = x,
            _ => {}
        }
    }
}
fn pack(v: Vector, op: Op) -> u32 {
    if op == Op::Pk2 {
        return half_bits(v[0]) | half_bits(v[1]) << 16;
    }
    let width = if op == Op::Pk16 { 16 } else { 8 };
    let mut result = 0;
    for (i, &x) in v.iter().take(32 / width).enumerate() {
        let scaled = if op == Op::Pk4 { x * 127. + 128. } else { x * ((1 << width) - 1) as f32 };
        result |= (scaled.clamp(0., ((1 << width) - 1) as f32).round_ties_even() as u32) << (i * width);
    }
    result
}
fn unpack(bits: u32, op: Op) -> Vector {
    from_fn(|i| match op {
        Op::Up2 => half(bits >> ((i % 2) * 16)),
        Op::Up16 => (bits >> ((i % 2) * 16) & 65535) as f32 / 65535.,
        Op::Up4 => ((bits >> (8 * i) & 255) as f32 - 128.) / 127.,
        _ => (bits >> (8 * i) & 255) as f32 / 255.,
    })
}
fn eval(
    action: &Action,
    [a, b, c]: [Vector; 3],
    sampler: &mut impl FnMut(Sample) -> Vector,
    division: Division,
) -> Result<Vector> {
    use Op::*;
    let op = action.op;
    let x = a[0];
    let y = b[0];
    let dot = |n: usize| (0..n).map(|i| a[i] * b[i]).sum::<f32>();
    Ok(match op {
        Dp2 => [dot(2); 4],
        Dp2a => [dot(2) + c[0]; 4],
        Dp3 => [dot(3); 4],
        Dp4 => [dot(4); 4],
        Dph => [dot(3) + b[3]; 4],
        Dst => [1., a[1] * b[1], a[2], b[3]],
        Div | Divsq => {
            let divisor = if op == Divsq { y.abs().sqrt() } else { y };
            a.map(|x| {
                if divisor == 0. && (division == Division::Zero || op == Divsq && x == 0.) { 0. } else { x / divisor }
            })
        }
        Rcp => [x.recip(); 4],
        Rcc => [x.recip().abs().clamp(2f32.powi(-64), 2f32.powi(64)).copysign(x); 4],
        Rsq => [x.abs().sqrt().recip(); 4],
        Ex2 => [x.exp2(); 4],
        Lg2 => [x.log2(); 4],
        Log => {
            let l = x.abs().log2();
            [l.floor(), if x == 0. || x.is_infinite() { 1. } else { x.abs() / l.floor().exp2() }, l, 1.]
        }
        Exp if x <= -126. || x >= 128. => [if x >= 128. { f32::INFINITY } else { x.floor().exp2() }, 0., x.exp2(), 1.],
        Exp => [x.floor().exp2(), x - x.floor(), x.exp2(), 1.],
        Pow => [x.abs().powf(y); 4],
        Cos => [x.cos(); 4],
        Sin => [x.sin(); 4],
        Lit => {
            const MAX_POWER: f32 = 128. - 1. / 256.;
            [1., x.max(0.), if x > 0. { a[1].max(0.).powf(a[3].clamp(-MAX_POWER, MAX_POWER)) } else { 0. }, 1.]
        }
        Lif => [1., x.max(0.), if x > 0. { a[3].exp2() } else { 0. }, 1.],
        Nrm => {
            let len = a[..3].iter().map(|x| x * x).sum::<f32>().sqrt();
            [x / len, a[1] / len, a[2] / len, 1.]
        }
        Refl => from_fn(|i| if i == 3 { 1. } else { 2. * dot(3) * b[i] - a[i] }),
        Pk4 | Pk2 | Pkb | Pk16 => [f32::from_bits(pack(a, op)); 4],
        Up4 | Up2 | Upb | Up16 => unpack(x.to_bits(), op),
        Tex | Txp | Txl | Txb | Txd => sampler(Sample {
            unit: action.unit,
            coord: if op == Txp { a.map(|x| x / a[3]) } else { a },
            lookup: match op {
                Txl => Lookup::Lod(if action.src.len() == 1 { a[3] } else { b[0] }),
                Txb => Lookup::Bias(b[0]),
                Txd => Lookup::Grad(b, c),
                _ => Lookup::Implicit,
            },
        }),
        Ddx | Ddy => return Err(Error("derivative needs a fragment quad")),
        _ => from_fn(|i| {
            let (x, y, z) = (a[i], b[i], c[i]);
            match op {
                Min | Max if x.is_nan() || y.is_nan() => f32::NAN,
                Mov => x,
                Add => x + y,
                Mul => x * y,
                Mad => x * y + z,
                Min => x.min(y),
                Max => x.max(y),
                Lrp => z + x * (y - z),
                Lt => f32::from(x < y),
                Ge => f32::from(x >= y),
                Le => f32::from(x <= y),
                Gt => f32::from(x > y),
                Ne => f32::from(x != y),
                Eq => f32::from(x == y),
                Frc => x - x.floor(),
                Flr | Arl => x.floor(),
                Str => 1.,
                Sfl => 0.,
                Ssg => f32::from(x > 0.) - f32::from(x < 0.),
                _ => unreachable!(),
            }
        }),
    })
}

pub(crate) const LIMIT: usize = 65536;
/// Inputs are raw VP attributes or FP [wpos, col0, col1, fogc, tex0..tex9,
/// reserved, facing]. Uniforms use the same compact indexing as the generated code.
pub fn run(
    p: &CgProgram,
    opts: &Options,
    v: &Inputs,
    u: &[Vector],
    mut sampler: impl FnMut(Sample) -> Vector,
) -> Result<Output> {
    if u.len() < p.uniforms.len() {
        return Err(Error("too few uniform vectors"));
    }
    let mut m = Machine { r: [[0; 4]; 64], cc: [[0.; 4]; 2], addr: [[0; 4]; 2], out: Output::default() };
    let mut pc = 0;
    let mut calls = Vec::new();
    let mut counters = vec![0u8; p.instructions.len()];
    let mut fuel = LIMIT;
    while let Some(ins) = p.instructions.get(pc) {
        if fuel == 0 {
            return Err(Error("RSX instruction limit exceeded"));
        }
        fuel -= 1;
        let pred = ins.pred;
        let pass = pred.sw.map(|i| test(pred.test, m.cc[pred.cc as usize][i]));
        let mut results = [[0.; 4]; 2];
        // Both functional units see the same previous register file.
        for (a, result) in ins.actions.iter().zip(&mut results) {
            let mut args = [[0.; 4]; 3];
            for (src, arg) in a.src.iter().zip(&mut args) {
                let val = m.read(src.reg, p, v, u);
                *arg = src.sw.map(|i| {
                    let x = precision(val[i], src.precision);
                    let x = if src.abs { x.abs() } else { x };
                    if src.neg { -x } else { x }
                });
            }
            *result = eval(a, args, &mut sampler, opts.division)?.map(|mut x| {
                if a.scale != 1. {
                    x *= a.scale
                }
                if a.sat { precision(x, 4) } else { precision(x, a.precision) }
            });
        }
        let any = pass.iter().any(|&b| b);
        let next = pc + 1;
        let mut call = None;
        let mut target = next;
        match ins.flow.unwrap_or(Flow::Next) {
            Flow::Kill if any => {
                m.out.killed = true;
                break;
            }
            Flow::Jump(t) if any => target = t,
            Flow::If(t) if !any => target = t,
            Flow::Call(t) if any => call = Some(t),
            Flow::Indirect(addr) if any => target = m.address(addr) as usize,
            Flow::Bit { index, sense, call: c, target: t } if (opts.branch_bits >> index & 1 != 0) == sense => {
                if c {
                    call = Some(t)
                } else {
                    target = t
                }
            }
            Flow::Return if any => target = calls.pop().unwrap_or(p.instructions.len()),
            Flow::Loop { count, end } => {
                counters[pc] = count;
                if !any || count == 0 {
                    target = end
                }
            }
            Flow::Again { start } => {
                counters[start] = counters[start].saturating_sub(1);
                if counters[start] != 0 {
                    target = start + 1
                }
            }
            _ => {}
        }
        if let Some(t) = call {
            if calls.len() >= 16 {
                return Err(Error("RSX call depth exceeded"));
            }
            calls.push(next);
            target = t;
        }
        for (a, val) in ins.actions.iter().zip(results) {
            for &dst in &a.dst {
                for i in 0..4 {
                    if pass[i] && a.mask >> i & 1 != 0 {
                        m.write(dst, i, val[i])
                    }
                }
            }
        }
        pc = target;
    }
    if let Control::Fragment(ctrl) = p.control {
        for (i, n) in [0, 2, 3, 4].into_iter().enumerate() {
            if p.colour_mask >> i & 1 != 0 {
                m.out.registers[i] = m.read(if ctrl.export_32_bit { Reg::R(n) } else { Reg::H(2 * n) }, p, v, u)
            }
        }
        if ctrl.depth {
            m.out.depth = Some(f32::from_bits(m.r[1][2]))
        }
    }
    Ok(m.out)
}
