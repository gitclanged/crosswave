//! What OpenGL ES needs to know about a pass list beyond the calls themselves.
use crosswave_scene::pass::{Output, Pass, TextureId};

/// How many grids are worth keeping. With music, the wave and its extra ribbons need different ones in the same image.
pub const GRIDS: usize = 4;

/// Two triangles for each cell of a grid whose vertices are numbered row by row. OpenGL ES 3.0 only promises 16 bits for
/// those numbers at full speed, so `None` for a grid that needs more.
pub fn grid(columns: u32, rows: u32) -> Option<Vec<u16>> {
    if columns < 2 || rows < 2 || columns.checked_mul(rows)? > 1 << 16 {
        return None;
    }
    let mut indices = Vec::with_capacity(((rows - 1) * (columns - 1) * 6) as usize);
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let a = row * columns + column;
            indices.extend([a, a + columns, a + 1, a + 1, a + columns, a + columns + 1].map(|v| v as u16));
        }
    }
    Some(indices)
}

/// Whether the passes read or draw a texture. The light that the wave leaves behind has two large ones, which need no memory
/// while no music plays.
pub fn uses(passes: &[Pass], texture: TextureId) -> bool {
    passes.iter().any(|pass| pass.output == Output::Texture(texture) || pass.textures.contains(&texture))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::Viewport;
    use crosswave_core::{
        clock::LocalTime,
        cover::extract,
        music::Analyser,
        settings::{DESCRIPTORS, Kind, Settings},
    };
    use crosswave_scene::{
        Scene,
        pass::{Draw, Format, Frame, Size, Source, Stage},
    };
    use std::collections::BTreeSet;

    #[test]
    fn a_grid_covers_every_cell_once_and_refuses_numbers_that_do_not_fit() {
        assert_eq!(grid(2, 2), Some(vec![0, 2, 1, 1, 2, 3]));
        let indices = grid(382, 128).unwrap();
        assert_eq!(indices.len(), 381 * 127 * 6);
        assert_eq!(indices.iter().max(), Some(&(382 * 128 - 1)));
        assert!(grid(256, 256).is_some());
        for (columns, rows) in [(257, 256), (1, 128), (128, 0), (u32::MAX, u32::MAX)] {
            assert_eq!(grid(columns, rows), None);
        }
    }

    /// The least that OpenGL ES 3.0 promises. A few uniforms stay free for what a compiler adds.
    const VERTEX_UNIFORMS: usize = 256 - 16;
    const FRAGMENT_UNIFORMS: usize = 224 - 16;
    const TEXTURES: usize = 16;
    const VARYINGS: usize = 15;

    #[test]
    fn every_program_fits_into_any_phone() {
        let Some(scene) = scene() else { return };
        for program in scene.programs() {
            let uniforms = |stage| program.blocks.iter().filter(|b| b.stage == stage).map(|b| b.len).sum::<usize>();
            assert!(uniforms(Stage::Vertex) <= VERTEX_UNIFORMS, "{}", program.name);
            assert!(uniforms(Stage::Fragment) <= FRAGMENT_UNIFORMS, "{}", program.name);
            // The renderer counts through both stages, which is also within the limit for each of them.
            assert!(program.textures.len() <= TEXTURES, "{}", program.name);
            let varyings = program.vertex.lines().filter(|line| line.starts_with("out ")).count();
            assert!((1..=VARYINGS).contains(&varyings), "{}: {varyings}", program.name);
            for (source, fragment) in [(&program.vertex, false), (&program.fragment, true)] {
                assert!(source.starts_with("#version 300 es\n") && source.is_ascii(), "{}", program.name);
                // Highest precision everywhere, or the numbers of the wave would be too coarse on a phone.
                assert!(source.contains("precision highp float;"), "{}", program.name);
                assert!(!source.contains("mediump") && !source.contains("lowp"), "{}", program.name);
                assert_eq!(source.contains("out vec4 color"), fragment, "{}", program.name);
            }
        }
    }

    fn scene() -> Option<Scene> {
        let Some(path) = std::env::var_os("CROSSWAVE_PACK") else {
            eprintln!("Set CROSSWAVE_PACK to test the GLES pass list");
            return None;
        };
        Some(crate::import::load(std::path::Path::new(&path)).unwrap())
    }

    /// Everything that the renderer takes for granted.
    fn check(scene: &Scene, view: &Viewport, frame: &Frame, grids: &mut BTreeSet<(u32, u32)>) {
        for upload in &frame.uploads {
            let texture = &scene.textures()[upload.texture];
            assert_eq!(texture.format, Format::Rgba32F);
            let (width, height) = view.texture_size(texture.size);
            assert!(upload.data.len().is_multiple_of(width as usize));
            assert!(upload.data.len() <= (width * height) as usize, "{}", texture.name);
        }
        for pass in &frame.passes {
            let program = &scene.programs()[pass.program];
            assert_eq!(program.textures.len(), pass.textures.len());
            assert_eq!(program.blocks.iter().map(|b| b.len).sum::<usize>(), pass.uniforms.len());
            assert!(pass.uniforms.as_flattened().iter().all(|v| v.is_finite()), "{}", program.name);
            if let Output::Texture(id) = pass.output {
                // Reading what is being drawn is undefined in OpenGL ES.
                assert!(!pass.textures.contains(&id), "{}", program.name);
                assert!(matches!(scene.textures()[id].source, Source::Drawn));
            }
            if let Draw::Grid { columns, rows } = pass.draw {
                assert!(grid(columns, rows).is_some(), "{columns} x {rows}");
                grids.insert((columns, rows));
            }
        }
        assert!(matches!(frame.passes.last().unwrap().output, Output::Screen));
    }

    #[test]
    fn all_looks_of_the_visualizer_can_be_drawn() {
        let Some(calm) = scene() else { return };
        let (mut grids, mut programs) = (BTreeSet::new(), BTreeSet::new());
        let most = || {
            let mut settings = Settings::default();
            for d in DESCRIPTORS.iter().filter(|d| d.android.is_some() && d.key.starts_with("music_")) {
                if let Kind::Slider { max, .. } = d.kind {
                    settings.set(d.key, &max.to_string()).unwrap();
                }
            }
            settings
        };
        let modes =
            Settings::default().to_text().lines().find(|l| l.contains("supernova")).unwrap().matches(',').count();
        for mode in 0..=modes {
            for (size, own_colours, covers) in
                [((1080, 2400), false, false), ((2400, 1080), true, false), ((1080, 2400), mode % 2 == 0, true)]
            {
                let settings = Settings {
                    music_enabled: true,
                    music_mode: mode,
                    color_mode: usize::from(own_colours),
                    ..if mode == modes { most() } else { Settings::default() }
                };
                let settings = Settings { music_color_source: usize::from(covers), ..settings };
                let view = Viewport::new(&settings, size);
                let mut scene = calm.clone();
                scene.set_settings(&view.settings);
                scene.set_cover(extract(&[200, 20, 30, 255].repeat(64), 8, 8));
                let light: Vec<_> =
                    (0..scene.textures().len()).filter(|&i| scene.textures()[i].size == Size::Afterglow).collect();
                assert_eq!(light.len(), 2);
                let mut analyser = Analyser::default();
                for i in 0..60 * 4 {
                    let beat = (-((i % 30) as f32) / 6.0).exp();
                    let sound =
                        (0..800).map(|s| (0.5 * beat + 0.1) * (s as f32 * (0.012 + 0.07 * (i % 7) as f32)).sin());
                    if i > 2 {
                        analyser.samples(sound.flat_map(|v| [v; 2]), 48_000, 2);
                    }
                    let levels = analyser.follow(1.0 / 60.0, &view.settings);
                    scene.set_sound(levels, &analyser);
                    scene.advance(1.0 / 60.0, LocalTime::new(2027, 1, 1, 9.0));
                    let frame = view.frame(&mut scene);
                    check(&scene, &view, &frame, &mut grids);
                    programs.extend(frame.passes.iter().map(|pass| scene.programs()[pass.program].name));
                    // The renderer may only free these while the scene does not count on them.
                    assert!(scene.has_light(0) || light.iter().all(|&id| !uses(&frame.passes, id)));
                }
            }
        }
        // As many as the renderer keeps.
        assert!(grids.len() > 1 && grids.len() <= GRIDS, "{grids:?}");
        // Everything has had its turn.
        let all: BTreeSet<_> = calm.programs().iter().map(|p| p.name).collect();
        assert_eq!(all.difference(&programs).collect::<Vec<_>>(), Vec::<&&str>::new());
    }
}
