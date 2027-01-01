use super::*;
#[path = "../tests/common/asm.rs"]
mod asm;
use asm::*;

fn fragment(mut code: Vec<Slot>) -> CgProgram {
    code.last_mut().unwrap()[0] |= 1;
    CgProgram::parse(&binary(true, &code, None)).unwrap()
}
fn run(p: &CgProgram, v: Vector) -> Vector {
    interp::run(p, &Options::default(), &[v; 16], &[], |_| panic!("unexpected fetch")).unwrap().registers[0]
}
#[test]
fn scales_sign_saturation_and_swizzle() {
    let v = [-2., 1., 0.25, 6.];
    for (scale, factor) in [(0, 1.), (1, 2.), (2, 4.), (3, 8.), (5, 0.5), (6, 0.25), (7, 0.125)] {
        let mut mov = fp(1, 15, V);
        mov[2] |= scale << 28;
        assert_eq!(run(&fragment(vec![mov]), v), v.map(|x| x * factor));
    }
    let mut mov = fp(1, 15, 1 | 0b00_01_10_11 << 9 | 1 << 29 | 1 << 17);
    assert_eq!(run(&fragment(vec![mov]), v), [-6., -0.25, -1., -2.]);
    mov[0] |= 1 << 31;
    assert_eq!(run(&fragment(vec![mov]), v), [0.; 4]);
    let mut clamped = fp(1, 15, V);
    clamped[0] |= 2 << 22;
    assert_eq!(run(&fragment(vec![clamped]), v), [-2., 1., 0.25, 1.9990234]);
}
#[test]
fn patch_table_overrides_multiple_sites_but_keeps_literal() {
    let mov = fp(1, 15, R | 2);
    let mut add = fp(3, 15, R);
    add[2] = R | 2;
    let mut end = add;
    end[0] |= 1;
    let literal = [3f32.to_bits(); 4];
    let mut buf = binary(true, &[mov, literal, add, literal, end, literal], Some((1048, 3256, u32::MAX)));
    word(&mut buf, 84, 128);
    word(&mut buf, 88, 144);
    word(&mut buf, 128, 2f32.to_bits());
    word(&mut buf, 144, 2);
    word(&mut buf, 148, 16);
    word(&mut buf, 152, 80);
    let p = CgProgram::parse(&buf).unwrap();
    assert_eq!(p.parameters()[0].patches, [16, 80]);
    assert_eq!(p.uniforms()[0].default, Some([2., 0., 0., 0.]));
    assert_eq!(p.uniforms()[0].name, "gain");
    let opts = Options { name: "custom".into(), cbuffer_slot: 12, ..Options::default() };
    let source = translate(&p, Target::Hlsl, &opts).unwrap().source;
    assert!(source.contains("register(b12)"));
    assert_eq!(source.matches("custom_u[0]").count(), 2);
    assert_eq!(interp::run(&p, &opts, &[[0.; 4]; 16], &[[4.; 4]], |_| unreachable!()).unwrap().registers[0], [11.; 4]);
    let fast = Options { precision: Precision::Fast, ..opts };
    let hlsl = translate(&p, Target::Hlsl, &fast).unwrap().source;
    let glsl = translate(&p, Target::GlslEs300, &fast).unwrap().source;
    assert!(hlsl.contains("register(b12)"));
    assert!(glsl.contains("uniform vec4 custom_u[1]"));
    assert_eq!(glsl.matches("custom_u[0]").count(), 2);
    word(&mut buf, 152, 32);
    assert!(CgProgram::parse(&buf).is_err());
}
#[test]
fn a_negated_negative_constant_is_no_decrement() {
    let end = [1, 0, 0, 0];
    let p = CgProgram::parse(&binary(true, &[fp(1, 1, R | 2 | 1 << 17), [(-1f32).to_bits(); 4], end], None)).unwrap();
    for target in [Target::Hlsl, Target::GlslEs300] {
        let source =
            translate(&p, target, &Options { precision: Precision::Fast, ..Options::default() }).unwrap().source;
        assert!(source.contains("(-(-1.0))") && !source.contains("--"), "{source}");
    }
}
#[test]
fn overlap_preserves_untouched_bit_patterns() {
    let mut h = fp(1, 1, V);
    h[0] |= 1 << 7;
    let mut h1 = fp(1, 8, V);
    h1[0] |= 1 << 7 | 1 << 1;
    let p = fragment(vec![fp(1, 15, V), h, h1]);
    let v = [1.25, f32::from_bits(0x7fa12345), -0.25, 2.];
    let bits = run(&p, v).map(f32::to_bits);
    assert_eq!(bits, [0x3fa03d00, 0x7fa12345, 0xbe800000, 0x40000000]);
    let p = fragment(vec![fp(1, 15, V), fp(1, 15, R | 256)]);
    assert_eq!(run(&p, [f32::from_bits(0x40003c00), f32::from_bits(0xc000bc00), 0., 0.]), [1., 2., -1., -2.]);
}
#[test]
fn half_subnormals_and_even_ties() {
    let p = fragment(vec![fp(36, 15, V), fp(37, 15, R)]);
    let q = 2f32.powi(-24);
    assert_eq!(run(&p, [q, q / 2., 0., 0.]), [q, 0., q, 0.]);
    let step = 2f32.powi(-10);
    assert_eq!(run(&p, [1. + step * 0.5, 1. + step * 1.5, 0., 0.]), [1., 1. + 2. * step, 1., 1. + 2. * step]);
}
#[test]
fn division_modes_and_special_functions() {
    let p = fragment(vec![fp(58, 15, V)]);
    let v = [0., 1., -1., 2.];
    assert_eq!(run(&p, v), [0.; 4]);
    let native = Options { division: Division::Native, ..Default::default() };
    let out = interp::run(&p, &native, &[v; 16], &[], |_| unreachable!()).unwrap();
    assert!(out.registers[0][0].is_nan());
    assert_eq!(out.registers[0][1], f32::INFINITY);
    assert_eq!(run(&fragment(vec![fp(27, 15, V)]), [-4.; 4]), [0.5; 4]);
    assert!(run(&fragment(vec![fp(29, 15, V)]), [-1.; 4])[0].is_nan());
    let mut sat = fp(29, 15, V);
    sat[0] |= 1 << 31;
    assert_eq!(run(&fragment(vec![sat]), [-1.; 4]), [0.; 4]);
    assert_eq!(run(&fragment(vec![fp(30, 15, V)]), [2., 3., 4., 2.]), [1., 2., 9., 1.]);
}
#[test]
fn predicates_and_control_flow() {
    let v = [2., -3., 4., 1.];
    for (file, data) in cases() {
        let p = CgProgram::parse(&data).unwrap();
        let exec = |v| interp::run(&p, &Options::default(), &[v; 16], &[[5.; 4]], |s| s.coord).unwrap();
        let out = exec(v).registers;
        match file.as_str() {
            "masked.fpo" => assert_eq!(out[0], [1., 0., 1., 0.]),
            "if.fpo" => {
                assert_eq!(out[0], v);
                assert_eq!(exec([-1.; 4]).registers[0], [1.; 4])
            }
            "repeat.fpo" => assert_eq!(out[0], v.map(|x| 4. * x)),
            "nested.fpo" => assert_eq!(out[0], v.map(|x| 3. * x)),
            "call.fpo" => assert_eq!(out[0], v),
            "kill.fpo" => assert!(exec([-1.; 4]).killed),
            "indexed.vpo" => {
                assert_eq!(out[0], [0.; 4]);
                assert_eq!(exec([0.; 4]).registers[0], [5.; 4])
            }
            "branch.vpo" => {
                assert_eq!(out[0], [0.; 4]);
                assert_eq!(out[1], v)
            }
            "fetch.vpo" => assert_eq!(out[0], v),
            "dp2a.fpo" => assert_eq!(out[0], [15.; 4]),
            "pack36.fpo" => assert_eq!(out[0], [2., -3., 2., -3.]),
            _ => {}
        }
    }
    let recursive = fragment(vec![flow(65, 7, 0, 0)]);
    assert!(interp::run(&recursive, &Options::default(), &[v; 16], &[], |_| v).is_err());
}
#[test]
fn dual_issue_reads_before_either_write() {
    let mut set = vp(1, 0, [ATTR; 3], 31);
    set[0] &= !(63 << 15);
    let mut both = vp(21, 2, [ATTR, ATTR, ATTR - 1], 0);
    both[0] &= !(63 << 15 | 1 << 30);
    both[3] |= 15 << 17 | 1;
    let p = CgProgram::parse(&binary(false, &[set, both], None)).unwrap();
    assert_eq!(run(&p, [4.; 4]), [0.25; 4]);
}
#[test]
fn dead_writes_and_untrusted_names() {
    let mut dead = fp(1, 15, V);
    dead[0] |= 57 << 1;
    let p = fragment(vec![dead, fp(32, 15, V)]);
    let src = translate(&p, Target::GlslEs300, &Options::default()).unwrap().source;
    assert!(!src.contains("r57"));
    for s in ["", "gl_thing", "2x", "bad();", "a__b"] {
        let opts = Options { name: s.into(), ..Default::default() };
        assert!(translate(&p, Target::Hlsl, &opts).is_err())
    }
}
#[test]
fn bounds_and_truncation() {
    let mut mov = fp(1, 15, V);
    mov[0] |= 1;
    let data = binary(true, &[mov], None);
    for n in 0..data.len() {
        assert!(CgProgram::parse(&data[..n]).is_err())
    }
    for i in (0..32).step_by(4) {
        let mut corrupt = data.clone();
        word(&mut corrupt, i, u32::MAX);
        assert!(CgProgram::parse(&corrupt).is_err());
    }
    let mut c = fp(1, 15, R | 2);
    c[0] |= 1;
    assert!(CgProgram::parse(&binary(true, &[c], None)).is_err());
    for (_, mut data) in cases() {
        for i in (0..data.len()).step_by(4) {
            let save = data[i..i + 4].to_vec();
            word(&mut data, i, u32::MAX);
            if let Ok(p) = CgProgram::parse(&data) {
                let _ = translate(&p, Target::GlslEs300, &Options::default());
                let _ = translate(&p, Target::Hlsl, &Options { precision: Precision::Fast, ..Default::default() });
                let _ = interp::run(&p, &Options::default(), &[[0.; 4]; 16], &[[0.; 4]], |_| [1.; 4]);
            }
            data[i..i + 4].copy_from_slice(&save);
        }
    }
}

#[test]
fn fast_webs_only_convert_at_a_crossing() {
    assert_eq!(Options::default().precision, Precision::Exact);
    let opts = Options { precision: Precision::Fast, ..Default::default() };
    for (name, bytes) in cases() {
        let p = CgProgram::parse(&bytes).unwrap();
        for target in [Target::Hlsl, Target::GlslEs300] {
            let t = translate(&p, target, &opts).unwrap();
            assert_eq!(
                t.reinterprets,
                matches!(name.as_str(), "alias.fpo" | "half_to_word.fpo" | "predicated_alias.fpo"),
                "{name}"
            );
            let src = t.source;
            assert!(!src.contains(".xxxx.x"), "{name}");
            if name == "reuse.fpo" {
                assert!(src.contains("r0 = h0;"));
                assert!(!src.contains("_pack") && !src.contains("_lookup") && !src.contains("65504"));
                assert!(!src.contains("col1 =") && !src.contains("depth;"));
            }
            if name == "dependent.fpo" {
                assert!(src.contains("h0.xy = rsx_main_lookup(h0).xy;"));
                assert!(!src.contains("_pack"));
            }
        }
    }
}
#[test]
fn selected_fields_prune_producers_and_bindings() {
    let mut fetch = vp(25, 0, [ATTR; 3], 7);
    fetch[3] |= 1;
    let vertex = CgProgram::parse(&binary(false, &[vp(1, 0, [ATTR; 3], 0), fetch], Some((1066, 2048, 0)))).unwrap();
    let mut sample = fp(23, 15, V);
    sample[0] |= 2 << 1 | 1;
    let mut fragment = CgProgram::parse(&binary(true, &[fp(1, 15, V), sample], Some((1066, 2048, 0)))).unwrap();
    fragment.colour_mask = 3;
    for (p, field, dropped) in [(&vertex, outputs::HPOS, "o.tex0"), (&fragment, outputs::colour(0), "o.col1")] {
        for precision in [Precision::Exact, Precision::Fast] {
            let mut opts = Options { precision, ..Default::default() };
            assert_eq!(translate(p, Target::Hlsl, &opts).unwrap().samplers.len(), 1);
            opts.outputs = Some(field);
            for target in [Target::Hlsl, Target::GlslEs300] {
                let t = translate(p, target, &opts).unwrap();
                assert_eq!(t.outputs, field);
                assert!(t.samplers.is_empty());
                assert!(!t.source.contains(dropped));
                assert!(!t.source.contains("_t0"));
            }
            for invalid in [0, 1 << 31] {
                opts.outputs = Some(invalid);
                assert!(translate(p, Target::Hlsl, &opts).is_err())
            }
        }
    }
}
#[test]
fn masked_scalar_uses_only_live_literal() {
    let mut mov = fp(1, 4, R | 2);
    mov[0] |= 1;
    let p = CgProgram::parse(&binary(true, &[mov, [1f32, 2., 3., 4.].map(f32::to_bits)], None)).unwrap();
    let opts = Options { precision: Precision::Fast, ..Default::default() };
    for target in [Target::GlslEs300, Target::Hlsl] {
        let t = translate(&p, target, &opts).unwrap();
        assert!(t.source.contains("r0.z = 3.0;"));
    }
}
