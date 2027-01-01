//! Decode a group once, retaining simultaneous writes and original slot addresses.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Reg {
    R(u8),
    H(u8),
    Input(u8),
    IndexedInput(u8, u8),
    Constant(u16, u8),
    Uniform(usize),
    Literal(Vector),
    Output(u8),
    Addr(u8),
    Cc(u8),
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Src {
    pub reg: Reg,
    pub sw: [usize; 4],
    pub abs: bool,
    pub neg: bool,
    pub precision: u8,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Mov,
    Mul,
    Add,
    Mad,
    Dp3,
    Dp4,
    Dst,
    Min,
    Max,
    Lt,
    Ge,
    Le,
    Gt,
    Ne,
    Eq,
    Frc,
    Flr,
    Pk4,
    Up4,
    Ddx,
    Ddy,
    Tex,
    Txp,
    Txd,
    Rcp,
    Rsq,
    Ex2,
    Lg2,
    Lit,
    Lrp,
    Str,
    Sfl,
    Cos,
    Sin,
    Pk2,
    Up2,
    Pow,
    Pkb,
    Upb,
    Pk16,
    Up16,
    Dp2a,
    Txl,
    Txb,
    Refl,
    Dp2,
    Nrm,
    Div,
    Divsq,
    Lif,
    Dph,
    Arl,
    Ssg,
    Rcc,
    Exp,
    Log,
}
impl Op {
    pub fn arity(self) -> usize {
        use Op::*;
        match self {
            Str | Sfl => 0,
            Mul | Add | Dp3 | Dp4 | Dst | Min | Max | Lt | Ge | Le | Gt | Ne | Eq | Pow | Refl | Dp2 | Div | Divsq
            | Dph => 2,
            Mad | Txd | Lrp | Dp2a => 3,
            _ => 1,
        }
    }
    pub fn sampled(self) -> bool {
        matches!(self, Self::Tex | Self::Txp | Self::Txd | Self::Txl | Self::Txb)
    }
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Predicate {
    pub cc: u8,
    pub test: u8,
    pub sw: [usize; 4],
}
impl Default for Predicate {
    fn default() -> Self {
        Self { cc: 0, test: 7, sw: [0, 1, 2, 3] }
    }
}
#[derive(Debug, Clone)]
pub(crate) struct Action {
    pub op: Op,
    pub unit: u8,
    pub src: Vec<Src>,
    pub dst: Vec<Reg>,
    pub mask: u8,
    pub scale: f32,
    pub precision: u8,
    pub sat: bool,
}
#[derive(Debug, Clone, Copy)]
pub(crate) enum Flow {
    Next,
    Kill,
    Return,
    Jump(usize),
    Call(usize),
    Indirect(u8),
    Bit { index: u8, sense: bool, call: bool, target: usize },
    If(usize),
    Loop { count: u8, end: usize },
    Again { start: usize },
}
#[derive(Debug, Clone, Default)]
pub(crate) struct Instruction {
    pub actions: Vec<Action>,
    pub pred: Predicate,
    pub flow: Option<Flow>,
}
fn swizzle(word: u32, reverse: bool) -> [usize; 4] {
    std::array::from_fn(|i| ((word >> (if reverse { 3 - i } else { i } * 2)) & 3) as usize)
}
fn check_texture(p: &CgProgram, a: &Action) -> Result<()> {
    if a.op.sampled() && !p.samplers.iter().any(|s| s.unit == a.unit) {
        return Err(Error("texture instruction lacks sampler binding"));
    }
    Ok(())
}
pub(crate) fn decode(p: &CgProgram) -> Result<Vec<Instruction>> {
    let mut instructions = Vec::new();
    let mut pos = 0;
    let mut sites = 0;
    // Structured FP flow is lowered to explicit edges. An ELSE boundary inserts
    // a jump executed only on fallthrough, before the first instruction of ELSE.
    // A synthetic exit label distinguishes nested blocks ending at the
    // same source slot. An inner IF must still execute its enclosing latch.
    let mut exit_label = p.words.len();
    let mut boundaries = Vec::<(usize, Flow, Option<usize>)>::new();
    let mut labels = BTreeMap::new();
    let mut loops = Vec::new();
    let mut saw_end = false;
    loop {
        while let Some(&(end, flow, label)) = boundaries.last() {
            if end > pos {
                break;
            }
            if end != pos {
                return Err(Error("invalid structured branch target"));
            }
            if matches!(flow, Flow::Again { .. }) {
                loops.pop();
            }
            if !matches!(flow, Flow::Next) {
                instructions.push(Instruction { flow: Some(flow), ..Default::default() });
            }
            if let Some(key) = label {
                labels.insert(key, instructions.len());
            }
            boundaries.pop();
        }
        labels.insert(pos, instructions.len());
        if pos >= p.words.len() {
            break;
        }
        let [d, a, b, c] = p.words[pos];
        let slot = pos;
        pos += 1;
        let mut ins = Instruction::default();
        if p.kind() == Kind::Fragment {
            saw_end = d & 1 != 0;
            ins.pred = Predicate { cc: (a >> 31) as u8, test: ((a >> 18) & 7) as u8, sw: swizzle(a >> 21, false) };
            let opcode = (d >> 24 & 63) | (b >> 31 << 6);
            if opcode >= 64 {
                let end = c as usize / 4;
                if c & 3 != 0 && matches!(opcode, 65..=68) {
                    return Err(Error("unaligned FP flow offset"));
                }
                ins.flow = Some(match opcode {
                    64 => Flow::Jump(*loops.last().ok_or(Error("BRK outside loop"))?),
                    65 if end < p.words.len() => Flow::Call(end),
                    66 => {
                        let other = (b & 0x7fffffff) as usize / 4;
                        if other < pos || other > end || b & 3 != 0 || end > p.words.len() {
                            return Err(Error("bad IF extent"));
                        }
                        exit_label += 1;
                        boundaries.push((end, Flow::Next, Some(exit_label)));
                        if other != end {
                            boundaries.push((other, Flow::Jump(exit_label), None));
                            Flow::If(other)
                        } else {
                            Flow::If(exit_label)
                        }
                    }
                    67 | 68 => {
                        if end <= slot || end > p.words.len() {
                            return Err(Error("bad loop extent"));
                        }
                        exit_label += 1;
                        loops.push(exit_label);
                        boundaries.push((end, Flow::Again { start: slot }, Some(exit_label)));
                        Flow::Loop { count: (b >> 2) as u8, end: exit_label }
                    }
                    69 => Flow::Return,
                    _ => return Err(Error("unknown FP control opcode")),
                });
            } else {
                let mut inline = None;
                if [a, b, c].iter().any(|v| v & 3 == 2) {
                    let literal = p.words.get(pos).ok_or(Error("missing inline constant"))?;
                    let key = (pos * 16) as u32;
                    let binding = p.constants.get(&key);
                    sites += usize::from(binding.is_some());
                    inline = Some(binding.copied().unwrap_or_else(|| Reg::Literal(literal.map(f32::from_bits))));
                    pos += 1;
                }
                match opcode {
                    0 | 61 | 62 => {}
                    18 => ins.flow = Some(Flow::Kill),
                    _ => ins.actions.push(fragment([d, a, b, c], inline, opcode)?),
                }
            }
        } else {
            saw_end = c & 1 != 0;
            vertex([d, a, b, c], &mut ins, p)?;
        }
        for a in &ins.actions {
            check_texture(p, a)?
        }
        if saw_end && pos != p.words.len() {
            return Err(Error("premature END"));
        }
        instructions.push(ins);
    }
    if !saw_end || !boundaries.is_empty() {
        return Err(Error("missing END or unfinished block"));
    }
    if p.kind() == Kind::Fragment && sites != p.constants.len() {
        return Err(Error("patch not on an inline constant"));
    }
    for ins in &mut instructions {
        if let Some(
            Flow::Jump(t)
            | Flow::Call(t)
            | Flow::If(t)
            | Flow::Bit { target: t, .. }
            | Flow::Loop { end: t, .. }
            | Flow::Again { start: t },
        ) = &mut ins.flow
        {
            *t = *labels.get(t).ok_or(Error("flow target outside instructions"))?;
        }
    }
    Ok(instructions)
}
fn fragment([d, a, b, c]: [u32; 4], inline: Option<Reg>, opcode: u32) -> Result<Action> {
    use Op::*;
    let op = match opcode {
        1 => Mov,
        2 => Mul,
        3 => Add,
        4 => Mad,
        5 => Dp3,
        6 => Dp4,
        7 => Dst,
        8 => Min,
        9 => Max,
        10 => Lt,
        11 => Ge,
        12 => Le,
        13 => Gt,
        14 => Ne,
        15 => Eq,
        16 => Frc,
        17 => Flr,
        19 => Pk4,
        20 => Up4,
        21 => Ddx,
        22 => Ddy,
        23 => Tex,
        24 => Txp,
        25 => Txd,
        26 => Rcp,
        27 => Rsq,
        28 => Ex2,
        29 => Lg2,
        30 => Lit,
        31 => Lrp,
        32 => Str,
        33 => Sfl,
        34 => Cos,
        35 => Sin,
        36 => Pk2,
        37 => Up2,
        38 => Pow,
        39 => Pkb,
        40 => Upb,
        41 => Pk16,
        42 => Up16,
        46 => Dp2a,
        47 => Txl,
        49 => Txb,
        54 => Refl,
        56 => Dp2,
        57 => Nrm,
        58 => Div,
        59 => Divsq,
        60 => Lif,
        _ => return Err(Error("unsupported fragment opcode")),
    };
    let mut src = Vec::new();
    let arity = if matches!(op, Txl | Txb) { 2 } else { op.arity() };
    for (i, w) in [a, b, c].into_iter().take(arity).enumerate() {
        let n = (w >> 2 & 63) as u8;
        let reg = match w & 3 {
            0 if w & 256 != 0 => Reg::H(n),
            0 => Reg::R(n),
            1 if c >> 30 & 1 != 0 => return Err(Error("indexed fragment interpolant unsupported")),
            1 => Reg::Input((d >> 13 & 15) as u8),
            2 => inline.ok_or(Error("missing FP constant"))?,
            _ => return Err(Error("invalid FP source")),
        };
        src.push(Src {
            reg,
            sw: swizzle(w >> 9, false),
            neg: w >> 17 & 1 != 0,
            abs: w >> if i == 0 { 29 } else { 18 } & 1 != 0,
            precision: (b >> (19 + 3 * i) & 7) as u8,
        });
    }
    let mut dst = Vec::new();
    let n = (d >> 1 & 63) as u8;
    if d >> 30 & 1 == 0 {
        dst.push(if d & 128 != 0 { Reg::H(n) } else { Reg::R(n) })
    }
    if d & 256 != 0 {
        dst.push(Reg::Cc((a >> 30 & 1) as u8))
    }
    let scale = match b >> 28 & 7 {
        0 => 1.,
        1 => 2.,
        2 => 4.,
        3 => 8.,
        5 => 0.5,
        6 => 0.25,
        7 => 0.125,
        _ => return Err(Error("reserved FP scale")),
    };
    Ok(Action {
        op,
        unit: (d >> 17 & 15) as u8,
        src,
        dst,
        mask: (d >> 9 & 15) as u8,
        scale,
        precision: (d >> 22 & 3) as u8,
        sat: d >> 31 != 0,
    })
}
fn vertex([d, a, b, c]: [u32; 4], ins: &mut Instruction, p: &CgProgram) -> Result<()> {
    use Op::*;
    let cc = (d >> 25 & 1) as u8;
    let addr = ((d >> 24 & 1) * 4 + (d & 3)) as u8;
    let words = [a << 9 | b >> 23, b >> 6, b << 11 | c >> 21];
    let input = (a >> 8 & 15) as u8;
    let constant = a >> 12 & 1023;
    ins.pred =
        Predicate { cc, test: if d >> 13 & 1 != 0 { (d >> 10 & 7) as u8 } else { 7 }, sw: swizzle(d >> 2, true) };
    let vec_op = a >> 22 & 31;
    let scalar = a >> 27;
    for scalar_pipe in [false, true] {
        let op = if !scalar_pipe {
            match vec_op {
                0 => continue,
                1 => Mov,
                2 => Mul,
                3 => Add,
                4 => Mad,
                5 => Dp3,
                6 => Dph,
                7 => Dp4,
                8 => Dst,
                9 => Min,
                10 => Max,
                11 => Lt,
                12 => Ge,
                13 => Arl,
                14 => Frc,
                15 => Flr,
                16 => Eq,
                17 => Sfl,
                18 => Gt,
                19 => Le,
                20 => Ne,
                21 => Str,
                22 => Ssg,
                25 => Txl,
                _ => return Err(Error("unsupported vertex vector opcode")),
            }
        } else {
            match scalar {
                0 => continue,
                1 => Mov,
                2 => Rcp,
                3 => Rcc,
                4 => Rsq,
                5 => Exp,
                6 => Log,
                7 => Lit,
                13 => Lg2,
                14 => Ex2,
                15 => Sin,
                16 => Cos,
                8..=12 | 17..=18 => {
                    let target = ((d >> 23 & 1) << 9 | (b & 63) << 3 | c >> 29) as usize;
                    ins.flow = Some(match scalar {
                        8 => Flow::Indirect(addr),
                        9 => Flow::Jump(target),
                        10 | 11 => Flow::Call(target),
                        12 => Flow::Return,
                        _ => Flow::Bit {
                            index: (c >> 23 & 31) as u8,
                            sense: c >> 28 & 1 != 0,
                            call: scalar == 18,
                            target,
                        },
                    });
                    continue;
                }
                _ => return Err(Error("unsupported vertex scalar opcode")),
            }
        };
        let mut src = Vec::new();
        for j in 0..op.arity() {
            // ADD bypasses the multiplier and consumes operands zero and two.
            let i = if scalar_pipe || op == Add && j == 1 { 2 } else { j };
            let w = words[i];
            let reg = match w & 3 {
                1 => Reg::R((w >> 2 & 63) as u8),
                2 if d >> 27 & 1 != 0 => Reg::IndexedInput(input, addr),
                2 => Reg::Input(input),
                3 if c & 2 != 0 => Reg::Constant(constant as u16, addr),
                3 => *p.constants.get(&constant).ok_or(Error("unbound vertex register"))?,
                _ => return Err(Error("invalid vertex source")),
            };
            src.push(Src {
                reg,
                sw: swizzle(w >> 8, true),
                abs: d >> (21 + i) & 1 != 0,
                neg: w >> 16 & 1 != 0,
                precision: 0,
            });
        }
        let mut dst = Vec::new();
        let n = if scalar_pipe { c >> 7 & 63 } else { d >> 15 & 63 } as u8;
        let out = (c >> 2 & 31) as u8;
        if op == Arl {
            dst.push(Reg::Addr(n & 1))
        } else {
            if n != 63 {
                dst.push(Reg::R(n))
            }
            if out != 31 && (d >> 30 & 1 == 0) == scalar_pipe {
                if out > 15 {
                    return Err(Error("invalid vertex output"));
                }
                dst.push(Reg::Output(out))
            }
        }
        if d >> 14 & 1 != 0 && d >> 29 & 1 != 0 {
            dst.push(Reg::Cc(cc))
        }
        let mask = ((c >> if scalar_pipe { 17 } else { 13 } & 15) as u8).reverse_bits() >> 4;
        ins.actions.push(Action {
            op,
            src,
            dst,
            unit: (b >> 8 & 3) as u8,
            mask,
            scale: 1.,
            precision: 0,
            sat: d >> 26 & 1 != 0,
        });
    }
    Ok(())
}
