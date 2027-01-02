//! Assembles complete shaders for either language from translated console programs and our own glue.
//!
//! The glue is written once, in the common subset of GLSL and HLSL that the two preludes below set up. It lives in
//! `src/glue/*.glsl`, and each file defines `void shade()`:
//!
//! * A vertex stage reads `vertex_number` and `instance_number`, and writes `position` and the varyings `v0`, `v1`, ...
//! * A fragment stage reads the varyings and `frag_coord`, and writes `color`.
//! * Our own uniforms are `vu[]` and `fu[]`.
//! * Translated programs are the functions `vp()` and `fp()`. `send(result_of_vp)` fills the varyings that the
//!   fragment program uses, and `received()` turns them into the argument of `fp()`.

use std::fmt::Write as _;

use crosswave_rsx::{CgProgram, Control, Options, Precision, Target, Uniform, outputs, translate};

use crate::pass::{Block, Language, Program, Stage, TextureSlot, Vec4};

const HLSL_PRELUDE: &str = "\
#define vec2 float2
#define vec3 float3
#define vec4 float4
#define ivec2 int2
#define mix lerp
#define fract frac
#define inversesqrt rsqrt
#define TEXTURE(name, unit) Texture2D<float4> name##_t : register(t##unit); SamplerState name##_s : register(s##unit);
#define SAMPLE(name, uv) name##_t.Sample(name##_s, uv)
#define SAMPLE_LOD(name, uv, lod) name##_t.SampleLevel(name##_s, uv, lod)
#define FETCH(name, x, y) name##_t.Load(int3(x, y, 0))
#define UNROLL [unroll]
#define LOOP [loop]
float2 target_uv(float2 clip) { return float2(0.5 + 0.5 * clip.x, 0.5 - 0.5 * clip.y); }
";

const GLSL_PRELUDE: &str = "\
#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
#define TEXTURE(name, unit) uniform sampler2D name;
#define SAMPLE(name, uv) texture(name, uv)
#define SAMPLE_LOD(name, uv, lod) textureLod(name, uv, lod)
#define FETCH(name, x, y) texelFetch(name, ivec2(x, y), 0)
#define UNROLL
#define LOOP
vec2 target_uv(vec2 clip) { return 0.5 + 0.5 * clip; }
";

/// Turns the console's clip space into the output's: a 2 x 2 matrix for x and y, and a shift.
const ON_SCREEN: &str = "\
vec4 on_screen(vec4 clip, vec4 turn, vec4 shift) {
    return vec4(dot(turn.xy, clip.xy) + shift.x * clip.w, dot(turn.zw, clip.xy) + shift.y * clip.w, clip.zw);
}
";

/// What a translated fragment program can read besides texture coordinates.
const OTHER_INPUTS: [&str; 5] = ["col0", "col1", "fogc", "reserved14", "facing"];

/// One stage of a program.
pub(crate) struct Part<'a> {
    /// The console's shader, callable as `vp` or `fp`.
    pub console: Option<&'a CgProgram>,
    /// Length of our uniform array.
    pub uniforms: usize,
    /// Our textures, from the first unit that the console's shader leaves free.
    pub textures: &'a [&'static str],
    pub glue: &'a str,
}

/// A program together with the names of the console's uniforms.
#[derive(Debug)]
pub(crate) struct Linked {
    pub program: Program,
    vertex_uniforms: Vec<Uniform>,
    fragment_uniforms: Vec<Uniform>,
}

impl Linked {
    /// Lays the uniforms out for [`Pass::uniforms`](crate::pass::Pass::uniforms). `value` knows the console's by name,
    /// `vu` and `fu` are ours.
    pub fn uniforms(&self, value: impl Fn(&str) -> Option<Vec4>, vu: &[Vec4], fu: &[Vec4]) -> Vec<Vec4> {
        let console = |u: &Uniform| {
            let known = value(&u.name).or(u.default);
            debug_assert!(known.is_some(), "no value for `{}` of `{}`", u.name, self.program.name);
            known.unwrap_or_default()
        };
        let out: Vec<Vec4> = (self.vertex_uniforms.iter().map(console))
            .chain(vu.iter().copied())
            .chain(self.fragment_uniforms.iter().map(console))
            .chain(fu.iter().copied())
            .collect();
        debug_assert_eq!(out.len(), self.program.blocks.iter().map(|b| b.len).sum::<usize>(), "{}", self.program.name);
        out
    }
}

/// Puts a program together. Without a console fragment program, `varyings` vectors go from one stage to the other.
pub(crate) fn link(
    name: &'static str,
    language: Language,
    varyings: usize,
    vertex: &Part<'_>,
    fragment: &Part<'_>,
) -> Result<Linked, crosswave_rsx::Error> {
    let coordinates: Vec<usize> = match fragment.console.map(CgProgram::control) {
        Some(Control::Fragment(control)) => (0..10).filter(|i| control.input_mask >> (14 + i) & 1 == 1).collect(),
        _ => (0..varyings).collect(),
    };
    let mut program =
        Program { name, vertex: String::new(), fragment: String::new(), blocks: Vec::new(), textures: Vec::new() };
    let (source, vertex_uniforms) = stage(&mut program, language, Stage::Vertex, &coordinates, vertex)?;
    program.vertex = source;
    let (source, fragment_uniforms) = stage(&mut program, language, Stage::Fragment, &coordinates, fragment)?;
    program.fragment = source;
    Ok(Linked { program, vertex_uniforms, fragment_uniforms })
}

/// `coordinates` lists the console's texture coordinates that the varyings stand for.
fn stage(
    program: &mut Program,
    language: Language,
    stage: Stage,
    coordinates: &[usize],
    part: &Part<'_>,
) -> Result<(String, Vec<Uniform>), crosswave_rsx::Error> {
    let (function, uniforms) = match stage {
        Stage::Vertex => ("vp", "vu"),
        Stage::Fragment => ("fp", "fu"),
    };
    let varyings = coordinates.len();
    let mut console_uniforms = Vec::new();
    let mut out = String::new();
    let hlsl = language == Language::Hlsl;
    out += if hlsl { HLSL_PRELUDE } else { GLSL_PRELUDE };

    // Inputs and outputs are globals in GLSL. HLSL gets the same names as statics that the entry point copies.
    let direction = match (hlsl, stage) {
        (true, _) => "static",
        (false, Stage::Vertex) => "out",
        (false, Stage::Fragment) => "in",
    };
    for i in 0..varyings {
        let _ = writeln!(out, "{direction} vec4 v{i};");
    }
    out += match (hlsl, stage) {
        (true, Stage::Vertex) => "static vec4 position;\nstatic int vertex_number, instance_number;\n",
        (true, Stage::Fragment) => "static vec4 frag_coord, color;\n",
        (false, Stage::Vertex) => "vec4 position;\nint vertex_number, instance_number;\n",
        (false, Stage::Fragment) => "out vec4 color;\nvec4 frag_coord;\n",
    };

    let mut unit = 0;
    if let Some(console) = part.console {
        let wanted = match stage {
            Stage::Vertex => coordinates.iter().fold(outputs::HPOS, |all, tex| all | outputs::tex(*tex as u8)),
            Stage::Fragment => outputs::colour(0),
        };
        let options = Options {
            name: function.to_owned(),
            precision: Precision::Fast,
            outputs: Some(wanted),
            ..Options::default()
        };
        let target = if hlsl { Target::Hlsl } else { Target::GlslEs300 };
        let translated = translate(console, target, &options)?;
        out += &translated.source;
        if !translated.uniforms.is_empty() {
            let len = translated.uniforms.len();
            program.blocks.push(Block { stage, name: format!("{function}_u"), slot: 0, len });
        }
        for sampler in &translated.samplers {
            let name = format!("{function}_t{}", sampler.unit);
            program.textures.push(TextureSlot { stage, name, unit: sampler.unit });
            unit = unit.max(sampler.unit + 1);
        }
        console_uniforms = translated.uniforms;
        out += &match stage {
            Stage::Vertex => {
                let copies = coordinates.iter().enumerate().map(|(i, tex)| format!("    v{i} = result.tex{tex};\n"));
                format!("void send(vp_out result) {{\n{}}}\n", copies.collect::<String>())
            }
            Stage::Fragment => received(coordinates),
        };
    }
    if part.uniforms > 0 {
        let len = part.uniforms;
        let _ = if hlsl {
            writeln!(out, "cbuffer {uniforms}_buffer : register(b1) {{ vec4 {uniforms}[{len}]; }};")
        } else {
            writeln!(out, "uniform vec4 {uniforms}[{len}];")
        };
        program.blocks.push(Block { stage, name: uniforms.to_owned(), slot: 1, len });
    }
    // Graphics cards take 16 per stage. A damaged program could claim the last ones and leave no room for ours.
    if usize::from(unit) + part.textures.len() > 16 {
        return Err(crosswave_rsx::Error("too many textures"));
    }
    for name in part.textures {
        let _ = writeln!(out, "TEXTURE({name}, {unit})");
        program.textures.push(TextureSlot { stage, name: (*name).to_owned(), unit });
        unit += 1;
    }
    if stage == Stage::Vertex {
        out += ON_SCREEN;
    }
    out += part.glue;

    if hlsl {
        out += "struct Varyings { float4 position : SV_Position;";
        for i in 0..varyings {
            let _ = write!(out, " float4 v{i} : TEXCOORD{i};");
        }
        out += " };\n";
        out += match stage {
            Stage::Vertex => {
                "Varyings main(uint vertex : SV_VertexID, uint instance : SV_InstanceID) {\n    \
                 vertex_number = int(vertex);\n    instance_number = int(instance);\n    shade();\n    Varyings o;\n    \
                 o.position = float4(position.xy, 0.5 * (position.z + position.w), position.w);\n"
            }
            Stage::Fragment => "float4 main(Varyings i) : SV_Target {\n    frag_coord = i.position;\n",
        };
        for i in 0..varyings {
            let _ = match stage {
                Stage::Vertex => writeln!(out, "    o.v{i} = v{i};"),
                Stage::Fragment => writeln!(out, "    v{i} = i.v{i};"),
            };
        }
        out += match stage {
            Stage::Vertex => "    return o;\n}\n",
            Stage::Fragment => "    shade();\n    return color;\n}\n",
        };
    } else {
        out += match stage {
            Stage::Vertex => {
                "void main() {\n    vertex_number = gl_VertexID;\n    instance_number = gl_InstanceID;\n    shade();\n    \
                 gl_Position = position;\n}\n"
            }
            Stage::Fragment => "void main() {\n    frag_coord = gl_FragCoord;\n    shade();\n}\n",
        };
    }
    Ok((out, console_uniforms))
}

/// The function that collects the inputs of a translated fragment program.
fn received(coordinates: &[usize]) -> String {
    let mut out = "fp_in received() {\n    fp_in i;\n    i.wpos = frag_coord;\n".to_owned();
    for name in OTHER_INPUTS {
        let _ = writeln!(out, "    i.{name} = vec4(0.0, 0.0, 0.0, 0.0);");
    }
    for tex in 0..10 {
        let _ = match coordinates.iter().position(|c| *c == tex) {
            Some(i) => writeln!(out, "    i.tex{tex} = v{i};"),
            None => writeln!(out, "    i.tex{tex} = vec4(0.0, 0.0, 0.0, 0.0);"),
        };
    }
    out + "    return i;\n}\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_has_room_for_sixteen_textures() {
        let link = |count: usize| {
            let part = |textures| Part { console: None, uniforms: 0, textures, glue: "" };
            link("test", Language::Hlsl, 0, &part(&[]), &part(&["dust"; 20][..count]))
                .map(|linked| linked.program.textures.len())
        };
        assert_eq!(link(16).unwrap(), 16);
        assert!(link(17).is_err());
    }
}
