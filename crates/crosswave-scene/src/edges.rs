//! The colours at the top and the bottom of the background, without a graphics card. A phone fits the colours of its own
//! buttons and text to them.

use crosswave_core::params::Look;
use crosswave_core::settings::{Rgb, Settings};
use crosswave_rsx::{CgProgram, Options, Vector, interp};

use crate::background::{self, Moment};
use crate::pass::{Size, Source, Texture, Vec4};
use crate::textures::MONTHS;

/// The sides of the pictures are darker than their middle, so a single place would not do.
const COLUMNS: usize = 8;

/// The pictures of the months belong to the front end, which may be their only owner. These colours are all that stays here.
pub(crate) struct Edges {
    program: CgProgram,
    /// The lowest and the highest eighth of each picture, in the order of the textures.
    pictures: Vec<[[Vec4; COLUMNS]; 2]>,
}

/// The mean of each column in a band of a picture.
fn columns(pixels: &[[u8; 4]], width: usize) -> [Vec4; COLUMNS] {
    let mut sums = [[0.0; 4]; COLUMNS];
    for (i, pixel) in pixels.iter().enumerate() {
        let sum = &mut sums[i % width * COLUMNS / width];
        *sum = std::array::from_fn(|k| sum[k] + f32::from(pixel[k]) / 255.0);
    }
    sums.map(|sum| sum.map(|v| v * COLUMNS as f32 / pixels.len() as f32))
}

impl Edges {
    /// `program`: the console's for the background. `pictures`: January to December by day, then by night.
    pub fn new(program: CgProgram, pictures: &[Texture]) -> Self {
        let pictures = pictures.iter().map(|texture| {
            let (Source::Fixed(levels), Size::Fixed(width, height)) = (&texture.source, texture.size) else {
                return Default::default();
            };
            let pixels = levels[0].as_chunks().0;
            let band = width as usize * (height as usize / 8).max(1);
            // The first row belongs at the bottom.
            [&pixels[..band], &pixels[pixels.len() - band..]].map(|part| columns(part, width as usize))
        });
        Self { program, pictures: pictures.collect() }
    }

    /// The month's colours at the top and the bottom, as the screen shows them.
    pub fn colours(&self, settings: &Settings, look: &Look, moment: Moment, crop: f32) -> [Rgb; 2] {
        let values = background::uniforms(&look.sky, moment);
        let uniforms: Vec<Vector> = (self.program.uniforms().iter())
            .map(|u| values.iter().find(|(name, _)| *name == u.name).map(|(_, v)| [*v, 0.0, 0.0, 0.0]).or(u.default))
            .map(Option::unwrap_or_default)
            .collect();
        let (this, next) = (moment.season as usize % MONTHS, (moment.season as usize + 1) % MONTHS);
        let pictures = [this, next, MONTHS + this, MONTHS + next];
        let sky = &look.sky;
        let (low, high) = ([sky.r2, sky.g2, sky.b2], [sky.r1, sky.g1, sky.b1]);
        let matrix = background::color_matrix(settings);
        let shown = |edge: usize, column: usize| -> [f32; 3] {
            let (across, up) = ((column as f32 + 0.5) / COLUMNS as f32, (1.0 + 14.0 * edge as f32) / 16.0);
            let picture = |sample: interp::Sample| {
                let slot = self.program.samplers().iter().position(|s| s.unit == sample.unit).unwrap_or(0);
                self.pictures[pictures[slot % pictures.len()]][edge][column]
            };
            let result =
                interp::run(&self.program, &Options::default(), &[[across, up, up, 0.0]; 16], &uniforms, picture);
            let own = result.map(|out| out.registers[0]).unwrap_or_default();
            // From here on as in `glue/background.frag.glsl` and `glue/tone.glsl`.
            let light: [f32; 3] = std::array::from_fn(|k| (own[k] * (low[k] + up * (high[k] - low[k]))).max(0.0));
            matrix.map(|row| {
                let light = (0..3).map(|k| row[k] * light[k]).sum::<f32>();
                let exposed = (light - 0.0625).max(0.0) * (128.0 / 127.0) * look.hdr.exposure;
                (exposed * (1.0 + exposed / look.hdr.white_level.powi(2)) / (1.0 + exposed)).min(1.0)
            })
        };
        // As in the background pass, keep the middle of the picture. Count a partly visible
        // column in proportion to its width so the phone's colors also change smoothly.
        let inset = crop * COLUMNS as f32 * 0.5;
        let weights: [_; COLUMNS] = std::array::from_fn(|i| ((i + 1).min(COLUMNS - i) as f32 - inset).clamp(0.0, 1.0));
        let width = weights.iter().sum::<f32>().max(f32::EPSILON);
        [1, 0].map(|edge| {
            let all: [_; COLUMNS] = std::array::from_fn(|column| shown(edge, column));
            Rgb(std::array::from_fn(|k| all.iter().zip(weights).map(|(color, w)| color[k] * w).sum::<f32>() / width))
        })
    }
}
