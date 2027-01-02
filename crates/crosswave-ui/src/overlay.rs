//! Lightweight guides on a live Direct3D surface. Cache the small control panel between edits so DirectWrite
//! does no work at the display's refresh rate.
use crate::{
    Color, Rect, Theme, Ui,
    canvas::{Canvas, pixels},
    draw::{Painter, State},
    motion::Motion,
};
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGISurface},
        },
    },
    core::Result,
};
use windows_numerics::Vector2;

pub struct Overlay {
    target: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    panel: Option<ID2D1Bitmap>,
    canvas: Canvas,
    theme: Theme,
    scale: f32,
}

impl Overlay {
    pub fn new(surface: &IDXGISurface, scale: f32) -> Result<Self> {
        let theme = Theme::read();
        let canvas = Canvas::new(scale, 1.)?;
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            dpiX: 96.,
            dpiY: 96.,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            ..Default::default()
        };
        // SAFETY: The swap chain is BGRA compatible. The target retains the surface and owns its brush on this thread.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDxgiSurfaceRenderTarget(surface, &properties)?;
            let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            Ok(Self { target, brush, panel: None, canvas, theme, scale })
        }
    }

    /// Build with the same controls as the settings window. Sizes here are in effective pixels.
    pub fn panel(&mut self, size: [f32; 2], hover: u32, pressed: u32, build: impl FnOnce(&mut Ui)) -> Result<()> {
        let [w, h] = size.map(|v| (v * self.scale).round().clamp(1., 4096.) as i32);
        let mut ui = Ui::new(&self.canvas, size[0], size[1]);
        build(&mut ui);
        let nodes = ui.nodes;
        let theme = &self.theme;
        let rect = RECT { right: w, bottom: h, ..Default::default() };
        let data = pixels(&mut self.canvas, (w, h), &rect, |canvas, clip| {
            canvas.fill(clip, 8., theme.base);
            canvas.stroke(clip.inset(0.5), 8., 1., theme.surface_stroke);
            let mut motion = Motion::new(false);
            let mut painter = Painter { canvas, theme, motion: &mut motion };
            for node in &nodes {
                let hover = node.id != 0 && node.id == hover;
                painter.draw(
                    node,
                    node.rect,
                    State { hover, press: hover && pressed == node.id, ..Default::default() },
                );
            }
        })?;
        let props = D2D1_BITMAP_PROPERTIES {
            dpiX: 96.,
            dpiY: 96.,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
        };
        // SAFETY: pixels gives exactly w by h packed BGRA values. Direct2D copies them before returning.
        self.panel = Some(unsafe {
            self.target.CreateBitmap(
                D2D_SIZE_U { width: w as u32, height: h as u32 },
                Some(data.as_ptr().cast()),
                w as u32 * 4,
                &props,
            )?
        });
        Ok(())
    }

    /// Geometry and panel position are in native pixels. Nothing clears the picture underneath.
    pub fn paint(&self, panel: Option<Rect>, draw: impl FnOnce(&Self)) -> Result<()> {
        // SAFETY: Each draw uses this surface's own brush and cached bitmap, inside a single drawing session.
        unsafe {
            self.target.BeginDraw();
            draw(self);
            if let (Some(bitmap), Some(r)) = (&self.panel, panel) {
                let area = D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() };
                self.target.DrawBitmap(bitmap, Some(&area), 1., D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
            self.target.EndDraw(None, None)
        }
    }

    fn colour(&self, c: Color) {
        let [r, g, b, a] = c.channels();
        // SAFETY: The brush belongs to the live target on this thread.
        unsafe { self.brush.SetColor(&D2D1_COLOR_F { r, g, b, a }) };
    }
    pub fn line(&self, a: [f32; 2], b: [f32; 2], width: f32, color: Color) {
        self.colour(color);
        let point = |[x, y]: [f32; 2]| Vector2 { x, y };
        // SAFETY: No resources other than this target's brush.
        unsafe { self.target.DrawLine(point(a), point(b), &self.brush, width, None) };
    }
    pub fn ring(&self, [x, y]: [f32; 2], radius: f32, width: f32, color: Color) {
        self.colour(color);
        let circle = D2D1_ELLIPSE { point: Vector2 { x, y }, radiusX: radius, radiusY: radius };
        // SAFETY: The ellipse lives through this call and the brush belongs to this target.
        unsafe { self.target.DrawEllipse(&circle, &self.brush, width, None) };
    }
}
