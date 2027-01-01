//! Float code for the live lanes of each instruction. Form the operand at
//! the consumer's width so swizzles compose before source text is written.
use super::*;

fn suffix(m: u8) -> String {
    if m == 15 { String::new() } else { format!(".{}", mask(m)) }
}
impl Writer<'_> {
    pub(super) fn ty(&self, m: u8) -> String {
        match m.count_ones() {
            1 => "float".into(),
            n => format!("{}{n}", if self.hlsl { "float" } else { "vec" }),
        }
    }
    pub(super) fn broadcast(&self, x: String, m: u8) -> String {
        if m.count_ones() == 1 {
            x
        } else if self.hlsl {
            format!("(({})({x}))", self.ty(m))
        } else {
            format!("{}({x})", self.ty(m))
        }
    }
    fn fast_precision(&self, x: String, precision: u8) -> String {
        match precision {
            2 => format!("clamp({x}, -2.0, 1.9990234375)"),
            3 => format!("clamp({x}, -1.0, 1.0)"),
            4 if self.hlsl => format!("saturate({x})"),
            4 => format!("clamp({x}, 0.0, 1.0)"),
            _ => x,
        }
    }
    fn read(&self, s: &Src, m: u8) -> String {
        let lanes: Vec<_> = (0..4).filter(|i| m >> i & 1 != 0).map(|i| s.sw[i]).collect();
        let mut x = if let Reg::Literal(values) = s.reg {
            let literals: Vec<_> = lanes.iter().map(|&i| self.float(values[i])).collect();
            if literals.iter().all(|x| x == &literals[0]) {
                self.broadcast(literals[0].clone(), m)
            } else {
                format!("{}({})", self.ty(m), literals.join(", "))
            }
        } else {
            let reg = self.reg(s.reg);
            if lanes == [0, 1, 2, 3] {
                reg
            } else {
                format!("{reg}.{}", lanes.iter().map(|&i| LANES[i]).collect::<String>())
            }
        };
        x = self.fast_precision(x, s.precision);
        if s.abs {
            x = format!("abs({x})")
        }
        if s.neg {
            // The inner brackets keep a negative number from turning into `--`.
            x = format!("(-({x}))")
        }
        x
    }
    pub(super) fn fast_expression(&self, act: &Action, bridge: u8) -> String {
        use Op::*;
        let op = act.op;
        let m = act.mask;
        let ty = self.ty(m);
        let n = self.name;
        let v = self.v;
        let read = |i: usize, lanes| self.read(&act.src[i], lanes);
        let splat = |x| self.broadcast(x, m);
        let sub = |x: String| format!("{x}{}", suffix(m));
        let a = || read(0, m);
        let b = || read(1, m);
        let c = || read(2, m);
        let x = || read(0, 1);
        let y = || read(1, 1);
        let dot = |lanes| format!("dot({}, {})", read(0, lanes), read(1, lanes));
        let mut value = match op {
            Mov => a(),
            Mul => format!("{} * {}", a(), b()),
            Add => format!("{} + {}", a(), b()),
            Mad => format!("{} * {} + {}", a(), b(), c()),
            Min | Max => format!("{}({}, {})", if op == Min { "min" } else { "max" }, a(), b()),
            Dp2 => splat(dot(3)),
            Dp3 => splat(dot(7)),
            Dp4 => splat(dot(15)),
            Dp2a => splat(format!("{} + {}", dot(3), read(2, 1))),
            Dph => splat(format!("{} + {}", dot(7), read(1, 8))),
            Dst => sub(format!("{v}(1.0, {} * {}, {}, {})", read(0, 2), read(1, 2), read(0, 4), read(1, 8))),
            Lt | Le | Gt | Ge | Ne | Eq => {
                let (symbol, fun) = match op {
                    Lt => ("<", "lessThan"),
                    Le => ("<=", "lessThanEqual"),
                    Gt => (">", "greaterThan"),
                    Ge => (">=", "greaterThanEqual"),
                    Ne => ("!=", "notEqual"),
                    _ => ("==", "equal"),
                };
                if self.hlsl || m.count_ones() == 1 {
                    format!("{ty}({} {symbol} {})", a(), b())
                } else {
                    format!("{ty}({fun}({}, {}))", a(), b())
                }
            }
            Frc => format!("{}({})", if self.hlsl { "frac" } else { "fract" }, a()),
            Flr | Arl => format!("floor({})", a()),
            Ssg => format!("sign({})", a()),
            Str => splat("1.0".into()),
            Sfl => splat("0.0".into()),
            Ddx => format!("{}({})", if self.hlsl { "ddx" } else { "dFdx" }, a()),
            Ddy => format!("{}({})", if self.hlsl { "ddy" } else { "dFdy" }, a()),
            Tex | Txp | Txd | Txl | Txb => sub(self.sample_expr(act, read)),
            Rcp => splat(format!("1.0 / {}", x())),
            Rsq => splat(format!("1.0 / sqrt(abs({}))", x())),
            Rcc => {
                splat(format!("({} < 0.0 ? -1.0 : 1.0) * clamp(abs(1.0 / {}), 5.421011e-20, 1.8446744e19)", x(), x()))
            }
            Ex2 => splat(format!("exp2({})", x())),
            Lg2 if act.src[0].abs && !act.src[0].neg => splat(format!("log2({})", x())),
            Lg2 => splat(format!(
                "{} < 0.0 ? {}(0x7fc00000u) : log2({})",
                x(),
                if self.hlsl { "asfloat" } else { "uintBitsToFloat" },
                x()
            )),
            Exp => {
                let x = x();
                sub(format!(
                    "{v}(exp2(floor({x})), ({x} <= -126.0 || {x} >= 128.0) ? 0.0 : {x} - floor({x}), exp2({x}), 1.0)"
                ))
            }
            Log => {
                let x = x();
                let l = format!("log2(abs({x}))");
                sub(format!(
                    "{v}(floor({l}), ({x} == 0.0 || isinf({x})) ? 1.0 : abs({x}) / exp2(floor({l})), {l}, 1.0)"
                ))
            }
            Lit | Lif => {
                let z = if op == Lit {
                    format!("pow(max({}, 0.0), clamp({}, -127.99609375, 127.99609375))", read(0, 2), read(0, 8))
                } else {
                    format!("exp2({})", read(0, 8))
                };
                sub(format!("{v}(1.0, max({}, 0.0), {} > 0.0 ? {z} : 0.0, 1.0)", x(), x()))
            }
            Lrp => format!("{} + {} * ({} - {})", c(), a(), b(), c()),
            Pow => splat(format!("pow(abs({}), {})", x(), y())),
            Sin | Cos => splat(format!("{}({})", if op == Sin { "sin" } else { "cos" }, x())),
            Nrm => sub(format!("{v}(normalize({}), 1.0)", read(0, 7))),
            Refl => sub(format!("{v}(2.0 * {} * {} - {}, 1.0)", dot(7), read(1, 7), read(0, 7))),
            Div | Divsq => {
                let d = if op == Divsq { format!("sqrt(abs({}))", y()) } else { y() };
                if self.opts.division == Division::Zero {
                    format!("({} == 0.0 ? {} : {} / {d})", y(), splat("0.0".into()), a())
                } else if op == Divsq {
                    sub(format!("{n}_divsq({}, {d})", read(0, 15)))
                } else {
                    format!("{} / {d}", a())
                }
            }
            Pk2 => {
                splat(format!("{}({n}_pack({}))", if self.hlsl { "asfloat" } else { "uintBitsToFloat" }, read(0, 3)))
            }
            Up2 => sub(format!(
                "{n}_half4({}({}))",
                if self.hlsl { "asuint" } else { "floatBitsToUint" },
                self.broadcast(x(), 3)
            )),
            Pk4 | Pkb | Pk16 => splat(format!("{n}_{op:?}({})", read(0, 15))),
            Up4 | Upb | Up16 => sub(format!("{n}_{op:?}({})", x())),
        };
        if act.scale != 1. {
            value = format!("({value}) * {:?}", act.scale)
        }
        if bridge != 0 && !act.sat && act.precision == 1 {
            // A bit consumer observes the encoded exponent, including overflow.
            return format!("clamp({value}, -65504.0, 65504.0)");
        }
        self.fast_precision(value, if act.sat { 4 } else { act.precision })
    }

    // Even when the hardware mask is sparse (e.g. yw), the right hand side
    // and any dual-issue snapshot contain only the live values (here xy).
    pub(super) fn fast_store(&mut self, dst: Reg, lanes: u8, rhs: &str, conditional: bool) {
        let name = self.reg(dst);
        let hlsl = self.hlsl;
        let assign = |m: u8, x: &str| {
            let post = suffix(m);
            if matches!(dst, Reg::Addr(_)) {
                let ty = match m.count_ones() {
                    1 => "int".into(),
                    n => format!("{}{n}", if hlsl { "int" } else { "ivec" }),
                };
                format!("{name}{post} = {ty}(clamp({x}, -32768.0, 32767.0));")
            } else {
                format!("{name}{post} = {x};")
            }
        };
        if conditional {
            let mut k = 0;
            for (i, c) in LANES.iter().enumerate() {
                if lanes >> i & 1 == 0 {
                    continue;
                }
                let x = if lanes.count_ones() == 1 { rhs.to_owned() } else { format!("{rhs}.{}", LANES[k]) };
                self.line(format!("if (take.{c}) {}", assign(1 << i, &x)));
                k += 1;
            }
        } else {
            self.line(assign(lanes, rhs))
        }
    }

    pub(super) fn lookup_round(&mut self, h: u8, lanes: u8, conditional: bool) {
        let round = format!("{}_lookup(h{h})", self.name);
        if conditional {
            for (i, c) in LANES.iter().enumerate() {
                if lanes >> i & 1 != 0 {
                    self.line(format!("if (take.{c}) h{h}.{c} = {round}.{c};"))
                }
            }
        } else {
            let post = suffix(lanes);
            self.line(format!("h{h}{post} = {round}{post};"))
        }
    }

    // The two float files are independent until a reaching definition has
    // consumers in the opposite view. Copy only the crossing physical bits.
    pub(super) fn bridge(&mut self, dst: Reg, bits: u8, conditional: bool) {
        if bits == 0 {
            return;
        }
        let n = self.name;
        let (uint, float) = if self.hlsl { ("asuint", "asfloat") } else { ("floatBitsToUint", "uintBitsToFloat") };
        for (i, lane) in LANES.iter().enumerate() {
            let mask = (bits >> (2 * i)) & 3;
            if mask == 0 {
                continue;
            }
            let hbase = i % 2 * 2;
            match dst {
                Reg::R(r) => {
                    let h = 2 * r + i as u8 / 2;
                    let xy = if i < 2 { "xy" } else { "zw" };
                    let members = super::mask(mask << hbase);
                    let cond = if conditional { format!("if (take.{lane}) ") } else { String::new() };
                    self.line(format!("{cond}h{h}.{members} = {n}_half4({uint}(r{r}.{xy})).{members};"));
                }
                Reg::H(h) => {
                    if i / 2 != h as usize % 2 {
                        continue;
                    }
                    let r = format!("r{}.{lane}", h / 2);
                    let xy = if hbase == 0 { "xy" } else { "zw" };
                    let pair = format!("{n}_pack(h{h}.{xy})");
                    if mask == 3 && !conditional {
                        self.line(format!("{r} = {float}({pair});"));
                    } else {
                        for j in 0..2 {
                            if mask >> j & 1 == 0 {
                                continue;
                            }
                            let cond =
                                if conditional { format!("if (take.{}) ", LANES[hbase + j]) } else { String::new() };
                            let keep = ["0xffff0000u", "0x0000ffffu"][j];
                            self.line(format!("{cond}{r} = {float}(({uint}({r}) & {keep}) | ({pair} & ~{keep}));"));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}
