use crosswave_rsx::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next().ok_or("usage: rsxdump FILE [glsl|hlsl] [exact|fast]")?;
    let program = CgProgram::parse(&std::fs::read(path)?)?;
    let target = match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("glsl") => Target::GlslEs300,
        None | Some("hlsl") => Target::Hlsl,
        _ => return Err("unknown target".into()),
    };
    let precision = match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("fast") => Precision::Fast,
        None | Some("exact") => Precision::Exact,
        _ => return Err("expected fast or exact".into()),
    };
    let t = translate(&program, target, &Options { precision, ..Default::default() })?;
    eprintln!("outputs={:#x}, H/R reinterpretation={}", t.outputs, t.reinterprets);
    eprintln!("{:?}", program.control());
    for param in program.parameters() {
        eprintln!("{param:?}")
    }
    for u in t.uniforms {
        eprintln!("{u:?}")
    }
    for s in t.samplers {
        eprintln!("{s:?}")
    }
    print!("{}", t.source);
    Ok(())
}
