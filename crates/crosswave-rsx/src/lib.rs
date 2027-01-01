//! Reader, scalar reference machine and function generator for revision 6 Cg binaries.
//! No file access is needed. Bind one float4 per entry in [Translated::uniforms].
mod decode;
mod emit;
pub mod interp;

pub use emit::translate;
use std::collections::BTreeMap;

pub type Vector = [f32; 4];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fragment,
    Vertex,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Hlsl,
    GlslEs300,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Division {
    /// Ordinary floating-point division, including 0/0.
    Native,
    /// Return zero for a zero divisor in DIV and DIVSQ.
    Zero,
}
/// Translation policy. The reference interpreter always models exact storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Precision {
    /// Preserve binary16 rounding at every H write and all precision modifiers.
    #[default]
    Exact,
    /// Use float temporaries except across bit reinterprets and sensitive lookups.
    Fast,
}

/// Output bits for [Options::outputs]. VP bits 0..15 follow hardware slots.
/// Bit 16 selects TEX9 separately from point size (both read slot 6).
pub mod outputs {
    pub const HPOS: u32 = 1;
    pub const COL0: u32 = 1 << 1;
    pub const COL1: u32 = 1 << 2;
    pub const BCOL0: u32 = 1 << 3;
    pub const BCOL1: u32 = 1 << 4;
    pub const FOG: u32 = 1 << 5;
    pub const PSZ: u32 = 1 << 6;
    pub const fn tex(index: u8) -> u32 {
        if index < 10 { 1 << (7 + index) } else { 0 }
    }
    pub const fn colour(index: u8) -> u32 {
        if index < 4 { 1 << index } else { 0 }
    }
    pub const DEPTH: u32 = 1 << 4;
}
#[derive(Debug, Clone)]
pub struct Options {
    pub precision: Precision,
    /// Select fields with [outputs]. None keeps Exact's original ABI and
    /// returns just the program's written outputs in Fast.
    pub outputs: Option<u32>,
    pub name: String,
    pub cbuffer_slot: u8,
    pub division: Division,
    /// Boolean branch bits for vertex BRB / CLB.
    pub branch_bits: u32,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            precision: Precision::default(),
            outputs: None,
            name: "rsx_main".into(),
            cbuffer_slot: 0,
            division: Division::Zero,
            branch_bits: 0,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Parameter {
    pub name: String,
    pub semantic: String,
    pub cg_type: u32,
    pub resource: u32,
    pub variability: u32,
    pub register: i32,
    pub patches: Vec<u32>,
    pub default: Option<Vector>,
    pub direction: u32,
    pub number: i32,
    pub referenced: bool,
    pub shared: bool,
}
#[derive(Clone, Debug)]
pub struct Uniform {
    pub name: String,
    pub index: usize,
    pub components: u8,
    pub default: Option<Vector>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    D1,
    D2,
    D3,
    Rect,
    Cube,
}
#[derive(Clone, Debug)]
pub struct Sampler {
    pub name: String,
    pub unit: u8,
    pub dimension: Dimension,
}
#[derive(Clone, Debug)]
pub struct Translated {
    pub source: String,
    /// Fields present in the generated output struct (see [outputs]).
    pub outputs: u32,
    /// A live value is read through the other H/R view.
    pub reinterprets: bool,
    pub uniforms: Vec<Uniform>,
    pub samplers: Vec<Sampler>,
    /// Bit i denotes that the i-th colour is returned in col{i}.
    pub colour_mask: u8,
}
#[derive(Clone, Copy, Debug)]
pub struct FragmentControl {
    pub input_mask: u32,
    pub partial_tex_type: u32,
    pub tex_coords: u16,
    pub tex_coords_2d: u16,
    pub tex_coords_centroid: u16,
    pub registers: u8,
    pub export_32_bit: bool,
    pub depth: bool,
    pub kill: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct VertexControl {
    pub instruction_slot: u32,
    pub registers: u32,
    pub input_mask: u32,
    pub output_mask: u32,
    pub clip_mask: u32,
}
#[derive(Clone, Copy, Debug)]
pub enum Control {
    Fragment(FragmentControl),
    Vertex(VertexControl),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub &'static str);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct CgProgram {
    parameters: Vec<Parameter>,
    control: Control,
    words: Vec<[u32; 4]>,
    uniforms: Vec<Uniform>,
    samplers: Vec<Sampler>,
    colour_mask: u8,
    constants: BTreeMap<u32, decode::Reg>,
    instructions: Vec<decode::Instruction>,
}

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn bytes(&self, offset: usize, count: usize) -> Result<&[u8]> {
        self.0.get(offset..).and_then(|s| s.get(..count)).ok_or(Error("Cg offset or length out of bounds"))
    }
    fn word(&self, off: usize) -> Result<u32> {
        Ok(u32::from_be_bytes(self.bytes(off, 4)?.try_into().map_err(|_| Error("short word"))?))
    }
    fn string(&self, off: u32) -> Result<String> {
        if off == 0 {
            return Ok(String::new());
        }
        let bytes = self.0.get(off as usize..).ok_or(Error("invalid string offset"))?;
        let n = bytes.iter().take(1025).position(|&b| b == 0).ok_or(Error("unterminated or long Cg name"))?;
        std::str::from_utf8(&bytes[..n]).map(String::from).map_err(|_| Error("invalid Cg string"))
    }
    fn quad(&self, off: usize) -> Result<[u32; 4]> {
        self.bytes(off, 16)?;
        Ok([self.word(off)?, self.word(off + 4)?, self.word(off + 8)?, self.word(off + 12)?])
    }
}
impl CgProgram {
    pub fn kind(&self) -> Kind {
        match self.control {
            Control::Fragment(_) => Kind::Fragment,
            Control::Vertex(_) => Kind::Vertex,
        }
    }
    pub fn control(&self) -> Control {
        self.control
    }
    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }
    /// Native instruction words, including inline constants, after byte and halfword conversion.
    pub fn microcode(&self) -> &[[u32; 4]] {
        &self.words
    }
    pub fn uniforms(&self) -> &[Uniform] {
        &self.uniforms
    }
    pub fn samplers(&self) -> &[Sampler] {
        &self.samplers
    }
    pub fn colour_mask(&self) -> u8 {
        self.colour_mask
    }
    pub fn parse(data: &[u8]) -> Result<Self> {
        let r = Reader(data);
        let [profile, rev, size, n] = r.quad(0)?;
        if rev != 6 || size as usize != data.len() || size > 16 * 1024 * 1024 || n > 4096 {
            return Err(Error("invalid Cg revision, size or parameter count"));
        }
        let [table, header, length, ucode] = r.quad(16)?.map(|x| x as usize);
        if !length.is_multiple_of(16)
            || length == 0
            || length > 4096 * 16
            || [table, header, ucode].iter().any(|&x| x < 32 || x % 4 != 0)
        {
            return Err(Error("invalid Cg section geometry"));
        }
        r.bytes(table, n as usize * 48)?;
        r.bytes(header, 24)?;
        r.bytes(ucode, length)?;
        if r.word(header)? as usize != length / 16 {
            return Err(Error("instruction slot count mismatch"));
        }
        let control = match profile {
            7004 => Control::Fragment(FragmentControl {
                input_mask: r.word(header + 4)?,
                partial_tex_type: r.word(header + 8)?,
                tex_coords: (r.word(header + 12)? >> 16) as u16,
                tex_coords_2d: r.word(header + 12)? as u16,
                tex_coords_centroid: (r.word(header + 16)? >> 16) as u16,
                registers: data[header + 18],
                export_32_bit: data[header + 19] == 0,
                depth: data[header + 20] != 0,
                kill: data[header + 21] != 0,
            }),
            7003 if length <= 512 * 16 => Control::Vertex(VertexControl {
                instruction_slot: r.word(header + 4)?,
                registers: r.word(header + 8)?,
                input_mask: r.word(header + 12)?,
                output_mask: r.word(header + 16)?,
                clip_mask: r.word(header + 20)?,
            }),
            _ => return Err(Error("unsupported Cg profile or vertex program size")),
        };
        let mut program = Self {
            control,
            parameters: Vec::new(),
            words: Vec::new(),
            uniforms: Vec::new(),
            samplers: Vec::new(),
            colour_mask: 0,
            constants: BTreeMap::new(),
            instructions: Vec::new(),
        };
        for i in (0..length).step_by(16) {
            let mut words = r.quad(ucode + i)?;
            if profile == 7004 {
                words = words.map(|x| x.rotate_left(16))
            }
            program.words.push(words);
        }
        let mut sites = 0;
        for i in 0..n as usize {
            let offset = table + i * 48;
            let [cg_type, resource, variability, reg] = r.quad(offset)?;
            let [name, default, embedded, semantic] = r.quad(offset + 16)?;
            let [direction, number, referenced, shared] = r.quad(offset + 32)?;
            let default = if default != 0 { Some(r.quad(default as usize)?.map(f32::from_bits)) } else { None };
            let mut patches = Vec::new();
            if embedded != 0 {
                let start = embedded as usize;
                let count = r.word(start)? as usize;
                if profile != 7004 || count > length / 16 - sites {
                    return Err(Error("invalid patch list size"));
                }
                sites += count;
                for j in 0..count {
                    let patch = r.word(start + 4 + j * 4)?;
                    if patch % 16 != 0 || patch as usize >= length {
                        return Err(Error("invalid patch offset"));
                    }
                    patches.push(patch);
                }
            }
            let param = Parameter {
                name: r.string(name)?,
                semantic: r.string(semantic)?,
                cg_type,
                resource,
                variability,
                register: reg as i32,
                patches,
                default,
                direction,
                number: number as i32,
                referenced: referenced != 0,
                shared: shared != 0,
            };
            program.bind(&param)?;
            program.parameters.push(param);
        }
        if profile == 7004 && program.colour_mask == 0 {
            program.colour_mask = 1
        }
        program.instructions = decode::decode(&program)?;
        Ok(program)
    }
    fn bind(&mut self, p: &Parameter) -> Result<()> {
        use decode::Reg;
        if !p.referenced && p.patches.is_empty() {
            return Ok(());
        }
        if self.kind() == Kind::Fragment && p.direction == 4098 && (2757..=2760).contains(&p.resource) {
            self.colour_mask |= 1 << (p.resource - 2757);
        }
        if (1065..=1069).contains(&p.cg_type) && (2048..2064).contains(&p.resource) {
            let unit = (p.resource - 2048) as u8;
            let dimension = match p.cg_type {
                1065 => Dimension::D1,
                1066 => Dimension::D2,
                1067 => Dimension::D3,
                1068 => Dimension::Rect,
                _ => Dimension::Cube,
            };
            if self.samplers.iter().any(|s| s.unit == unit) {
                return Err(Error("duplicate texture unit"));
            }
            self.samplers.push(Sampler { name: p.name.clone(), unit, dimension });
            return Ok(());
        }
        if (1049..=1064).contains(&p.cg_type) || (1029..=1044).contains(&p.cg_type) {
            return Ok(());
        } // Matrix rows follow.
        let vertex = self.kind() == Kind::Vertex;
        if vertex {
            if p.resource != 2178 {
                return Ok(());
            }
            if !(0..=467).contains(&p.register) {
                return Err(Error("bad vertex constant register"));
            }
            if p.variability == 4103 {
                self.constants
                    .insert(p.register as u32, Reg::Literal(p.default.ok_or(Error("missing internal constant"))?));
                return Ok(());
            }
        } else if p.patches.is_empty() {
            return Ok(());
        }
        let index = self.uniforms.len();
        let components = match p.cg_type {
            1025..=1028 => (p.cg_type - 1024) as u8,
            1045..=1048 => (p.cg_type - 1044) as u8,
            1090..=1092 => 1,
            _ => 4,
        };
        self.uniforms.push(Uniform { name: p.name.clone(), index, components, default: p.default });
        let register = [p.register as u32];
        for &key in if vertex { &register[..] } else { &p.patches } {
            if self.constants.insert(key, Reg::Uniform(index)).is_some() {
                return Err(Error("ambiguous uniform binding"));
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests;
