//! What a front end has to draw, in terms that Direct3D 11 and WebGL 2 share.
//!
//! A front end creates every [`Program`] and [`Texture`] once, then replays the [`Pass`] list of each frame. All the
//! decisions are made on this side, so both front ends show the same picture.
//!
//! Conventions: clip space has y up and z in `-w..=w`, the shader wrappers convert where an API differs. The first row
//! of texture data is at `v = 0`. Uniforms are arrays of four floats.

pub type Vec4 = [f32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// Shader model 5.0.
    Hlsl,
    /// GLSL ES 3.00, for WebGL 2.
    Glsl,
}

/// A linked pair of shaders.
#[derive(Clone, Debug)]
pub struct Program {
    /// For error messages.
    pub name: &'static str,
    pub vertex: String,
    pub fragment: String,
    /// Every uniform array, in the order in which [`Pass::uniforms`] lists their contents.
    pub blocks: Vec<Block>,
    /// Every texture, in the order of [`Pass::textures`].
    pub textures: Vec<TextureSlot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Vertex,
    Fragment,
}

/// One uniform array: a constant buffer in HLSL, a plain array in GLSL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub stage: Stage,
    /// Name in GLSL.
    pub name: String,
    /// Constant buffer slot in HLSL.
    pub slot: u8,
    /// Length in vectors.
    pub len: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureSlot {
    pub stage: Stage,
    /// Name in GLSL.
    pub name: String,
    /// Texture and sampler register in HLSL.
    pub unit: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    R8,
    Rg8,
    Rgba8,
    Rg16F,
    Rgba16F,
    Rgba32F,
}

impl Format {
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::R8 => 1,
            Self::Rg8 => 2,
            Self::Rgba8 | Self::Rg16F => 4,
            Self::Rgba16F => 8,
            Self::Rgba32F => 16,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    Linear,
    /// Linear within and between mip levels.
    Mipmaps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    Clamp,
    Repeat,
    /// Repeats, flipping every other copy.
    Mirror,
}

/// Where a texture's contents come from.
#[derive(Clone, Debug)]
pub enum Source {
    /// Never changes. One entry per mip level, tightly packed.
    Fixed(Vec<Vec<u8>>),
    /// Written by [`Frame::uploads`].
    Uploaded,
    /// Drawn by passes. Each [output](crate::View::output) needs its own.
    Drawn,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Fixed(u32, u32),
    /// As large as the picture, or as its scale says.
    Wave,
    /// For the light that the wave leaves behind. Hardly there while nothing needs it.
    Afterglow,
}

#[derive(Clone, Debug)]
pub struct Texture {
    /// For error messages.
    pub name: &'static str,
    pub size: Size,
    pub format: Format,
    pub filter: Filter,
    pub wrap: Wrap,
    pub source: Source,
}

/// Index into [`Scene::textures`](crate::Scene::textures).
pub type TextureId = usize;
/// Index into [`Scene::programs`](crate::Scene::programs).
pub type ProgramId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// The window or the wallpaper itself.
    Screen,
    Texture(TextureId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Replace,
    /// Source plus destination.
    Add,
}

/// Geometry. Vertex shaders get positions from the vertex number, so no vertex buffers exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// Three vertices that cover the output.
    FullScreen,
    /// A grid of `columns` by `rows` vertices, drawn as indexed triangles. The vertex number is `row * columns + column`.
    Grid { columns: u32, rows: u32 },
    /// `count` instances of a four-vertex strip.
    Quads { count: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub program: ProgramId,
    pub output: Output,
    /// Clears the output to this first. Without it, the old contents stay.
    pub clear: Option<Vec4>,
    pub blend: Blend,
    pub draw: Draw,
    /// Contents of the program's blocks, one after the other.
    pub uniforms: Vec<Vec4>,
    /// What to bind to the program's texture slots.
    pub textures: Vec<TextureId>,
}

/// New contents for a texture with [`Source::Uploaded`].
#[derive(Clone, Debug, PartialEq)]
pub struct Upload {
    pub texture: TextureId,
    /// Whole rows from the top. The rows below keep their contents.
    pub data: Vec<Vec4>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub uploads: Vec<Upload>,
    pub passes: Vec<Pass>,
}
