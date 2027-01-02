//! The Windows desktop is in pixels. The picture and the space hidden by bezels are in millimetres.
use crate::settings::Settings;

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub origin: [i32; 2],
    pub pixels: [u32; 2],
    /// As reported by the display, possibly before rotation.
    pub mm: [u32; 2],
    pub dpi: u32,
}

impl Monitor {
    pub fn density(self) -> f32 {
        let [w, h] = self.pixels.map(|v| v.max(1) as f32);
        let [mut x, mut y] = self.mm.map(|v| v as f32);
        if (w < h) != (x < y) {
            (x, y) = (y, x);
        }
        let diagonal = x.hypot(y);
        // Some TVs give their aspect ratio in centimetres. Coarse sizes are common too, so use the diagonal
        // and assume square pixels instead of distorting a circle to match rounded centimetres.
        if (220.0..=3000.0).contains(&diagonal) && (0.85..=1.18).contains(&(w * y / (h * x))) {
            w.hypot(h) / diagonal
        } else {
            self.dpi.max(96) as f32 / 25.4
        }
    }

    fn centre(self, axis: usize) -> f32 {
        self.origin[axis] as f32 + self.pixels[axis] as f32 * 0.5
    }

    fn gap(self, other: Self, axis: usize) -> f32 {
        (self.centre(axis) - other.centre(axis)).abs() - 0.5 * (self.pixels[axis] as f32 + other.pixels[axis] as f32)
    }

    fn offset(self, other: Self, axis: usize) -> f32 {
        let distance = other.centre(axis) - self.centre(axis);
        let [a, b] = [self, other].map(|m| m.pixels[axis] as f32 * 0.5);
        let [p, q] = [self, other].map(Self::density);
        // Keep touching edges together. Along the seam preserve top, centre or bottom alignment, whichever
        // the Windows arrangement resembles most. Convert the residual in the mean pixel pitch.
        let (pixels, mm) = if self.gap(other, axis) >= 0.0 {
            ((a + b) * distance.signum(), (a / p + b / q) * distance.signum())
        } else if distance.abs() * 2.0 > (a - b).abs() {
            let sign = (distance * (a - b)).signum();
            ((a - b) * sign, (a / p - b / q) * sign)
        } else {
            (0.0, 0.0)
        };
        mm + (distance - pixels) * 0.5 * (p.recip() + q.recip())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    pub pixels: [u32; 2],
    pub centre: [f32; 2],
    pub density: f32,
    pub delay: f32,
}

impl Panel {
    pub fn adjusted(self, settings: &Settings) -> Self {
        Self {
            centre: [self.centre[0] + settings.desk_x, self.centre[1] + settings.desk_y],
            density: self.density * settings.desk_scale,
            delay: settings.desk_delay,
            ..self
        }
    }

    pub fn size(self) -> [f32; 2] {
        self.pixels.map(|n| n as f32 / self.density)
    }

    pub fn origin(self) -> [f32; 2] {
        std::array::from_fn(|i| self.centre[i] - self.size()[i] * 0.5)
    }

    pub fn at(self, pixel: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| self.origin()[i] + pixel[i] / self.density)
    }
}

/// Start at the primary display and attach neighbours along their closest edges. Attaching everything to the
/// primary directly would put a third screen in the wrong place whenever the middle one has a different density.
pub fn guess(monitors: &[Monitor]) -> Vec<Panel> {
    let mut panels: Vec<_> =
        monitors.iter().map(|m| Panel { pixels: m.pixels, centre: [0.; 2], density: m.density(), delay: 0. }).collect();
    if panels.is_empty() {
        return panels;
    }
    let mut placed = vec![false; panels.len()];
    placed[monitors.iter().position(|m| m.origin == [0, 0]).unwrap_or(0)] = true;
    for _ in 1..panels.len() {
        let mut nearest = (f32::INFINITY, 0, 0);
        for (i, &a) in monitors.iter().enumerate().filter(|(i, _)| placed[*i]) {
            for (j, &b) in monitors.iter().enumerate().filter(|(j, _)| !placed[*j]) {
                let [x, y] = [0, 1].map(|axis| a.gap(b, axis));
                let score = x.max(0.).hypot(y.max(0.)) + x.min(y).min(0.) * 0.0001;
                if score < nearest.0 {
                    nearest = (score, i, j);
                }
            }
        }
        let (_, i, j) = nearest;
        panels[j].centre = std::array::from_fn(|axis| panels[i].centre[axis] + monitors[i].offset(monitors[j], axis));
        placed[j] = true;
    }
    panels
}

#[derive(Clone, Copy, Debug)]
pub struct Desk {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    /// Resolution of the intermediate picture before applying the resolution setting.
    pub picture: (u32, u32),
}

/// Resolution applies to each side, rounded up to a whole texel. Direct3D 11 has no larger textures.
pub fn wave_size(pixels: [u32; 2], scale: f32) -> [u32; 2] {
    pixels.map(|side| ((side as f32 * scale.max(0.1)).ceil() as u32).clamp(1, 16_384))
}

impl Desk {
    pub fn new(panels: &[Panel], resolution: f32) -> Option<Self> {
        let mut origin = [f32::INFINITY; 2];
        let mut end = [f32::NEG_INFINITY; 2];
        let mut budget = f64::INFINITY;
        let area = |pixels| wave_size(pixels, resolution).into_iter().product::<u32>();
        let mut texels = u32::MAX;
        for panel in panels {
            let [w, h] = panel.pixels;
            budget = budget.min(f64::from(w) * f64::from(h));
            texels = texels.min(area(panel.pixels));
            for i in 0..2 {
                let start = panel.origin()[i];
                origin[i] = origin[i].min(start);
                end[i] = end[i].max(start + panel.size()[i]);
            }
        }
        if !budget.is_finite() || budget <= 0. {
            return None;
        }
        let size = std::array::from_fn(|i| end[i] - origin[i]);
        // Even if only the smallest display wakes, never spend more pixels on the wave than it would have alone.
        let scale =
            (budget / (f64::from(size[0]) * f64::from(size[1]))).sqrt().min(16384. / f64::from(size[0].max(size[1])));
        let fit = |s: f64| size.map(|n| ((f64::from(n) * s + 1e-6) as u32).clamp(1, 16384));
        let mut picture = fit(scale);
        if let [only] = panels {
            picture = only.pixels;
        } else if area(picture) > texels {
            // Fractional resolutions round both sides up. Find the largest fitting scale in this rare case.
            let (mut low, mut high) = (0., scale);
            for _ in 0..20 {
                let mid = (low + high) * 0.5;
                if area(fit(mid)) <= texels {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            picture = fit(low);
        }
        let picture = picture.into();
        Some(Self { origin, size, picture })
    }

    /// How much larger this display shows the wave than it would on its own. It also moves that much faster here.
    pub fn enlarged(self, panel: Panel) -> f32 {
        let wide = |[w, h]: [f32; 2]| w.max(h * 16. / 9.);
        wide(self.size) / wide(panel.size())
    }

    /// The fraction of the desk seen here, in top-left coordinates.
    pub fn region(self, panel: Panel) -> [f32; 4] {
        let [x, y] = std::array::from_fn(|i| (panel.origin()[i] - self.origin[i]) / self.size[i]);
        let [w, h] = std::array::from_fn(|i| panel.size()[i] / self.size[i]);
        [x, y, w, h]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Monitor = Monitor { origin: [0, 0], pixels: [2560, 1440], mm: [598, 336], dpi: 96 };
    const SIDE: Monitor = Monitor { origin: [-1200, -240], pixels: [1200, 1920], mm: [345, 215], dpi: 144 };

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 0.001, "{a} != {b}");
    }

    #[test]
    fn millimetres_ignore_windows_zoom_and_respect_rotation() {
        close(SIDE.density(), Monitor { mm: [215, 345], dpi: 96, ..SIDE }.density());
        let p = guess(&[SIDE])[0];
        close(p.at([600., 960.])[0], 0.);
        close(p.at([600., 960.])[1], 0.);
        assert!((p.size()[0] - 215.).abs() < 1.);
        let scaled = p.adjusted(&Settings { desk_scale: 2., desk_y: 8., ..Settings::default() });
        close(scaled.size()[0], p.size()[0] * 0.5);
        close(scaled.at([600., 960.])[1], 8.);
    }

    #[test]
    fn tv_aspect_missing_and_implausible_sizes_use_windows_scale() {
        for mm in [[160, 90], [0, 0], [0, 300], [400, 400], [5000, 3000]] {
            close(Monitor { mm, dpi: 120, ..MAIN }.density(), 120. / 25.4);
        }
        close(Monitor { mm: [0, 0], dpi: 0, ..MAIN }.density(), 96. / 25.4);
    }

    #[test]
    fn mixed_densities_meet_on_both_sides_and_gaps_hide_picture() {
        let mut panels = guess(&[SIDE, MAIN, Monitor { origin: [2560, -240], ..SIDE }]);
        let desk = Desk::new(&panels, 1.).unwrap();
        assert!(desk.picture.0 * desk.picture.1 <= 1200 * 1920);
        for p in &panels {
            close(p.centre[1], 0.);
        }
        for pair in panels.windows(2) {
            let [x, _, w, _] = desk.region(pair[0]);
            close(x + w, desk.region(pair[1])[0]);
        }
        panels[0].centre[0] -= 20.;
        let desk = Desk::new(&panels, 1.).unwrap();
        close((desk.region(panels[1])[0] - desk.region(panels[0])[2]) * desk.size[0], 20.);
        assert!(Desk::new(&[], 1.).is_none());
    }

    #[test]
    fn a_wave_shared_by_several_displays_is_larger_on_each() {
        let alone = guess(&[MAIN]);
        close(Desk::new(&alone, 1.).unwrap().enlarged(alone[0]), 1.);
        let panels = guess(&[SIDE, MAIN, Monitor { origin: [2560, -240], ..SIDE }]);
        let desk = Desk::new(&panels, 1.).unwrap();
        close(desk.enlarged(panels[1]), desk.size[0] / panels[1].size()[0]);
        // Upright, the wave is as large as on a wide display of the same height.
        close(desk.enlarged(panels[0]), desk.size[0] / (panels[0].size()[1] * 16. / 9.));
        assert!(panels.iter().all(|p| desk.enlarged(*p) > 1.5));
    }

    #[test]
    fn rounding_the_texture_does_not_break_the_smallest_budget() {
        let panels = guess(&[SIDE, MAIN]);
        for resolution in [0.25, 0.33, 0.8, 1., 1.5, 2.75, 4.] {
            let desk = Desk::new(&panels, resolution).unwrap();
            let count = |size| wave_size(size, resolution).into_iter().product::<u32>();
            assert!(count(desk.picture.into()) <= count(SIDE.pixels));
        }
    }

    #[test]
    fn a_chain_uses_the_neighbour_and_keeps_aligned_tops() {
        let next = Monitor { origin: [2560, 0], ..SIDE };
        let panels = guess(&[MAIN, next, Monitor { origin: [3760, 0], ..MAIN }]);
        for pair in panels.windows(2) {
            close(pair[0].origin()[1], pair[1].origin()[1]);
            close(pair[0].origin()[0] + pair[0].size()[0], pair[1].origin()[0]);
        }
    }
}
