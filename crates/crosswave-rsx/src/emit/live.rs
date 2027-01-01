//! Backwards demand by physical halfword and by the view used to read it.
//! A store ends a live range only for the halfwords it actually overwrites.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Live {
    word: [u8; 84], // R (including both bits of each lane), CC, address, VP outputs
    half: [u8; 32], // 64 H registers, two per physical register
}
const EMPTY: Live = Live { word: [0; 84], half: [0; 32] };
impl Live {
    fn merge(&mut self, rhs: &Self) {
        for (x, y) in self.word.iter_mut().zip(rhs.word) {
            *x |= y
        }
        for (x, y) in self.half.iter_mut().zip(rhs.half) {
            *x |= y
        }
    }
    fn read(&mut self, r: Reg, mask: u8) {
        if mask == 0 {
            return;
        }
        if let Some((id, bits)) = physical(r, mask) {
            if matches!(r, Reg::H(_)) { self.half[id] |= bits } else { self.word[id] |= bits }
        }
        if let Reg::Constant(_, i) | Reg::IndexedInput(_, i) = r {
            self.read(Reg::Addr(i / 4), 1 << (i % 4))
        }
    }
    fn write(&mut self, r: Reg, mask: u8, unconditional: bool, bridge: &mut u8) -> u8 {
        let Some((id, bits)) = physical(r, mask) else {
            return 0;
        };
        let h = self.half.get(id).copied().unwrap_or(0);
        let needed = (self.word[id] | h) & bits;
        // Only these stores feed a future read of a different width. Register
        // reuse by an independent definition has already killed that demand.
        *bridge |= bits & if matches!(r, Reg::H(_)) { self.word[id] } else { h };
        if unconditional {
            self.word[id] &= !bits;
            if let Some(old) = self.half.get_mut(id) {
                *old &= !bits
            }
        }
        if let Reg::H(n) = r {
            return needed >> ((n % 2) * 4);
        }
        lanes(needed)
    }
}
fn lanes(bits: u8) -> u8 {
    (0..4).fold(0, |a, i| a | if bits & (3 << (i * 2)) != 0 { 1 << i } else { 0 })
}

/// The data-dependent source components before applying the source swizzle.
fn reads(p: &CgProgram, a: &Action, j: usize) -> u8 {
    use Op::*;
    match a.op {
        Dp2 | Pk2 | Pk16 => 3,
        Dp2a => {
            if j == 2 {
                1
            } else {
                3
            }
        }
        Str | Sfl => 0,
        Refl | Nrm | Exp | Log if a.mask == 8 => 0,
        Dp3 | Refl | Nrm => 7,
        Dph => {
            if j == 0 {
                7
            } else {
                15
            }
        }
        Dp4 | Pk4 | Pkb => 15,
        Dst => a.mask & if j == 0 { 6 } else { 10 },
        Lit | Lif if a.mask & 4 == 0 => u8::from(a.mask & 2 != 0),
        Lit => 11,
        Lif => 9,
        Rcp | Rsq | Ex2 | Lg2 | Sin | Cos | Pow | Exp | Log | Rcc | Up2 | Up4 | Upb | Up16 => 1,
        Div | Divsq if j == 1 => 1,
        Tex | Txd | Txl | Txp | Txb => {
            if j > 0 && a.op != Txd {
                return 1;
            }
            let coords = match p.samplers.iter().find(|s| s.unit == a.unit).map(|s| s.dimension) {
                Some(Dimension::D1) => 1,
                Some(Dimension::D3 | Dimension::Cube) => 7,
                _ => 3,
            };
            if a.op == Txp || a.op == Txl && a.src.len() == 1 { coords | 8 } else { coords }
        }
        _ => a.mask,
    }
}

fn transfer(p: &CgProgram, ins: &mut Instruction, mut live: Live) -> (Live, u8) {
    let pred = ins.pred;
    let mut bridge = 0;
    let mut tests = if ins.flow.is_some() { 15 } else { 0 };
    ins.actions.retain_mut(|a| {
        if pred.test == 0 || a.mask == 0 {
            return false;
        }
        if a.op == Op::Mov
            && !a.sat
            && a.scale == 1.
            && a.precision == 0
            && let [Reg::R(dst)] = a.dst.as_slice()
            && let [Src { reg: Reg::R(src), sw: [0, 1, 2, 3], neg: false, abs: false, precision: 0 }] = a.src.as_slice()
            && dst == src
        {
            return false;
        }
        let mut lanes = 0;
        a.dst.retain(|&d| {
            let needed = live.write(d, a.mask, pred.test == 7, &mut bridge);
            lanes |= needed;
            needed != 0
        });
        a.mask = lanes;
        tests |= lanes;
        lanes != 0
    });
    if pred.test != 7 {
        live.read(Reg::Cc(pred.cc), swizzled(pred.sw, tests));
    }
    if let Some(Flow::Indirect(i)) = ins.flow {
        live.read(Reg::Addr(i / 4), 1 << (i % 4))
    }
    // Both pipes read the old register file, even if one overwrites the
    // other's source. Handle both writes above before adding either read.
    for a in &ins.actions {
        for (j, s) in a.src.iter().enumerate() {
            live.read(s.reg, swizzled(s.sw, reads(p, a, j)));
        }
    }
    (live, bridge)
}
fn swizzled(sw: [usize; 4], m: u8) -> u8 {
    sw.iter().enumerate().fold(0, |acc, (i, k)| acc | (((m >> i) & 1) << k))
}
pub(super) fn outputs(p: &CgProgram, opts: &Options) -> Result<u32> {
    let all = if p.kind() == Kind::Vertex { 0x1ffff } else { 31 };
    let fields = if let Some(m) = opts.outputs {
        m
    } else if opts.precision == Precision::Exact {
        all
    } else if let Control::Fragment(c) = p.control {
        u32::from(p.colour_mask) | if c.depth { outputs::DEPTH } else { 0 }
    } else {
        let mut out = 0;
        for d in p.instructions.iter().flat_map(|i| &i.actions).flat_map(|a| &a.dst) {
            if let Reg::Output(n) = d {
                out |= 1 << n
            }
        }
        if out & outputs::PSZ != 0 {
            out |= outputs::tex(9)
        }
        out.max(1)
    };
    if fields == 0 || fields & !all != 0 {
        return Err(Error("empty or invalid output selection"));
    }
    Ok(fields)
}
pub(super) struct Plan {
    pub code: Vec<Instruction>,
    pub bridges: Vec<u8>,
    pub lookup: Vec<u8>,
    pub init: [u8; 16],
    pub units: u16,
}
pub(super) fn plan(p: &CgProgram, fields: u32, opts: &Options) -> Result<Plan> {
    let mut exit = EMPTY;
    if let Control::Fragment(c) = p.control {
        for i in 0..4 {
            if p.colour_mask as u32 & fields & (1 << i) != 0 {
                exit.read(export(i, c), 15)
            }
        }
        if c.depth && fields & outputs::DEPTH != 0 {
            exit.read(Reg::R(1), 4)
        }
    } else {
        for n in 0..16 {
            if fields & (1 << n) != 0 {
                exit.read(Reg::Output(n), 15)
            }
        }
        if fields & outputs::tex(9) != 0 {
            exit.read(Reg::Output(6), 15)
        }
    }
    let mut result = analyse(p, &p.instructions, opts, exit, false)?;
    if opts.precision == Precision::Fast
        && p.kind() == Kind::Fragment
        && result.units != 0
        && result.code.iter().flat_map(|i| &i.actions).any(|a| a.dst.iter().any(|d| matches!(d, Reg::H(_))))
    {
        // A tiny change in a dependent coordinate can select a completely
        // different texel. Follow only the chains reaching normalised lookups.
        let coords = analyse(p, &result.code, opts, EMPTY, true)?;
        for (m, ins) in result.lookup.iter_mut().zip(coords.code) {
            for a in ins.actions {
                if a.dst.iter().any(|d| matches!(d, Reg::H(_))) {
                    *m |= a.mask
                }
            }
        }
    }
    Ok(result)
}
fn analyse(p: &CgProgram, src: &[Instruction], opts: &Options, exit: Live, lookup: bool) -> Result<Plan> {
    let flow = src.iter().any(|ins| ins.flow.is_some());
    let mut before = vec![EMPTY; src.len() + 1];
    before[src.len()] = exit;
    let mut code = src.to_vec();
    let mut bridges = vec![0; src.len()];
    // Only control-flow programs need a fixed point. Bound work on hostile
    // inputs. Return edges conservatively include every possible caller.
    for pass in 0..=256 {
        if pass == 256 {
            return Err(Error("excessively complex RSX control flow"));
        }
        let mut returns = exit;
        let mut indirect = exit;
        if flow {
            for (pc, i) in src.iter().enumerate() {
                if matches!(i.flow, Some(Flow::Call(_) | Flow::Bit { call: true, .. })) {
                    returns.merge(&before[pc + 1])
                }
                indirect.merge(&before[pc]);
            }
        }
        let mut changed = false;
        for pc in (0..src.len()).rev() {
            let ins = &src[pc];
            let mut after = before[pc + 1];
            if let Some(edge) = ins.flow {
                let mut branch = |target: &Live| {
                    if ins.pred.test == 7 { after = *target } else { after.merge(target) }
                };
                match edge {
                    Flow::Next | Flow::Kill => {}
                    Flow::Jump(t) | Flow::Call(t) => branch(&before[t]),
                    Flow::Return => branch(&returns),
                    Flow::Indirect(_) => branch(&indirect),
                    Flow::Bit { index, sense, target, .. } => {
                        if (opts.branch_bits >> index & 1 != 0) == sense {
                            after = before[target]
                        }
                    }
                    Flow::If(t) => after.merge(&before[t]),
                    Flow::Loop { end, .. } => after.merge(&before[end]),
                    Flow::Again { start } => after.merge(&before[start + 1]),
                }
            }
            if pass != 0 {
                code[pc].clone_from(ins)
            }
            let (mut input, bridge) = transfer(p, &mut code[pc], after);
            if lookup {
                for a in &ins.actions {
                    if a.op.sampled() && p.samplers.iter().any(|s| s.unit == a.unit && s.dimension != Dimension::Rect) {
                        for (j, s) in a.src.iter().enumerate() {
                            input.read(s.reg, swizzled(s.sw, reads(p, a, j)));
                        }
                    }
                }
            }
            bridges[pc] = bridge;
            changed |= input != before[pc];
            before[pc] = input;
        }
        if !flow || !changed {
            break;
        }
    }
    let init = std::array::from_fn(|i| lanes(before[0].word[68 + i]));
    let units = code.iter().flat_map(|i| &i.actions).filter(|a| a.op.sampled()).fold(0, |m, a| m | 1 << a.unit);
    if !flow && !lookup {
        let mut keep = code.iter().map(|ins| !ins.actions.is_empty());
        bridges.retain(|_| keep.next() == Some(true));
        code.retain(|ins| !ins.actions.is_empty());
    }
    Ok(Plan { lookup: vec![0; code.len()], code, bridges, init, units })
}
