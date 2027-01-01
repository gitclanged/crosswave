//! Execute the translated stage itself. Each vertex invocation writes a different
//! output to a point. Each pixel invocation selects a different MRT by pixel index.
#![cfg(windows)]
mod common;
#[path = "common/scene.rs"]
mod scene;
use crosswave_rsx::*;
use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{Fxc::*, *},
            Direct3D11::*,
            Dxgi::Common::*,
        },
    },
    core::{Interface, PCSTR, s},
};

fn bytes(b: &ID3DBlob) -> &[u8] {
    // SAFETY: the owning blob remains borrowed and unmodified for the returned slice.
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast(), b.GetBufferSize()) }
}
fn compile(src: &str, profile: PCSTR, ieee: bool) -> Vec<u8> {
    let (mut code, mut log) = (None, None);
    // SAFETY: the source spans src.len() accessible bytes, the entry and stage
    // names are static C strings, and the two COM outputs are initialised.
    unsafe {
        D3DCompile(
            src.as_ptr().cast(),
            src.len(),
            PCSTR::null(),
            None,
            None,
            s!("main"),
            profile,
            D3DCOMPILE_ENABLE_STRICTNESS
                | if ieee { D3DCOMPILE_IEEE_STRICTNESS } else { 0 }
                | D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut log),
        )
        .unwrap_or_else(|e| {
            panic!("{e}: {}", log.as_ref().map(|b| String::from_utf8_lossy(bytes(b))).unwrap_or_default())
        });
    }
    bytes(&code.unwrap()).to_vec()
}

fn statistics(p: &CgProgram, opts: &Options) -> (u32, u32) {
    // Direct stage interfaces. The point selection/readback harness adds
    // instructions that a renderer never has to execute.
    let t = translate(p, Target::Hlsl, opts).unwrap();
    let mut decl = String::new();
    let mut body = String::new();
    let (profile, inputs) = if p.kind() == Kind::Vertex {
        body += "rsx_main_out o=rsx_main(attr);";
        for (i, field) in common::OUTPUT.iter().enumerate() {
            if t.outputs >> i & 1 == 0 {
                continue;
            }
            let semantic = if i == 0 { "SV_Position".into() } else { format!("TEXCOORD{i}") };
            decl += &format!("float4 {field}:{semantic};");
            body += &format!("r.{field}=o.{field};");
        }
        (s!("vs_5_0"), "float4 attr[16]:TEXCOORD0")
    } else {
        body += "rsx_main_in v;v.wpos=pos;";
        for (i, field) in common::INPUT.iter().skip(1).enumerate() {
            body += &format!("v.{field}=attr[{i}];")
        }
        body += "rsx_main_out o=rsx_main(v);";
        for i in 0..4 {
            if t.colour_mask >> i & 1 == 0 {
                continue;
            }
            decl += &format!("float4 c{i}:SV_Target{i};");
            body += &format!("r.c{i}=o.col{i};");
        }
        (s!("ps_5_0"), "float4 pos:SV_Position,float4 attr[15]:TEXCOORD0")
    };
    let src =
        format!("{}\nstruct Result {{ {decl} }}; Result main({inputs}) {{ Result r; {body} return r; }}", t.source);
    let bytecode = compile(&src, profile, false);
    let mut ptr = std::ptr::null_mut();
    let mut desc = D3D11_SHADER_DESC::default();
    // SAFETY: D3DReflect receives a valid compiled buffer and an output pointer
    // for the requested COM interface. from_raw consumes that owned reference.
    unsafe {
        D3DReflect(bytecode.as_ptr().cast(), bytecode.len(), &ID3D11ShaderReflection::IID, &mut ptr).unwrap();
        let reflection = ID3D11ShaderReflection::from_raw(ptr);
        reflection.GetDesc(&mut desc).unwrap();
    }
    (desc.InstructionCount, desc.TempRegisterCount)
}

#[test]
fn o3_statistics() {
    let all = common::programs();
    let mut aliases = Vec::new();
    let mut rounded = Vec::new();
    for (file, p) in &all {
        let fast = Options { precision: Precision::Fast, ..Default::default() };
        let t = translate(p, Target::Hlsl, &fast).unwrap();
        if t.reinterprets {
            aliases.push(file)
        }
        if t.source.contains("rsx_main_lookup(") {
            rounded.push(file)
        }
        let stem = std::path::Path::new(file).file_stem().unwrap().to_str().unwrap();
        if !matches!(
            stem,
            "lines1"
                | "LinesController"
                | "back_colours0"
                | "ffd_shader1"
                | "particles_quads"
                | "particles_second"
                | "Gaussian"
                | "GlareSourcePre"
                | "ApplyGlare"
                | "ToneApplyDisplay"
                | "DoubleGaussian"
        ) {
            continue;
        }
        let exact = statistics(p, &Options { outputs: Some(t.outputs), ..Default::default() });
        let full = statistics(p, &fast);
        let selected = if stem == "DoubleGaussian" && p.kind() == Kind::Fragment {
            statistics(p, &Options { outputs: Some(outputs::colour(0)), ..fast })
        } else if p.kind() == Kind::Vertex {
            let fields = match stem {
                "lines1" => outputs::HPOS | outputs::tex(0) | outputs::tex(1),
                "LinesController" => outputs::HPOS | outputs::tex(0) | outputs::tex(2) | outputs::tex(3),
                "particles_second" => t.outputs & !outputs::tex(2),
                _ => t.outputs,
            };
            statistics(p, &Options { outputs: Some(fields), ..fast })
        } else {
            full
        };
        println!("{file} exact={exact:?} fast={full:?} selected={selected:?}");
    }
    println!("{} programs, H/R reinterpretation {aliases:?}, rounded coordinates {rounded:?}", all.len());
}

const SHARED: &str = "struct Link { float4 pos:SV_Position; nointerpolation float4 data:TEXCOORD0; };
cbuffer Inputs:register(b1) { float4 attr[16]; };\n";
fn wrappers(p: &CgProgram, opts: &Options) -> (String, String) {
    let t = translate(p, Target::Hlsl, opts).unwrap();
    let mut vs = String::from(SHARED);
    let mut ps = String::from(SHARED);
    match p.kind() {
        Kind::Fragment => ps += &t.source,
        Kind::Vertex => vs += &t.source,
    }
    vs += "Link main(uint i:SV_VertexID){Link l; l.pos=float4((i+0.5)/8.0-1.0,0.0,0.0,1.0); l.data=0;\n";
    ps += "float4 main(Link l):SV_Target0 {\n";
    if p.kind() == Kind::Vertex {
        vs += "rsx_main_out o=rsx_main(attr);\n";
        for (i, name) in common::OUTPUT.iter().enumerate() {
            if t.outputs >> i & 1 != 0 {
                vs += &format!("if(i=={i}) l.data=o.{name};\n")
            }
        }
        ps += "return l.data; }";
    } else {
        ps += "rsx_main_in v;\n";
        for (i, name) in common::INPUT.iter().enumerate() {
            ps += &format!("v.{name}=attr[{i}];\n")
        }
        ps += "rsx_main_out o=rsx_main(v); uint i=uint(l.pos.x);\n";
        for i in 0..4 {
            if t.outputs >> i & 1 != 0 {
                ps += &format!("if(i=={i}) return o.col{i};\n")
            }
        }
        ps += "return 0; }";
    }
    vs += "return l; }";
    (vs, ps)
}

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
struct Gpu {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    rt: ID3D11Texture2D,
    read: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
}
fn texel(unit: u8, i: usize) -> Vector {
    std::array::from_fn(|k| (((unit as usize * 83 + i * 47 + k * 19) % 227) + 13) as f32 / 256.)
}
// A coarse proxy would hide a one-texel shift in a dependent lookup.
fn dimensions(s: &Sampler) -> (u32, u32) {
    match (s.dimension, s.name.as_str()) {
        (Dimension::D2, "_Encode") => (4096, 1),
        (Dimension::D2, "_Stripes") => (16, 4),
        (Dimension::D2, "_BicubicTable") => (256, 1),
        (Dimension::D2, "_Tex") => (64, 32),
        _ => (4, 4),
    }
}
fn sample(p: &CgProgram, s: interp::Sample) -> Vector {
    let sampler = p.samplers().iter().find(|t| t.unit == s.unit).unwrap();
    let dim = sampler.dimension;
    let (width, height) = dimensions(sampler);
    let coord = |v: f32, size: u32| {
        let factor = if dim == Dimension::Rect { 1. } else { size as f32 };
        (v * factor).floor().clamp(0., (size - 1) as f32) as usize
    };
    let (x, y, z) = (coord(s.coord[0], width), coord(s.coord[1], height), coord(s.coord[2], 4));
    let index = match dim {
        Dimension::D1 => x,
        Dimension::D2 | Dimension::Rect => x + width as usize * y,
        Dimension::D3 => x + 4 * y + 16 * z,
        Dimension::Cube => {
            let [x, y, z, _] = s.coord.map(f32::abs);
            let axis = if x >= y && x >= z {
                0
            } else if y >= z {
                1
            } else {
                2
            };
            2 * axis + usize::from(s.coord[axis] < 0.)
        }
    };
    texel(s.unit, index)
}
fn desc(width: u32, height: u32, bind: D3D11_BIND_FLAG) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BindFlags: bind.0 as u32,
        ..Default::default()
    }
}
impl Gpu {
    fn new() -> Self {
        let (mut device, mut context) = (None, None);
        // SAFETY: all descriptors and output locations are live for their calls.
        // The views and textures have matching formats and are kept alive by COM.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG::default(),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
            let (device, ctx) = (device.unwrap(), context.unwrap());
            let (mut rt, mut read, mut view) = (None, None, None);
            let mut d = desc(16, 1, D3D11_BIND_RENDER_TARGET);
            device.CreateTexture2D(&d, None, Some(&mut rt)).unwrap();
            let rt = rt.unwrap();
            device.CreateRenderTargetView(&rt, None, Some(&mut view)).unwrap();
            d.BindFlags = 0;
            d.Usage = D3D11_USAGE_STAGING;
            d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            device.CreateTexture2D(&d, None, Some(&mut read)).unwrap();
            ctx.OMSetRenderTargets(Some(&[view.clone()]), None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_POINTLIST);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: 16., Height: 1., MaxDepth: 1., ..Default::default() }]));
            let mut sampler = None;
            device
                .CreateSamplerState(
                    &D3D11_SAMPLER_DESC {
                        Filter: D3D11_FILTER_MIN_MAG_MIP_POINT,
                        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                        ComparisonFunc: D3D11_COMPARISON_NEVER,
                        MaxAnisotropy: 1,
                        MaxLOD: f32::MAX,
                        ..Default::default()
                    },
                    Some(&mut sampler),
                )
                .unwrap();
            let states = vec![sampler; 16];
            ctx.PSSetSamplers(0, Some(&states));
            ctx.VSSetSamplers(0, Some(&states));
            Self { device, ctx, rt, read: read.unwrap(), view: view.unwrap() }
        }
    }
    fn bind(&self, p: &CgProgram, opts: &Options) {
        let (vs, ps) = wrappers(p, opts);
        // Exact models NaN propagation. Exercise Fast with ordinary /O3,
        // including the exceptional-input and raw-bit tests below.
        let ieee = opts.precision == Precision::Exact;
        let vs = compile(&vs, s!("vs_5_0"), ieee);
        let ps = compile(&ps, s!("ps_5_0"), ieee);
        let (mut vertex, mut pixel) = (None, None);
        // SAFETY: bytecode comes directly from D3DCompile for the stated stages.
        // Allocate at least one whole 2D surface or 4x4x4 volume. Creation
        // copies the source before returning. Binding retains COM references.
        unsafe {
            self.device.CreateVertexShader(&vs, None, Some(&mut vertex)).unwrap();
            self.device.CreatePixelShader(&ps, None, Some(&mut pixel)).unwrap();
            self.ctx.VSSetShader(vertex.as_ref().unwrap(), None);
            self.ctx.PSSetShader(pixel.as_ref().unwrap(), None);
            for s in p.samplers() {
                let (width, height) = dimensions(s);
                let data: Vec<_> = (0..(width * height).max(64) as usize).map(|i| texel(s.unit, i)).collect();
                let init = D3D11_SUBRESOURCE_DATA {
                    pSysMem: data.as_ptr().cast(),
                    SysMemPitch: width * 16,
                    SysMemSlicePitch: width * height * 16,
                };
                let mut srv = None;
                if s.dimension == Dimension::D1 {
                    let mut tex = None;
                    let d = D3D11_TEXTURE1D_DESC {
                        Width: 4,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: FORMAT,
                        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                        ..Default::default()
                    };
                    self.device.CreateTexture1D(&d, Some(&init), Some(&mut tex)).unwrap();
                    self.device.CreateShaderResourceView(&tex.unwrap(), None, Some(&mut srv)).unwrap();
                } else if s.dimension == Dimension::Cube {
                    // One distinct texel per face, six 1x1 subresources.
                    let mut tex = None;
                    let mut d = desc(1, 1, D3D11_BIND_SHADER_RESOURCE);
                    d.ArraySize = 6;
                    d.MiscFlags = D3D11_RESOURCE_MISC_TEXTURECUBE.0 as u32;
                    let faces: [D3D11_SUBRESOURCE_DATA; 6] = std::array::from_fn(|i| D3D11_SUBRESOURCE_DATA {
                        pSysMem: data[i].as_ptr().cast(),
                        SysMemPitch: 16,
                        SysMemSlicePitch: 16,
                    });
                    self.device.CreateTexture2D(&d, Some(faces.as_ptr()), Some(&mut tex)).unwrap();
                    let cube = D3D11_SHADER_RESOURCE_VIEW_DESC {
                        Format: FORMAT,
                        ViewDimension: D3D_SRV_DIMENSION_TEXTURECUBE,
                        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                            TextureCube: D3D11_TEXCUBE_SRV { MostDetailedMip: 0, MipLevels: 1 },
                        },
                    };
                    self.device.CreateShaderResourceView(&tex.unwrap(), Some(&cube), Some(&mut srv)).unwrap();
                } else if s.dimension == Dimension::D3 {
                    let mut tex = None;
                    let d = D3D11_TEXTURE3D_DESC {
                        Width: 4,
                        Height: 4,
                        Depth: 4,
                        MipLevels: 1,
                        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                        Format: FORMAT,
                        ..Default::default()
                    };
                    self.device.CreateTexture3D(&d, Some(&init), Some(&mut tex)).unwrap();
                    self.device.CreateShaderResourceView(&tex.unwrap(), None, Some(&mut srv)).unwrap();
                } else {
                    assert!(matches!(s.dimension, Dimension::D2 | Dimension::Rect));
                    let mut tex = None;
                    let d = desc(width, height, D3D11_BIND_SHADER_RESOURCE);
                    self.device.CreateTexture2D(&d, Some(&init), Some(&mut tex)).unwrap();
                    self.device.CreateShaderResourceView(&tex.unwrap(), None, Some(&mut srv)).unwrap();
                }
                self.ctx.PSSetShaderResources(s.unit.into(), Some(std::slice::from_ref(&srv)));
                self.ctx.VSSetShaderResources(s.unit.into(), Some(&[srv]));
            }
        }
    }
    fn buffer(&self, vectors: &[Vector]) -> Option<ID3D11Buffer> {
        if vectors.is_empty() {
            return None;
        }
        let d = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of_val(vectors) as u32,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: vectors.as_ptr().cast(), ..Default::default() };
        let mut buf = None;
        // SAFETY: ByteWidth is exactly the supplied slice length in bytes.
        unsafe { self.device.CreateBuffer(&d, Some(&data), Some(&mut buf)).unwrap() }
        buf
    }
    fn draw(&self, v: &interp::Inputs, u: &[Vector]) -> [Vector; 16] {
        let buffers = [self.buffer(u), self.buffer(v)];
        // SAFETY: same-size textures, a single 16-pixel RGBA32F row. Map
        // completes the copy and grants CPU read access until Unmap.
        unsafe {
            self.ctx.VSSetConstantBuffers(0, Some(&buffers));
            self.ctx.PSSetConstantBuffers(0, Some(&buffers));
            self.ctx.ClearRenderTargetView(&self.view, &[-12345.; 4]);
            self.ctx.Draw(16, 0);
            self.ctx.CopyResource(&self.read, &self.rt);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&self.read, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            assert!(map.RowPitch >= 256);
            let row = map.pData.cast::<[Vector; 16]>().read_unaligned();
            self.ctx.Unmap(&self.read, 0);
            row
        }
    }
}

#[test]
fn compare_private() {
    let all = common::programs();
    if all.is_empty() {
        return;
    }
    compare(all, Precision::Exact)
}
#[test]
fn compare_synthetic() {
    compare(common::synthetic(), Precision::Exact)
}
#[test]
fn fast_private() {
    let programs = common::programs();
    if !programs.is_empty() {
        compare(programs, Precision::Fast)
    }
}
#[test]
fn fast_synthetic() {
    compare(common::synthetic(), Precision::Fast)
}

fn compare(all: Vec<(String, CgProgram)>, precision: Precision) {
    let gpu = Gpu::new();
    let opts = Options { precision, ..Default::default() };
    let mut failures = Vec::new();
    let mut scene_seed = 0x23719ee5u32;
    let mut scene_vector = || {
        std::array::from_fn(|_| {
            scene_seed = scene_seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (scene_seed >> 8) as f32 / 16777216.
        })
    };
    let mut seed = 0xa971e73bu32;
    let mut vector = || {
        std::array::from_fn(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            0.05 + 0.9 * (seed >> 8) as f32 / 16777216.
        })
    };
    for (file, p) in all {
        gpu.bind(&p, &opts);
        for real in [false, true] {
            let (mut max, mut max_scaled, mut nonfinite) = (0f32, 0f32, 0);
            let mut over = 0;
            let tolerance = 1. / 1024.;
            let mut detail = String::new();
            let mut exceptional = std::collections::BTreeSet::new();
            for sample_index in 0..32 {
                let (v, u) = if real {
                    scene::inputs(&p, &file, sample_index, &mut scene_vector)
                } else {
                    (std::array::from_fn(|_| vector()), p.uniforms().iter().map(|_| vector()).collect::<Vec<_>>())
                };
                let cpu = interp::run(&p, &opts, &v, &u, |s| sample(&p, s)).unwrap();
                let row = gpu.draw(&v, &u);
                for (i, reg) in row.iter().enumerate() {
                    if p.kind() == Kind::Fragment && (i >= 4 || p.colour_mask() >> i & 1 == 0) {
                        continue;
                    }
                    for (k, &actual) in reg.iter().enumerate() {
                        let expected = cpu.registers[i][k];
                        if !actual.is_finite() || !expected.is_finite() {
                            nonfinite += 1;
                            exceptional.insert(format!("{i}.{k}={expected}"));
                            if actual == expected || actual.is_nan() && expected.is_nan() {
                                continue;
                            }
                            max = f32::INFINITY;
                            max_scaled = max;
                            detail = format!("nonfinite mismatch {sample_index} {i}.{k} {expected} vs {actual}");
                            continue;
                        }
                        let err = (actual - expected).abs();
                        max = max.max(err);
                        let scaled = err / expected.abs().max(1.);
                        if scaled > tolerance {
                            over += 1
                        }
                        if scaled > max_scaled {
                            max_scaled = scaled;
                            detail = format!("sample {sample_index} reg {i}.{k} {expected} vs {actual}");
                        }
                    }
                }
            }
            let range = if real { "scene" } else { "random" };
            println!(
                "{file} {range} max={max:.8e} scaled={max_scaled:.4e} nonfinite={nonfinite} over={over} {detail} {exceptional:?}"
            );
            if max_scaled > tolerance {
                failures.push(format!("{file} {range}"))
            }
        }
    }
    assert!(failures.is_empty(), "diverged: {failures:?}");
}

// Exercise a zero divisor before sampling so that backend-specific NaN
// texture addressing cannot hide a wrong half register or precision clamp.
#[test]
fn native_half_division() {
    use common::asm::*;
    let mut divide = fp(58, 15, V);
    divide[0] |= 1 << 7 | 1 << 22;
    divide[2] = V;
    let mut read = fp(1, 15, R | 256);
    read[0] |= 1;
    let p = CgProgram::parse(&binary(true, &[divide, read], None)).unwrap();
    let v = [[0., 1., -1., 0.]; 16];
    let gpu = Gpu::new();
    for (precision, division) in
        [(Precision::Exact, Division::Zero), (Precision::Exact, Division::Native), (Precision::Fast, Division::Zero)]
    {
        let opts = Options { precision, division, ..Default::default() };
        gpu.bind(&p, &opts);
        let cpu = interp::run(&p, &opts, &v, &[], |_| unreachable!()).unwrap();
        let row = gpu.draw(&v, &[]);
        for (&x, y) in row[0].iter().zip(cpu.registers[0]) {
            assert!(x == y || x.is_nan() && y.is_nan(), "{division:?}: WARP {x:?} vs reference {y:?}")
        }
    }
}

#[test]
fn additive_outputs_stay_finite() {
    let all = common::programs();
    if all.is_empty() {
        return;
    }
    let gpu = Gpu::new();
    let fast = Options { precision: Precision::Fast, ..Default::default() };
    for (name, p) in all {
        let file = std::path::Path::new(&name).file_name().unwrap().to_str().unwrap();
        if p.kind() != Kind::Fragment
            || !(file.starts_with("LinesController") || file.starts_with("particles_") || file == "lines1.fpo")
        {
            continue;
        }
        gpu.bind(&p, &fast);
        for value in [0., -1., f32::MAX, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let row = gpu.draw(&[[value; 4]; 16], &vec![[value; 4]; p.uniforms().len()]);
            for (i, reg) in row.iter().take(4).enumerate() {
                if p.colour_mask() >> i & 1 != 0 {
                    assert!(reg.iter().all(|v| v.is_finite()), "{file} at {value} returned {reg:?}")
                }
            }
        }
        println!("finite additive colour: {file}");
    }
}

#[test]
fn fast_alias_retains_raw_bits() {
    use common::asm::*;
    let mut low = fp(1, 1, V);
    low[0] |= 1 << 7 | 1;
    let p = CgProgram::parse(&binary(true, &[fp(1, 15, V), low], None)).unwrap();
    let gpu = Gpu::new();
    let opts = Options { precision: Precision::Fast, ..Default::default() };
    gpu.bind(&p, &opts);
    let inputs = [[1.25, f32::from_bits(0x7fc0abcd), f32::from_bits(1), -0.]; 16];
    let row = gpu.draw(&inputs, &[]);
    assert_eq!(row[0].map(f32::to_bits), [0x3fa03d00, 0x7fc0abcd, 1, 0x80000000]);
}

#[test]
fn filtered_exports() {
    let programs = common::programs();
    if programs.is_empty() {
        return;
    }
    let gpu = Gpu::new();
    let mut counts = [0; 2];
    for (file, p) in programs {
        let vertex = p.kind() == Kind::Vertex;
        if !vertex && p.colour_mask().count_ones() < 2 {
            continue;
        }
        let mut opts = Options { precision: Precision::Fast, ..Default::default() };
        let fields = translate(&p, Target::Hlsl, &opts).unwrap().outputs;
        let (v, u) = scene::inputs(&p, &file, 1, || [0.23, 0.4, 0.68, 0.82]);
        let cpu = interp::run(&p, &opts, &v, &u, |s| sample(&p, s)).unwrap();
        for (i, expected) in cpu.registers.iter().enumerate() {
            if fields >> i & 1 == 0 || !vertex && i >= 4 {
                continue;
            }
            opts.outputs = Some(1 << i);
            gpu.bind(&p, &opts);
            let row = gpu.draw(&v, &u);
            counts[usize::from(vertex)] += 1;
            for (&x, &y) in row[i].iter().zip(expected) {
                let matches = if x.is_finite() && y.is_finite() {
                    (x - y).abs() <= y.abs().max(1.) / 1024.
                } else {
                    x == y || x.is_nan() && y.is_nan()
                };
                assert!(matches, "{file} output {i} {x} vs {y}")
            }
        }
    }
    println!("matched {} MRT colours and {} physical vertex slots in isolation", counts[0], counts[1]);
}
