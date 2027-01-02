//! Anti-aliased shapes and text through Direct2D's software renderer. No graphics device is created, which keeps an
//! open window at a few megabytes, and the bitmap keeps its transparency so that Mica can shine through.
use crate::theme::Color;
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
    },
    core::{Error, HSTRING, PCWSTR, Result, w},
};
use windows_numerics::{Matrix3x2, Vector2};

/// A rectangle in effective pixels (1/96 inch before text scaling).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn inset(&self, d: f32) -> Self {
        self.pad(d, d, d, d)
    }
    /// Removes space from the left, top, right and bottom.
    pub fn pad(&self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self::new(self.x + left, self.y + top, (self.w - left - right).max(0.), (self.h - top - bottom).max(0.))
    }
    pub fn offset(&self, x: f32, y: f32) -> Self {
        Self { x: self.x + x, y: self.y + y, ..*self }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn touches(&self, other: &Self) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }
    /// A box of the given size in the middle.
    pub fn center(&self, w: f32, h: f32) -> Self {
        Self::new(self.x + (self.w - w) / 2., self.y + (self.h - h) / 2., w, h)
    }
    fn raw(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

/// Steps of the Windows type ramp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum Style {
    Caption,
    Body,
    BodyStrong,
    Subtitle,
    Title,
}

impl Style {
    const ALL: [Self; 5] = [Self::Caption, Self::Body, Self::BodyStrong, Self::Subtitle, Self::Title];

    /// Size, line height, weight and optical size of the variable font.
    fn spec(self) -> (f32, f32, DWRITE_FONT_WEIGHT, PCWSTR) {
        let (small, text, display) =
            (w!("Segoe UI Variable Small"), w!("Segoe UI Variable Text"), w!("Segoe UI Variable Display"));
        let (regular, strong) = (DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD);
        match self {
            Self::Caption => (12., 16., regular, small),
            Self::Body => (14., 20., regular, text),
            Self::BodyStrong => (14., 20., strong, text),
            Self::Subtitle => (20., 28., strong, display),
            Self::Title => (28., 36., strong, display),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

struct Bitmap {
    dc: HDC,
    bitmap: HBITMAP,
    size: (i32, i32),
}

impl Bitmap {
    fn new(width: i32, height: i32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: The header describes a 32-bit top-down bitmap. The DC owns the selection until both are deleted.
        unsafe {
            let dc = CreateCompatibleDC(None);
            match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) => {
                    SelectObject(dc, bitmap.into());
                    Ok(Self { dc, bitmap, size: (width, height) })
                }
                Err(e) => {
                    let _ = DeleteDC(dc);
                    Err(e)
                }
            }
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: Both objects belong to this value. The DC releases the bitmap first.
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

pub struct Canvas {
    factory: ID2D1Factory,
    write: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    formats: Vec<(IDWriteTextFormat, f32)>,
    icons: PCWSTR,
    surface: Option<Bitmap>,
    scale: f32,
    text_scale: f32,
    offset: Cell<(f32, f32)>,
}

/// How Windows apps enlarge text for the "Text size" setting: small text grows more than headings.
fn enlarged(size: f32, text_scale: f32) -> f32 {
    size + (18. - std::f32::consts::E * size.ln()).max(0.) * (text_scale - 1.)
}

fn has(fonts: &IDWriteFontCollection, family: PCWSTR) -> bool {
    let (mut index, mut exists) = (0, windows::core::BOOL(0));
    // SAFETY: Both outputs are local variables.
    unsafe { fonts.FindFamilyName(family, &mut index, &mut exists).is_ok() && exists.as_bool() }
}

impl Canvas {
    pub fn new(scale: f32, text_scale: f32) -> Result<Self> {
        // SAFETY: The factories are used on this thread only. All descriptions are valid for the calls.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            })?;
            // ClearType needs an opaque background.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            let mut canvas = Self {
                factory,
                write,
                target,
                brush,
                formats: Vec::new(),
                icons: w!("Segoe Fluent Icons"),
                surface: None,
                scale: 0.,
                text_scale: 0.,
                offset: Cell::default(),
            };
            canvas.rescale(scale, text_scale)?;
            Ok(canvas)
        }
    }

    pub fn rescale(&mut self, scale: f32, text_scale: f32) -> Result<()> {
        // SAFETY: Plain calls on live objects; each string is a static literal.
        unsafe {
            self.target.SetDpi(96. * scale, 96. * scale);
            self.scale = scale;
            if self.text_scale == text_scale {
                return Ok(());
            }
            self.text_scale = text_scale;
            let mut fonts = None;
            self.write.GetSystemFontCollection(&mut fonts, false)?;
            let fonts = fonts.ok_or_else(Error::empty)?;
            if !has(&fonts, self.icons) {
                // Windows 10 has the same symbols under the older name.
                self.icons = w!("Segoe MDL2 Assets");
            }
            self.formats.clear();
            for style in Style::ALL {
                let (size, line, weight, family) = style.spec();
                let (size, line) = (enlarged(size, text_scale), line / size * enlarged(size, text_scale));
                let family = if has(&fonts, family) { family } else { w!("Segoe UI") };
                let format = self.write.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!(""),
                )?;
                // Fixed lines put the text at the same height whichever font supplies a character.
                format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.5 + size * 0.36)?;
                self.formats.push((format, line));
            }
        }
        Ok(())
    }

    /// Draws the part `dirty` of a surface with the given size in pixels and copies it to `dc`, moved up by `skip`.
    pub fn paint(
        &mut self,
        dc: HDC,
        size: (i32, i32),
        dirty: &RECT,
        skip: i32,
        draw: impl FnOnce(&Self, Rect),
    ) -> Result<()> {
        if size.0 <= 0 || size.1 <= 0 {
            return Ok(());
        }
        if self.surface.as_ref().is_none_or(|s| s.size != size) {
            self.surface = None;
            self.surface = Some(Bitmap::new(size.0, size.1)?);
        }
        let source = self.surface.as_ref().map(|s| s.dc).ok_or_else(Error::empty)?;
        let area = RECT { right: size.0, bottom: size.1, ..Default::default() };
        let clip = Rect::new(
            dirty.left as f32 / self.scale,
            dirty.top as f32 / self.scale,
            (dirty.right - dirty.left) as f32 / self.scale,
            (dirty.bottom - dirty.top) as f32 / self.scale,
        );
        // SAFETY: The bitmap outlives the drawing, which ends before the copy.
        unsafe {
            self.target.BindDC(source, &area)?;
            self.target.BeginDraw();
            self.target.PushAxisAlignedClip(&clip.raw(), D2D1_ANTIALIAS_MODE_ALIASED);
            self.target.Clear(None);
            draw(self, clip);
            self.target.PopAxisAlignedClip();
            self.target.EndDraw(None, None)?;
            BitBlt(
                dc,
                dirty.left,
                dirty.top - skip,
                dirty.right - dirty.left,
                dirty.bottom - dirty.top,
                Some(source),
                dirty.left,
                dirty.top,
                SRCCOPY,
            )
        }
    }

    /// Rounds to whole pixels of the display, which keeps edges sharp.
    fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }

    fn snapped(&self, r: Rect) -> Rect {
        let (x, y) = (self.snap(r.x), self.snap(r.y));
        Rect::new(x, y, self.snap(r.right()) - x, self.snap(r.bottom()) - y)
    }

    /// Height of one line of text.
    pub fn line(&self, style: Style) -> f32 {
        self.formats[style as usize].1
    }

    /// Width of a thin line: one effective pixel, rounded to whole display pixels.
    pub fn hair(&self) -> f32 {
        self.scale.round().max(1.) / self.scale
    }

    fn solid(&self, color: Color) -> &ID2D1SolidColorBrush {
        let [r, g, b, a] = color.channels();
        // SAFETY: The brush belongs to this target and is only used for the next call.
        unsafe { self.brush.SetColor(&D2D1_COLOR_F { r, g, b, a }) };
        &self.brush
    }

    pub fn fill(&self, rect: Rect, radius: f32, color: Color) {
        let rect = self.snapped(rect);
        let round = D2D1_ROUNDED_RECT { rect: rect.raw(), radiusX: radius, radiusY: radius };
        // SAFETY: Draws with live objects between BeginDraw and EndDraw.
        unsafe {
            if radius > 0. {
                self.target.FillRoundedRectangle(&round, self.solid(color));
            } else {
                self.target.FillRectangle(&rect.raw(), self.solid(color));
            }
        }
    }

    /// An outline that lies completely inside `rect`.
    pub fn stroke(&self, rect: Rect, radius: f32, width: f32, color: Color) {
        self.outline(rect, radius, width, self.solid(color));
    }

    fn outline<B: windows::core::Param<ID2D1Brush>>(&self, rect: Rect, radius: f32, width: f32, brush: B) {
        let inner = self.snapped(rect).inset(width / 2.);
        let radius = (radius - width / 2.).max(0.);
        let round = D2D1_ROUNDED_RECT { rect: inner.raw(), radiusX: radius, radiusY: radius };
        // SAFETY: As in `fill`.
        unsafe { self.target.DrawRoundedRectangle(&round, brush, width, None) };
    }

    /// The outline of a raised control: its top or bottom edge is stronger than the rest.
    pub fn edge(&self, rect: Rect, radius: f32, color: Color, strong: Color, bottom: bool) {
        let snapped = self.snapped(rect);
        let (start, end) = if bottom { (snapped.bottom(), snapped.bottom() - 3.) } else { (snapped.y, snapped.y + 3.) };
        self.gradient(
            Vector2 { x: 0., y: start },
            Vector2 { x: 0., y: end },
            &[(0.33, strong), (1., color)],
            |brush| self.outline(rect, radius, self.hair(), brush),
        );
    }

    fn gradient(
        &self,
        start: Vector2,
        end: Vector2,
        stops: &[(f32, Color)],
        draw: impl FnOnce(&ID2D1LinearGradientBrush),
    ) {
        let stops: Vec<_> = stops
            .iter()
            .map(|&(position, color)| {
                let [r, g, b, a] = color.channels();
                D2D1_GRADIENT_STOP { position, color: D2D1_COLOR_F { r, g, b, a } }
            })
            .collect();
        // SAFETY: All descriptions live until the calls return.
        let brush = unsafe {
            self.target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).and_then(|stops| {
                let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: start, endPoint: end };
                self.target.CreateLinearGradientBrush(&line, None, &stops)
            })
        };
        if let Ok(brush) = brush {
            draw(&brush);
        }
    }

    /// A rounded area with colours that change from left to right or from top to bottom.
    pub fn blend(&self, rect: Rect, radius: f32, stops: &[(f32, Color)], vertical: bool) {
        let rect = self.snapped(rect);
        let start = Vector2 { x: rect.x, y: rect.y };
        let end =
            if vertical { Vector2 { x: rect.x, y: rect.bottom() } } else { Vector2 { x: rect.right(), y: rect.y } };
        self.gradient(start, end, stops, |brush| {
            let round = D2D1_ROUNDED_RECT { rect: rect.raw(), radiusX: radius, radiusY: radius };
            // SAFETY: As in `fill`.
            unsafe { self.target.FillRoundedRectangle(&round, brush) };
        });
    }

    pub fn circle(&self, x: f32, y: f32, radius: f32, color: Color) {
        let ellipse = D2D1_ELLIPSE { point: Vector2 { x, y }, radiusX: radius, radiusY: radius };
        // SAFETY: As in `fill`.
        unsafe { self.target.FillEllipse(&ellipse, self.solid(color)) };
    }

    pub fn ring(&self, x: f32, y: f32, radius: f32, width: f32, color: Color) {
        let radius = radius - width / 2.;
        let ellipse = D2D1_ELLIPSE { point: Vector2 { x, y }, radiusX: radius, radiusY: radius };
        // SAFETY: As in `fill`.
        unsafe { self.target.DrawEllipse(&ellipse, self.solid(color), width, None) };
    }

    pub fn clip(&self, rect: Rect, draw: impl FnOnce()) {
        // SAFETY: Push and pop are balanced around the closure.
        unsafe {
            self.target.PushAxisAlignedClip(&self.snapped(rect).raw(), D2D1_ANTIALIAS_MODE_ALIASED);
            draw();
            self.target.PopAxisAlignedClip();
        }
    }

    /// A soft shadow under a raised surface.
    pub fn shadow(&self, rect: Rect, radius: f32, blur: f32, drop: f32, opacity: f32) {
        let rings = 12;
        for ring in 0..rings {
            let spread = blur * (ring as f32 + 0.5) / rings as f32;
            // The rings add up to the full strength next to the surface.
            let share = opacity * 2. * (1. - (ring as f32 + 0.5) / rings as f32) / rings as f32;
            self.fill(rect.offset(0., drop).inset(-spread), radius + spread, Color(0xff000000).fade(share));
        }
    }

    /// Draws a group moved down by `shift` and with the given opacity.
    pub fn group(&self, bounds: Rect, shift: f32, opacity: f32, draw: impl FnOnce()) {
        if shift == 0. && opacity >= 1. {
            return self.clip(bounds, draw);
        }
        let (x, y) = self.offset.get();
        let moved = self.snap(y + shift);
        let parameters = D2D1_LAYER_PARAMETERS {
            contentBounds: bounds.raw(),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
            maskTransform: Matrix3x2::identity(),
            opacity,
            ..Default::default()
        };
        // SAFETY: Layer and transform are restored after the closure.
        unsafe {
            self.target.PushLayer(&parameters, None);
            self.target.SetTransform(&Matrix3x2::translation(x, moved));
            self.offset.set((x, moved));
            draw();
            self.offset.set((x, y));
            self.target.SetTransform(&Matrix3x2::translation(x, y));
            self.target.PopLayer();
        }
    }

    fn layout(&self, text: &str, style: Style, width: f32, wrap: bool) -> Result<IDWriteTextLayout> {
        let text: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: The layout copies the text. Every object is alive.
        unsafe {
            let format = &self.formats[style as usize].0;
            let layout = self.write.CreateTextLayout(&text, format, width.max(0.), 1e5)?;
            if !wrap {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let sign = self.write.CreateEllipsisTrimmingSign(format)?;
                let trimming =
                    DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                layout.SetTrimming(&trimming, &sign)?;
            }
            Ok(layout)
        }
    }

    /// Width and height of a text. `None` measures a single line.
    pub fn measure(&self, text: &str, style: Style, width: Option<f32>) -> (f32, f32) {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if let Ok(layout) = self.layout(text, style, width.unwrap_or(1e5), width.is_some()) {
            // SAFETY: One output structure of the documented type.
            unsafe {
                let _ = layout.GetMetrics(&mut metrics);
            }
        }
        (metrics.widthIncludingTrailingWhitespace.ceil(), metrics.height.ceil())
    }

    /// Draws a text that is centred vertically in `rect`, or starts at its top if it may wrap.
    pub fn text(&self, text: &str, rect: Rect, style: Style, color: Color, align: Align, wrap: bool) {
        let Ok(layout) = self.layout(text, style, rect.w, wrap) else { return };
        // SAFETY: As in `fill`, with a layout created above.
        unsafe {
            let _ = layout.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let line = self.line(style);
            let y = if wrap { rect.y } else { rect.y + (rect.h - line) / 2. };
            let origin = Vector2 { x: self.snap(rect.x), y: self.snap(y) };
            let options = D2D1_DRAW_TEXT_OPTIONS_CLIP;
            let _ = layout.SetMaxHeight(if wrap { rect.h.max(line) } else { line });
            self.target.DrawTextLayout(origin, &layout, self.solid(color), options);
        }
    }

    /// Distances of each caret position from the start of a single-line text.
    pub fn carets(&self, text: &str, style: Style) -> Vec<f32> {
        let count = text.encode_utf16().count() as u32;
        let Ok(layout) = self.layout(text, style, 1e5, false) else { return vec![0.; count as usize + 1] };
        (0..=count)
            .map(|i| {
                let (mut x, mut y, mut hit) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
                // SAFETY: All outputs are local variables.
                unsafe {
                    let _ = layout.HitTestTextPosition(i, false, &mut x, &mut y, &mut hit);
                }
                x
            })
            .collect()
    }

    /// Draws a symbol of the Windows icon font in the middle of `rect`.
    pub fn icon(&self, glyph: char, rect: Rect, size: f32, color: Color) {
        if glyph == crate::glyph::WAVE {
            return self.wave(rect.center(size, size), color);
        }
        let text = HSTRING::from(glyph.to_string());
        // SAFETY: As in `text`.
        unsafe {
            let format = self.write.CreateTextFormat(
                self.icons,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            );
            let Ok(format) = format else { return };
            let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let area = self.snapped(rect);
            if let Ok(layout) = self.write.CreateTextLayout(&text, &format, area.w, area.h) {
                let origin = Vector2 { x: area.x, y: area.y };
                self.target.DrawTextLayout(origin, &layout, self.solid(color), D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
        }
    }

    /// Two crossing ribbons, as thin as the strokes of the icon font.
    fn wave(&self, area: Rect, color: Color) {
        const STEPS: usize = 24;
        for (height, shift) in [(0.26, 0.), (0.15, 0.36)] {
            self.path(area.w / 16., color, |sink| {
                let point = |i: usize| {
                    let across = i as f32 / STEPS as f32;
                    let angle = (across + shift) * std::f32::consts::TAU;
                    Vector2 {
                        x: area.x + area.w * (0.06 + 0.88 * across),
                        y: area.y + area.h * (0.5 - height * angle.sin()),
                    }
                };
                // SAFETY: The open sink takes plain values.
                unsafe {
                    sink.BeginFigure(point(0), D2D1_FIGURE_BEGIN_HOLLOW);
                    for i in 1..=STEPS {
                        sink.AddLine(point(i));
                    }
                }
            });
        }
    }

    /// Strokes one open figure, which `draw` begins.
    fn path(&self, width: f32, color: Color, draw: impl FnOnce(&ID2D1GeometrySink)) {
        // SAFETY: The sink is closed before the geometry is drawn.
        unsafe {
            let round = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            let Ok(style) = self.factory.CreateStrokeStyle(&round, None) else { return };
            let Ok(path) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = path.Open() else { return };
            draw(&sink);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                self.target.DrawGeometry(&path, self.solid(color), width, &style);
            }
        }
    }
}

/// Draws without a window and returns the pixels, from the top left one on.
pub(crate) fn pixels(
    canvas: &mut Canvas,
    size: (i32, i32),
    all: &RECT,
    draw: impl FnOnce(&Canvas, Rect),
) -> Result<Vec<u32>> {
    let copy = Bitmap::new(size.0, size.1)?;
    canvas.paint(copy.dc, size, all, 0, draw)?;
    // SAFETY: The section holds 32-bit rows without gaps. GdiFlush finishes the copy before it is read.
    unsafe {
        let _ = GdiFlush();
        let mut section = BITMAP::default();
        if GetObjectW(copy.bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut section).cast())) == 0
            || section.bmBits.is_null()
        {
            return Err(Error::from_thread());
        }
        Ok(std::slice::from_raw_parts(section.bmBits.cast::<u32>(), (size.0 * size.1) as usize).to_vec())
    }
}
