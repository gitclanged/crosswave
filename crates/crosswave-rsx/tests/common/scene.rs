//! Procedural scene-scale stimuli. No files or captured data are embedded.
use crosswave_rsx::*;

fn normal([x, y, z, _]: Vector) -> Vector {
    let (x, y, z) = (2. * x - 1., 2. * y - 1., 2. * z - 1.);
    let l = (x * x + y * y + z * z).sqrt().max(1e-8);
    [x / l, y / l, z / l, 0.]
}
pub fn inputs(
    p: &CgProgram,
    file: &str,
    index: usize,
    mut random: impl FnMut() -> Vector,
) -> (interp::Inputs, Vec<Vector>) {
    let mut v = std::array::from_fn(|_| random());
    let [x, y, z, w] = random();
    let width = 3840.;
    let height = 2160.;
    let pixel = [(x * width).floor() + 0.5, (y * height).floor() + 0.5, z, 1.];
    let uv = [pixel[0] / width, pixel[1] / height, z, w];
    if p.kind() == Kind::Fragment {
        v[0] = pixel;
        v[4] = uv;
        if file.contains("lines1.") {
            v[4][1] = 0.01 + 0.8 * y;
            v[5] = [0.3 * z, 0.2 * x, y * z, w];
        } else if file.contains("particles_") {
            v[6] = [x * 0.3, y * 0.4, 0., 0.];
            v[8] = normal(random());
            v[9] = [4. * x - 2., 2. * y - 1., -1. - 3. * z, 1.];
            v[11] = normal(random());
        } else if file.contains("glutils") {
            for (i, t) in v[4..12].iter_mut().enumerate() {
                let d = (i as f32 + 0.5) / width;
                *t = [uv[0] + d, uv[1], uv[0] - d, uv[1]];
            }
        } else if file.contains("LinesController") {
            v[6] = [0.08 + x, 0.05 + y, 0.25 + z, 1.];
            v[7] = [1. + x, 1. + y, 1. + z, 1.];
        }
    } else {
        v[0] = [2. * x - 1., 2. * y - 1., z, 1.];
        v[8] = uv;
        v[9] = normal(random()).map(|f| f / 256.);
        if file.contains("particles_") {
            v[0] = [4. * x - 2., 2. * y - 1., 1. - 4. * z, w];
            v[8] = [(index & 1) as f32, ((index >> 1) & 1) as f32, 0., 1.];
            let (s, c) = (x * std::f32::consts::PI).sin_cos();
            v[11] = [0., 0., s, c];
        }
    }
    let uniforms = p
        .uniforms()
        .iter()
        .map(|u| {
            let [t, r, g, b] = random();
            let name = u.name.as_str();
            match name {
                "_Time" => [120. * t; 4],
                "_DayTime" => [x; 4],
                "_NightTime" => [1. - x; 4],
                "PI" => [std::f32::consts::PI; 4],
                "_Alpha" => [1.; 4],
                "_Spacing" => [16. + 240. * t; 4],
                "_Thinness" => [if index.is_multiple_of(2) { 1. } else { 0.7 + 0.28 * t }; 4],
                "_Fresnel" => [0.2 + t; 4],
                "_Brightness" => [0.05 + 0.4 * t; 4],
                "_MipmapBias" => [32. + t * 96.; 4],
                "_Eye" => [0., 0., 2., 1.],
                "_Falloff" => [0.05 + t; 4],
                "_ScreenSizeRecip" | "_ScreenDimRcp" | "_ResRecip" | "_Step" | "_Offset" => {
                    [1. / width, 1. / height, 0., 0.]
                }
                "_ScreenOffset" => [0.5, 0.5, 0., 0.],
                "_Exposure" => [0.5 + 1.5 * t; 4],
                "_WhiteSqrRcp" => [0.05 + 0.2 * t; 4],
                "_GlareWeight" => [0.25 * t; 4],
                "_Threshold" => [0.15 + 0.65 * t; 4],
                n if n.starts_with("_Weights") => [0.01 + 0.1 * t; 4],
                "_Color" => [1., 1., 1., 0.],
                "_Glare" => [0.2, 0.3, 0.8, 0.2],
                "_Gamma" => [1. + t; 4],
                "_IridescentExp" => [0.1 + 0.6 * t; 4],
                "_LifeBoundsMin" => [-10., -10., -12., 0.],
                "_LifeBoundsMax" => [10., 10., 7., 0.],
                "_FrontFacingQuaternion" => [0., 0., 0., 1.],
                "_ParticleSize" => [0.015, 0.01, 0.005, 0.],
                "_FocusCurves" => [1., 1.5, 0.925, 0.],
                "_Focus" => [1., 3., 5., 7.],
                "_NearControl" => [0.7, 0.25, 0.5, 0.],
                "_Transparency" => [0.6, 0.7, 0., 0.],
                "_Darkness" => [0.3, 0.9, 0., 0.],
                "_LightPack[0]" => [0., 1., 0.5, 0.8],
                "_LightPack[1]" => [0., 1., 0.2, 4. + 12. * t],
                "_LightPack[2]" => [2., 2., 0.05, 1.],
                "_LightPack[3]" => [0., 1., 1., 0.35],
                n if n.starts_with("_Modelview") || n.starts_with("_MVM[") => {
                    let Some(i) = n
                        .strip_suffix(']')
                        .and_then(|n| n.rsplit_once('['))
                        .and_then(|(_, i)| i.parse::<usize>().ok())
                        .filter(|&i| i < 4)
                    else {
                        return [t, r, g, b];
                    };
                    let mut row = [0.; 4];
                    row[i] = 1.;
                    if i == 2 && n.starts_with("_Modelview") {
                        row[3] = -2.
                    }
                    if n.starts_with("_ModelviewProjection") {
                        match i {
                            0 => row[0] = 1.125,
                            1 => row[1] = 2.,
                            2 => row = [0., 0., -1.01, 1.92],
                            _ => row = [0., 0., -1., 2.],
                        }
                    }
                    row
                }
                _ => [t, r, g, b],
            }
        })
        .collect();
    (v, uniforms)
}
