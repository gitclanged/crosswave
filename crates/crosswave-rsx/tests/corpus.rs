mod common;
use crosswave_rsx::*;
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn wrapper(p: &CgProgram, opts: &Options) -> String {
    let mut s = String::from("#version 300 es\nprecision highp float;\nprecision highp int;\n");
    let t = translate(p, Target::GlslEs300, opts).unwrap();
    s.push_str(&t.source);
    s.push_str("uniform vec4 data_in[16];\n");
    if p.kind() == Kind::Fragment {
        s.push_str("out vec4 colour; void main(){ rsx_main_in v;\n");
        for (i, k) in common::INPUT.iter().enumerate() {
            s += &format!("v.{k}=data_in[{i}];\n")
        }
        s += "rsx_main_out o=rsx_main(v); colour=vec4(0.0);";
        for i in 0..4 {
            if t.outputs >> i & 1 != 0 {
                s += &format!("colour+=o.col{i};\n")
            }
        }
        s += "}";
    } else {
        s += "void main(){ rsx_main_out o=rsx_main(data_in); gl_Position=vec4(0.0);";
        for (i, k) in common::OUTPUT.iter().copied().chain(["tex9"]).enumerate() {
            if t.outputs >> i & 1 != 0 {
                s += &format!("gl_Position+=o.{k};\n")
            }
        }
        s += "}";
    }
    s
}
#[test]
fn private_programs() {
    let mut all = common::programs();
    all.extend(common::synthetic());
    let mut shaders = Vec::new();
    for (path, p) in &all {
        for precision in [Precision::Exact, Precision::Fast] {
            let opts = Options { precision, ..Default::default() };
            translate(p, Target::Hlsl, &opts).unwrap();
            shaders.push(format!("{precision:?}/{path}\n{}", wrapper(p, &opts)));
        }
        interp::run(p, &Options::default(), &[[0.5; 4]; 16], &vec![[0.5; 4]; p.uniforms().len()], |_| [0.5; 4])
            .unwrap();
    }
    println!("translated {} programs to both targets", shaders.len());
    if std::env::var_os("CROSSWAVE_WEBGL_BROWSER").is_none() {
        eprintln!("WebGL validation skipped: set CROSSWAVE_WEBGL_BROWSER to a Chromium executable");
        return;
    }
    let mut node = Command::new("node").arg("tests/webgl.mjs").stdin(Stdio::piped()).spawn().unwrap();
    node.stdin.take().unwrap().write_all(shaders.join("\0").as_bytes()).unwrap();
    assert!(node.wait().unwrap().success());
}

// Independent invariants of the wave interface to catch a shared decoder error.
#[test]
fn wave_interface() {
    let all = common::programs();
    if all.is_empty() {
        return;
    }
    let find = |name: &str| &all.iter().find(|(f, _)| std::path::Path::new(f).ends_with(name)).unwrap().1;
    let vp = find("lines1.vpo");
    let mut v = [[0.; 4]; 16];
    v[0] = [3., 4., 0., 1.];
    v[8] = [0.25, 0.75, 0., 0.];
    v[9] = [-1., 0., 0., 0.];
    let u: Vec<_> = vp
        .uniforms()
        .iter()
        .map(|u| {
            [match u.name.as_str() {
                "_Fresnel" => 0.25,
                "_Brightness" => 0.75,
                "_MipmapBias" => 2.,
                _ => panic!("unexpected binding"),
            }; 4]
        })
        .collect();
    let o = interp::run(vp, &Options::default(), &v, &u, |_| unreachable!()).unwrap().registers;
    assert_eq!(o[0], v[0]);
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-6, "{a} vs {b}");
    near(o[9][0], 0.6);
    near(o[9][1], 0.8);
    near(o[7][0], 0.25);
    near(o[7][1], 0.24);
    for (actual, expected) in o[8].into_iter().zip([0.06, 0.18, 0.144, 0.75]) {
        near(actual, expected)
    }
    let fp = find("lines1.fpo");
    let u: Vec<_> = fp.uniforms().iter().map(|u| [if u.name == "_Thinness" { 1. } else { 8. }; 4]).collect();
    v[4] = o[7];
    v[5] = o[8];
    for division in [Division::Zero, Division::Native] {
        let opts = Options { division, ..Default::default() };
        let mut stripe = None;
        let out = interp::run(fp, &opts, &v, &u, |sample| {
            if sample.unit == 0 {
                stripe = Some(sample.coord[0])
            }
            [0.5; 4]
        })
        .unwrap();
        assert_eq!(out.registers[0], [0.5; 4]);
        match division {
            Division::Zero => assert_eq!(stripe, Some(0.)),
            Division::Native => assert!(stripe.unwrap().is_nan()),
        }
    }
}
