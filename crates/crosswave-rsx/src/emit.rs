//! Emit simple straight-line code for the common case. Only programs with
//! real control flow use a bounded program counter and return stack.
use super::{decode::*, *};
use std::collections::BTreeSet;
const LANES: [char; 4] = ['x', 'y', 'z', 'w'];
const INPUTS: [&str; 16] = [
    "wpos",
    "col0",
    "col1",
    "fogc",
    "tex0",
    "tex1",
    "tex2",
    "tex3",
    "tex4",
    "tex5",
    "tex6",
    "tex7",
    "tex8",
    "tex9",
    "reserved14",
    "facing",
];
const OUTPUTS: [&str; 16] = [
    "hpos", "col0", "col1", "bcol0", "bcol1", "fog", "psz", "tex0", "tex1", "tex2", "tex3", "tex4", "tex5", "tex6",
    "tex7", "tex8",
];
fn mask(m: u8) -> String {
    LANES.iter().enumerate().filter_map(|(i, c)| (m >> i & 1 != 0).then_some(*c)).collect()
}
fn sw(s: [usize; 4]) -> String {
    s.map(|i| LANES[i]).into_iter().collect()
}
fn addr(n: u8) -> String {
    format!("a{}.{}", n / 4, LANES[n as usize % 4])
}
fn export(n: usize, ctrl: FragmentControl) -> Reg {
    let r = [0, 2, 3, 4][n];
    if ctrl.export_32_bit { Reg::R(r) } else { Reg::H(r * 2) }
}
// Each bit is one physical 16-bit lane. Mark both halves of an R lane.
fn physical(r: Reg, m: u8) -> Option<(usize, u8)> {
    let id = match r {
        Reg::H(n) => return Some((n as usize / 2, m << ((n % 2) * 4))),
        Reg::R(n) => n as usize,
        Reg::Cc(n) => 64 + n as usize,
        Reg::Addr(n) => 66 + n as usize,
        Reg::Output(n) => 68 + n as usize,
        _ => return None,
    };
    Some((id, (0..4).fold(0, |a, i| a | if m >> i & 1 != 0 { 3 << (2 * i) } else { 0 })))
}
mod fast;
mod live;
struct Writer<'a> {
    hlsl: bool,
    name: &'a str,
    v: &'static str,
    p: &'a CgProgram,
    opts: &'a Options,
    code: String,
    indent: usize,
    packed: BTreeSet<u8>,
    fields: u32,
    fast: bool,
    units: u16,
    finite_colour: bool,
}
impl Writer<'_> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.code.push_str(&"    ".repeat(self.indent));
        self.code.push_str(s.as_ref());
        self.code.push('\n');
    }
    fn rep(&self, x: &str) -> String {
        if self.hlsl { format!("({x}).xxxx") } else { format!("vec4({x})") }
    }
    fn float(&self, x: f32) -> String {
        if x.is_finite() {
            format!("{x:?}")
        } else {
            format!("{}({}u)", if self.hlsl { "asfloat" } else { "uintBitsToFloat" }, x.to_bits())
        }
    }
    fn reg(&self, r: Reg) -> String {
        let name = self.name;
        match r {
            Reg::R(n) if self.packed.contains(&n) => {
                format!("{}(r{n})", if self.hlsl { "asfloat" } else { "uintBitsToFloat" })
            }
            Reg::R(n) => format!("r{n}"),
            Reg::H(n) if self.fast => format!("h{n}"),
            Reg::H(n) => format!("{name}_half4(r{}.{})", n / 2, if n % 2 == 0 { "xy" } else { "zw" }),
            Reg::Literal(x) => format!("{}({})", self.v, x.map(|v| self.float(v)).join(", ")),
            Reg::Uniform(i) => format!("{name}_u[{i}]"),
            Reg::Input(n) if self.p.kind() == Kind::Vertex => format!("v[{n}]"),
            Reg::Input(n) => format!("v.{}", INPUTS[n as usize]),
            Reg::IndexedInput(i, a) => format!("v[clamp({i} + {}, 0, 15)]", addr(a)),
            Reg::Constant(i, a) => format!("{name}_constant({i} + {})", addr(a)),
            Reg::Output(6) if self.fields & outputs::PSZ == 0 => "o.tex9".into(),
            Reg::Output(n) => format!("o.{}", OUTPUTS[n as usize]),
            Reg::Addr(n) => format!("a{n}"),
            Reg::Cc(n) => format!("cc{n}"),
        }
    }
    fn precision(&self, x: String, p: u8) -> String {
        match p {
            1 => format!("{}_limit({x}, -65504.0, 65504.0)", self.name),
            2 => format!("{}_limit({x}, -2.0, 1.9990234375)", self.name),
            3 => format!("{}_limit({x}, -1.0, 1.0)", self.name),
            4 if self.hlsl => format!("saturate({x})"),
            4 => format!("{}_sat({x})", self.name),
            _ => x,
        }
    }
    fn operand(&self, s: &Src) -> String {
        let mut x = self.reg(s.reg);
        if s.sw != [0, 1, 2, 3] {
            x.push('.');
            x.push_str(&sw(s.sw))
        }
        x = self.precision(x, s.precision);
        if s.abs {
            x = format!("abs({x})")
        }
        if s.neg {
            x = format!("(-{x})")
        }
        x
    }
    fn sample_expr(&self, act: &Action, read: impl Fn(usize, u8) -> String) -> String {
        let unit = act.unit;
        let name = self.name;
        let t = format!("{name}_t{unit}");
        let dim = self.p.samplers.iter().find(|s| s.unit == unit).map(|s| s.dimension);
        let coord = |i| {
            let lanes = match dim {
                Some(Dimension::D1) => 1,
                Some(Dimension::D3 | Dimension::Cube) => 7,
                _ => 3,
            };
            let mut x = read(i, lanes);
            if act.op == Op::Txp {
                x = format!("({x} / {})", read(0, 8))
            }
            match dim {
                Some(Dimension::D1) if !self.hlsl => {
                    format!("vec2({x}, {})", if i == 0 { "0.5" } else { "0.0" })
                }
                Some(Dimension::Rect) if self.hlsl => format!("({x} / {name}_size{unit}())"),
                Some(Dimension::Rect) => format!("({x} / vec2(textureSize({t}, 0)))"),
                _ => x,
            }
        };
        let pos = coord(0);
        let (method, gl, args) = match act.op {
            Op::Txl => {
                ("SampleLevel", "textureLod", format!(", {}", if act.src.len() == 1 { read(0, 8) } else { read(1, 1) }))
            }
            Op::Txb => ("SampleBias", "texture", format!(", {}", read(1, 1))),
            Op::Txd => ("SampleGrad", "textureGrad", format!(", {}, {}", coord(1), coord(2))),
            _ => ("Sample", "texture", String::new()),
        };
        if self.hlsl { format!("{t}.{method}({name}_s{unit}, {pos}{args})") } else { format!("{gl}({t}, {pos}{args})") }
    }
    fn expression(&self, act: &Action) -> String {
        use Op::*;
        let op = act.op;
        let [a, b, c]: [String; 3] =
            std::array::from_fn(|i| act.src.get(i).map(|s| self.operand(s)).unwrap_or_default());
        let v = self.v;
        let n = self.name;
        let rep = |x: &str| self.rep(x);
        let pow = |x: &str, y: &str| format!("pow({x}, {y})");
        let mut x = match op {
            Mov => a,
            Mul => format!("({a} * {b})"),
            Add => format!("({a} + {b})"),
            Mad => format!("({a} * {b} + {c})"),
            Dp3 => rep(&format!("dot({a}.xyz, {b}.xyz)")),
            Dp4 => rep(&format!("dot({a}, {b})")),
            Dp2 => rep(&format!("dot({a}.xy, {b}.xy)")),
            Dp2a => rep(&format!("dot({a}.xy, {b}.xy) + {c}.x")),
            Dph => rep(&format!("dot({a}.xyz, {b}.xyz) + {b}.w")),
            Dst => format!("{v}(1.0, {a}.y * {b}.y, {a}.z, {b}.w)"),
            Min | Max => format!("{n}_{op:?}({a}, {b})"),
            Lt | Le | Gt | Ge | Ne | Eq => {
                let (symbol, fun) = match op {
                    Lt => ("<", "lessThan"),
                    Le => ("<=", "lessThanEqual"),
                    Gt => (">", "greaterThan"),
                    Ge => (">=", "greaterThanEqual"),
                    Ne => ("!=", "notEqual"),
                    _ => ("==", "equal"),
                };
                if self.hlsl { format!("float4({a} {symbol} {b})") } else { format!("vec4({fun}({a}, {b}))") }
            }
            Frc => format!("{}({a})", if self.hlsl { "frac" } else { "fract" }),
            Flr | Arl => format!("floor({a})"),
            Ssg => format!("{v}(sign({a}))"),
            Str => rep("1.0"),
            Sfl => rep("0.0"),
            Ddx => format!("{}({a})", if self.hlsl { "ddx" } else { "dFdx" }),
            Ddy => format!("{}({a})", if self.hlsl { "ddy" } else { "dFdy" }),
            Tex | Txp | Txd | Txl | Txb => {
                self.sample_expr(act, |i, m| format!("{}.{}", self.operand(&act.src[i]), mask(m)))
            }
            Rcp => rep(&format!("1.0 / {a}.x")),
            Rsq => rep(&format!("1.0 / sqrt(abs({a}.x))")),
            Rcc => rep(&format!("(({a}.x < 0.0) ? -1.0 : 1.0) * clamp(abs(1.0 / {a}.x), 5.421011e-20, 1.8446744e19)")),
            Ex2 => rep(&format!("exp2({a}.x)")),
            Lg2 => rep(&format!(
                "{a}.x < 0.0 ? {}(0x7fc00000u) : log2({a}.x)",
                if self.hlsl { "asfloat" } else { "uintBitsToFloat" }
            )),
            Exp => format!(
                "{v}(exp2(floor({a}.x)), ({a}.x <= -126.0 || {a}.x >= 128.0) ? 0.0 : {a}.x - floor({a}.x), exp2({a}.x), 1.0)"
            ),
            Log => {
                let l = format!("log2(abs({a}.x))");
                format!(
                    "{v}(floor({l}), ({a}.x == 0.0 || isinf({a}.x)) ? 1.0 : abs({a}.x) / exp2(floor({l})), {l}, 1.0)"
                )
            }
            Lit | Lif => {
                let z = if op == Lit {
                    pow(&format!("max({a}.y, 0.0)"), &format!("clamp({a}.w, -127.99609375, 127.99609375)"))
                } else {
                    format!("exp2({a}.w)")
                };
                format!("{v}(1.0, max({a}.x, 0.0), {a}.x > 0.0 ? {z} : 0.0, 1.0)")
            }
            Lrp => format!("({c} + {a} * ({b} - {c}))"),
            Pow => rep(&pow(&format!("abs({a}.x)"), &format!("{b}.x"))),
            Cos => rep(&format!("cos({a}.x)")),
            Sin => rep(&format!("sin({a}.x)")),
            Refl => format!("{v}(2.0 * dot({a}.xyz, {b}.xyz) * {b}.xyz - {a}.xyz, 1.0)"),
            Nrm => format!("{v}(normalize({a}.xyz), 1.0)"),
            Div | Divsq => {
                let d = if op == Divsq { format!("sqrt(abs({b}.x))") } else { format!("{b}.x") };
                if self.opts.division == Division::Zero {
                    format!("({b}.x == 0.0 ? {} : {a} / {d})", rep("0.0"))
                } else if op == Divsq {
                    format!("{n}_divsq({a}, {d})")
                } else {
                    format!("({a} / {d})")
                }
            }
            Pk2 => rep(&format!("{}({n}_pack({a}.xy))", if self.hlsl { "asfloat" } else { "uintBitsToFloat" })),
            Up2 => format!("{n}_half4({}({a}.xx))", if self.hlsl { "asuint" } else { "floatBitsToUint" }),
            Pk4 | Pkb | Pk16 => rep(&format!("{n}_{op:?}({a})")),
            Up4 | Upb | Up16 => format!("{n}_{op:?}({a}.x)"),
        };
        if act.scale != 1. {
            x = format!("({x} * {:?})", act.scale)
        }
        self.precision(x, if act.sat { 4 } else { act.precision })
    }
}
impl Writer<'_> {
    fn helpers(&mut self, code: &[Instruction], half: bool) {
        let v = self.v;
        let n = self.name;
        let ops = || code.iter().flat_map(|i| &i.actions);
        if !self.fast && ops().any(|a| a.precision != 0 || a.src.iter().any(|s| matches!(s.precision, 1..=3))) {
            // A native clamp can turn 0/0 into its lower bound on D3D11.
            let values = LANES.map(|c| format!("isnan(x.{c}) ? x.{c} : z.{c}")).join(", ");
            self.line(format!(
                "{v} {n}_limit({v} x, float lo, float hi) {{ {v} z = clamp(x, lo, hi); return {v}({values}); }}"
            ));
        }
        if !self.fast && !self.hlsl && ops().any(|a| a.sat || a.src.iter().any(|s| s.precision == 4)) {
            self.line(format!("vec4 {n}_sat(vec4 x) {{ return mix(clamp(x,0.0,1.0),vec4(0.0),isnan(x)); }}"))
        }
        if self.opts.division == Division::Native && ops().any(|a| a.op == Op::Divsq) {
            let values = LANES.map(|c| format!("x.{c} == 0.0 && d == 0.0 ? 0.0 : x.{c}/d")).join(", ");
            self.line(format!("{v} {n}_divsq({v} x, float d) {{ return {v}({values}); }}"));
        }
        for (op, builtin) in [(Op::Min, "min"), (Op::Max, "max")] {
            if !self.fast && ops().any(|a| a.op == op) {
                let values = LANES.map(|c| format!("isnan(x.{c}) ? x.{c} : (isnan(y.{c}) ? y.{c} : z.{c})")).join(", ");
                self.line(format!("{v} {n}_{op:?}({v} x, {v} y) {{ {v} z = {builtin}(x,y); return {v}({values}); }}"))
            }
        }
        if half || ops().any(|a| matches!(a.op, Op::Pk2 | Op::Up2)) {
            if self.hlsl {
                // SM5 f32tof16 truncates. Convert with round-to-nearest-even so
                // partial H writes agree with binary16 packing in GLSL and Rust.
                self.line(format!(
                    "uint {n}_bits(float x) {{
    uint v = asuint(x), s = (v >> 16) & 32768u;
    uint mag = v & 0x7fffffffu, e = mag >> 23;
    if (e >= 143u) return s | (mag > 0x7f800000u ? 0x7e00u : 0x7c00u);
    if (e < 102u) return s;
    uint t = e < 113u ? ((v & 0x7fffffu) | 0x800000u) : (mag - 0x38000000u);
    uint k = e < 113u ? 126u - e : 13u;
    return s | ((t + (1u << (k-1u)) - 1u + ((t >> k) & 1u)) >> k);
}}"
                ));
                self.line(format!("uint {n}_pack(float2 x) {{ return {n}_bits(x.x) | ({n}_bits(x.y) << 16); }}"));
                self.line(format!(
                    "float4 {n}_half4(uint2 t) {{ return f16tof32(uint4(t.x, t.x >> 16, t.y, t.y >> 16)); }}"
                ));
            } else {
                self.line(format!("uint {n}_pack(vec2 x) {{ return packHalf2x16(x); }}"));
                self.line(format!(
                    "vec4 {n}_half4(uvec2 x) {{ return vec4(unpackHalf2x16(x.x), unpackHalf2x16(x.y)); }}"
                ));
            }
        }
        let (uint, float, uv, round) = if self.hlsl {
            ("asuint", "asfloat", "uint4", "round")
        } else {
            ("floatBitsToUint", "uintBitsToFloat", "uvec4", "roundEven")
        };
        for op in [Op::Pk4, Op::Pkb, Op::Pk16, Op::Up4, Op::Upb, Op::Up16] {
            if !ops().any(|a| a.op == op) {
                continue;
            }
            let wide = matches!(op, Op::Pk16 | Op::Up16);
            let max = if wide { 65535 } else { 255 };
            if matches!(op, Op::Pk4 | Op::Pkb | Op::Pk16) {
                let val = if op == Op::Pk4 { "x * 127.0 + 128.0".to_string() } else { format!("x * {max}.0") };
                let bits = if wide { "t.x | (t.y << 16)" } else { "t.x | (t.y << 8) | (t.z << 16) | (t.w << 24)" };
                self.line(format!("float {n}_{op:?}({v} x) {{ {uv} t = {uv}({round}(clamp({val}, 0.0, {max}.0))); return {float}({bits}); }}"));
            } else {
                let shifts = if wide { "0,16,0,16" } else { "0,8,16,24" };
                let scale = if op == Op::Up4 { "(t - 128.0) / 127.0".into() } else { format!("t / {max}.0") };
                let splat = if self.hlsl { ".xxxx" } else { "" };
                self.line(format!("{v} {n}_{op:?}(float x) {{ {v} t = {v}(({uv}({uint}(x){splat}) >> {uv}({shifts})) & {max}u); return {scale}; }}"));
            }
        }
        if ops().flat_map(|a| &a.src).any(|s| matches!(s.reg, Reg::Constant(..))) {
            self.line(format!("{v} {n}_constant(int k) {{"));
            for (&key, &value) in &self.p.constants {
                self.line(format!("    if (k == {key}) return {};", self.reg(value)))
            }
            self.line(format!("    return {};\n}}", self.rep("0.0")));
        }
    }
    fn declarations(&mut self) {
        let n = self.name;
        let v = self.v;
        let len = self.p.uniforms.len();
        if len != 0 {
            self.line(if self.hlsl {
                format!("cbuffer {n}_buffer : register(b{}) {{ float4 {n}_u[{len}]; }};", self.opts.cbuffer_slot)
            } else {
                format!("uniform vec4 {n}_u[{len}];")
            });
        }
        for s in &self.p.samplers {
            if self.units & (1 << s.unit) == 0 {
                continue;
            }
            let unit = s.unit;
            let suffix = match s.dimension {
                Dimension::D1 if self.hlsl => "1D",
                Dimension::D3 => "3D",
                Dimension::Cube => "Cube",
                _ => "2D",
            };
            if self.hlsl {
                self.line(format!("Texture{suffix}<float4> {n}_t{unit} : register(t{unit});"));
                self.line(format!("SamplerState {n}_s{unit} : register(s{unit});"));
                if s.dimension == Dimension::Rect {
                    self.line(format!(
                        "float2 {n}_size{unit}() {{ uint w,h; {n}_t{unit}.GetDimensions(w,h); return float2(w,h); }}"
                    ))
                }
            } else {
                self.line(format!("uniform highp sampler{suffix} {n}_t{unit};"))
            }
        }
        if self.p.kind() == Kind::Fragment {
            self.line(format!("struct {n}_in {{ {v} {}; }};", INPUTS.join(", ")));
            let mut fields = Vec::new();
            for i in 0..4 {
                if self.fields >> i & 1 != 0 {
                    fields.push(format!("{v} col{i};"))
                }
            }
            if self.fields & outputs::DEPTH != 0 {
                fields.push("float depth;".into())
            }
            self.line(format!("struct {n}_out {{ {} }};", fields.join(" ")));
            if self.finite_colour {
                // Keep exceptional inputs out of the additive blend target, even
                // when a full-precision intermediate overflows.
                let value = if self.hlsl {
                    "abs(x) <= 3.402823466e38 ? x : 0.0"
                } else {
                    "mix(mix(x, vec4(0.0), isnan(x)), vec4(0.0), isinf(x))"
                };
                self.line(format!("{v} {n}_colour({v} x) {{ return {value}; }}"))
            }
        } else {
            let fields = OUTPUTS
                .iter()
                .copied()
                .chain(["tex9"])
                .enumerate()
                .filter_map(|(i, k)| (self.fields >> i & 1 != 0).then_some(k))
                .collect::<Vec<_>>();
            self.line(format!("struct {n}_out {{ {v} {}; }};", fields.join(", ")));
        }
    }
    fn store(&mut self, dst: Reg, lanes: u8, rhs: &str, conditional: bool) {
        if let Reg::H(n) = dst {
            for pair in 0..2 {
                let m = lanes >> (2 * pair) & 3;
                if m == 0 {
                    continue;
                }
                let r = format!("r{}.{}", n / 2, LANES[n as usize % 2 * 2 + pair]);
                let fields = ["xy", "zw"][pair];
                let value = format!("{}_pack({rhs}.{fields})", self.name);
                if !conditional && m == 3 {
                    self.line(format!("{r} = {value};"));
                    continue;
                }
                for j in 0..2 {
                    if m >> j & 1 == 0 {
                        continue;
                    }
                    let bitmask = ["0x0000ffffu", "0xffff0000u"][j];
                    let cond = if conditional { format!("if (take.{}) ", LANES[pair * 2 + j]) } else { String::new() };
                    self.line(format!("{cond}{r} = ({r} & ~{bitmask}) | ({value} & {bitmask});"))
                }
            }
            return;
        }
        let (name, converted) = if let Reg::R(n) = dst
            && self.packed.contains(&n)
        {
            (format!("r{n}"), format!("{}({rhs})", if self.hlsl { "asuint" } else { "floatBitsToUint" }))
        } else {
            (self.reg(dst), rhs.to_owned())
        };
        let rhs = &converted;
        let hlsl = self.hlsl;
        let assign = |m: u8| {
            let suffix = if m == 15 { String::new() } else { format!(".{}", mask(m)) };
            let value = if matches!(dst, Reg::Addr(_)) {
                format!("{}(clamp({rhs}, -32768.0, 32767.0)){suffix}", if hlsl { "int4" } else { "ivec4" })
            } else {
                format!("{rhs}{suffix}")
            };
            format!("{name}{suffix} = {value};")
        };
        if conditional {
            for (i, c) in LANES.iter().enumerate() {
                if lanes >> i & 1 != 0 {
                    self.line(format!("if (take.{c}) {}", assign(1 << i)))
                }
            }
        } else {
            self.line(assign(lanes))
        }
    }
    fn instruction(&mut self, i: &Instruction, pc: usize, flow: bool, bridge: u8, lookup: u8) {
        let conditional = i.pred.test != 7;
        let block = flow
            || conditional
            || i.actions.len() > 1
            || i.actions.iter().any(|a| a.dst.len() > 1 || !self.fast && a.dst.iter().any(|r| matches!(r, Reg::H(_))));
        if block {
            self.line(if flow { format!("case {pc}: {{") } else { "{".to_string() });
            self.indent += 1;
        }
        if conditional {
            let symbol = ["", "<", "==", "<=", ">", "!=", ">="][i.pred.test as usize];
            let c = i.pred.cc;
            let bool4 = if self.hlsl { "bool4" } else { "bvec4" };
            let tests = i
                .pred
                .sw
                .map(|k| if symbol.is_empty() { "false".into() } else { format!("cc{c}.{} {symbol} 0.0", LANES[k]) });
            self.line(format!("{bool4} take = {bool4}({});", tests.join(", ")));
        }
        let mut rhs = Vec::new();
        for (j, a) in i.actions.iter().enumerate() {
            let expr = if self.fast { self.fast_expression(a, bridge) } else { self.expression(a) };
            if block {
                let tmp = format!("value{j}");
                let ty = if self.fast { self.ty(a.mask) } else { self.v.to_owned() };
                self.line(format!("{ty} {tmp} = {expr};"));
                rhs.push(tmp);
            } else {
                rhs.push(expr)
            }
        }
        if flow {
            let next = pc + 1;
            let test = if conditional { "any(take)" } else { "true" };
            self.line(format!("pc = {next};"));
            let call = |t: usize| format!("if (sp < 16) {{ stack[sp++] = {next}; pc = {t}; }} else pc = -1;");
            let stmt = match i.flow.unwrap_or(Flow::Next) {
                Flow::Next => String::new(),
                Flow::Kill => format!("if ({test}) discard;"),
                Flow::Jump(t) => format!("if ({test}) pc = {t};"),
                Flow::If(t) => format!("if (!{test}) pc = {t};"),
                Flow::Call(t) => format!("if ({test}) {{ {} }}", call(t)),
                Flow::Indirect(a) => format!("if ({test}) pc = {};", addr(a)),
                Flow::Bit { index, sense, call: c, target: t } => {
                    if (self.opts.branch_bits >> index & 1 != 0) == sense {
                        if c { call(t) } else { format!("pc = {t};") }
                    } else {
                        String::new()
                    }
                }
                Flow::Return => {
                    format!("if ({test}) {{ if (sp > 0) pc = stack[--sp]; else pc = -1; }}")
                }
                Flow::Loop { count, end } => {
                    format!("loop{pc} = {count}; if (!{test} || loop{pc} == 0) pc = {end};")
                }
                Flow::Again { start } => format!("if (--loop{start} > 0) pc = {};", start + 1),
            };
            if !stmt.is_empty() {
                self.line(stmt)
            }
        }
        for (a, r) in i.actions.iter().zip(rhs) {
            for &d in &a.dst {
                if self.fast {
                    self.fast_store(d, a.mask, &r, conditional);
                    if lookup != 0
                        && let Reg::H(h) = d
                    {
                        self.lookup_round(h, lookup, conditional)
                    }
                    self.bridge(d, bridge, conditional)
                } else {
                    self.store(d, a.mask, &r, conditional)
                }
            }
        }
        if flow {
            self.line("break;")
        }
        if block {
            self.indent -= 1;
            self.line("}")
        }
    }
    fn generate(&mut self, plan: &live::Plan) {
        let n = self.name;
        let v = self.v;
        self.declarations();
        let code = &plan.code;
        let flow = code.iter().any(|i| i.flow.is_some());
        let mut regs = BTreeSet::new();
        let mut halves = BTreeSet::new();
        let mut half = self.fast && plan.bridges.iter().any(|m| *m != 0);
        let mut mark = |r| match r {
            Reg::H(i) if self.fast => {
                halves.insert(i);
            }
            Reg::H(i) => {
                half = true;
                regs.insert(i / 2);
                self.packed.insert(i / 2);
            }
            Reg::R(i) => {
                regs.insert(i);
            }
            _ => {}
        };
        for a in code.iter().flat_map(|i| &i.actions) {
            for &r in &a.dst {
                mark(r)
            }
            for s in &a.src {
                mark(s.reg)
            }
        }
        if let Control::Fragment(ctrl) = self.p.control {
            for i in 0..4 {
                if self.fields & u32::from(self.p.colour_mask) & (1 << i) != 0 {
                    mark(export(i, ctrl))
                }
            }
            if ctrl.depth && self.fields & outputs::DEPTH != 0 {
                mark(Reg::R(1))
            }
        }
        self.helpers(code, half);
        if plan.lookup.iter().any(|m| *m != 0) {
            // Quantise just the sensitive lanes to the binary16 grid in float.
            // SM5 f32tof16 truncates, which can bias a point-sampled lookup.
            let round = if self.hlsl { "round" } else { "roundEven" };
            self.line(format!(
                "{v} {n}_lookup({v} x) {{
    {v} scale = exp2(10.0 - floor(log2(max(abs(x), 0.00006103515625))));
    return {round}(x * scale) / scale;
}}"
            ));
        }
        let input = if self.p.kind() == Kind::Fragment { format!("{n}_in v") } else { format!("{v} v[16]") };
        self.line(format!("{n}_out {n}({input}) {{"));
        self.indent = 1;
        self.line(format!("{n}_out o;"));
        let zero = if self.fast && self.hlsl { "0.0".to_string() } else { self.rep("0.0") };
        if self.p.kind() == Kind::Vertex {
            for (i, &m) in plan.init.iter().enumerate() {
                if m == 0 {
                    continue;
                }
                let field = self.reg(Reg::Output(i as u8));
                if m == 15 {
                    self.line(format!("{field} = {zero};"))
                } else {
                    self.line(format!("{field}.{} = {};", mask(m), self.broadcast("0.0".into(), m)))
                }
            }
        }
        for i in halves {
            self.line(format!("{v} h{i} = {zero};"))
        }
        for i in regs {
            if self.packed.contains(&i) {
                let t = if self.hlsl { "uint4" } else { "uvec4" };
                self.line(format!("{t} r{i} = {t}(0u,0u,0u,0u);"))
            } else {
                self.line(format!("{v} r{i} = {zero};"))
            }
        }
        for i in 0..2 {
            if code.iter().any(|a| {
                a.pred.cc == i && a.pred.test != 7
                    || a.actions.iter().flat_map(|o| &o.dst).any(|r| matches!(r,Reg::Cc(n) if *n==i))
            }) {
                self.line(format!("{v} cc{i} = {zero};"))
            }
        }
        if self.p.kind() == Kind::Vertex
            && (flow
                || code.iter().flat_map(|i| &i.actions).any(|a| {
                    a.op == Op::Arl || a.src.iter().any(|s| matches!(s.reg, Reg::Constant(..) | Reg::IndexedInput(..)))
                }))
        {
            let iv = if self.hlsl { "int4" } else { "ivec4" };
            self.line(format!("{iv} a0 = {iv}(0,0,0,0), a1 = {iv}(0,0,0,0);"))
        }
        if flow {
            self.line("int pc = 0, sp = 0; int stack[16];");
            for (i, ins) in code.iter().enumerate() {
                if matches!(ins.flow, Some(Flow::Loop { .. })) {
                    self.line(format!("int loop{i} = 0;"))
                }
            }
            if self.hlsl {
                self.line("[loop]")
            }
            self.line(format!(
                "for (int stepN = 0; stepN < {} && pc >= 0 && pc < {}; ++stepN) {{",
                interp::LIMIT,
                code.len()
            ));
            self.line("    switch (pc) {");
            self.indent += 2;
        }
        for (pc, i) in code.iter().enumerate() {
            self.instruction(i, pc, flow, plan.bridges[pc], plan.lookup[pc])
        }
        if flow {
            self.indent -= 2;
            self.line("    }");
            self.line("}")
        }
        if let Control::Fragment(ctrl) = self.p.control {
            for i in 0..4 {
                if self.fields >> i & 1 == 0 {
                    continue;
                }
                let value = if self.p.colour_mask >> i & 1 != 0 {
                    let value = self.reg(export(i, ctrl));
                    if self.finite_colour { format!("{n}_colour({value})") } else { value }
                } else {
                    zero.clone()
                };
                self.line(format!("o.col{i} = {value};"))
            }
            if self.fields & outputs::DEPTH != 0 {
                if ctrl.depth {
                    self.line(format!("o.depth = {}.z;", self.reg(Reg::R(1))))
                } else {
                    self.line("o.depth = 0.0;")
                }
            }
        } else if self.fields & outputs::tex(9) != 0 && self.fields & outputs::PSZ != 0 {
            self.line("o.tex9 = o.psz;")
        }
        self.line("return o;");
        self.indent = 0;
        self.line("}");
    }
}
/// Returns declarations and a function. GLSL callers supply version and default
/// precision. Choose a non-reserved ASCII identifier, unique in the wrapper.
pub fn translate(p: &CgProgram, target: Target, opts: &Options) -> Result<Translated> {
    let name = &opts.name;
    if name.is_empty()
        || name.len() > 64
        || name.starts_with("gl_")
        || name.contains("__")
        || name.bytes().enumerate().any(|(i, c)| !(c.is_ascii_alphabetic() || c == b'_' || i > 0 && c.is_ascii_digit()))
    {
        return Err(Error("invalid shader name"));
    }
    let hlsl = target == Target::Hlsl;
    if hlsl && opts.cbuffer_slot >= 14 {
        return Err(Error("invalid constant buffer slot"));
    }
    let fields = live::outputs(p, opts)?;
    let plan = live::plan(p, fields, opts)?;
    let fast = opts.precision == Precision::Fast;
    let units = if fast || opts.outputs.is_some() { plan.units } else { u16::MAX };
    // Only programs losing a half store or precision clamp need the extra
    // blend safeguard. Preserve IEEE payloads for pure binary32 programs.
    let reinterprets = plan.bridges.iter().any(|m| *m != 0);
    let finite_colour = fast
        && !reinterprets
        && opts.division == Division::Zero
        && fields & 15 != 0
        && plan.code.iter().flat_map(|i| &i.actions).any(|a| {
            a.precision == 1 || a.src.iter().any(|s| s.precision == 1) || a.dst.iter().any(|d| matches!(d, Reg::H(_)))
        });
    let mut w = Writer {
        fields,
        fast,
        units,
        finite_colour,
        p,
        name,
        opts,
        hlsl,
        v: if hlsl { "float4" } else { "vec4" },
        code: String::new(),
        indent: 0,
        packed: BTreeSet::new(),
    };
    w.generate(&plan);
    Ok(Translated {
        source: w.code,
        outputs: fields,
        reinterprets,
        uniforms: p.uniforms.clone(),
        samplers: p.samplers.iter().filter(|s| units & (1 << s.unit) != 0).cloned().collect(),
        colour_mask: p.colour_mask & fields as u8,
    })
}
