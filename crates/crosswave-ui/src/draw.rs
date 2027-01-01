//! Draws the controls. Sizes and colours follow Microsoft's published WinUI styles.
use crate::{
    canvas::{Align, Canvas, Rect, Style},
    edit::Edit,
    motion::{Curve, Motion, Slot},
    node::{Kind, Look, Node, Tone, Track},
    theme::{Color, Mode, Theme},
};

/// Radius of controls and of the surfaces that hold them.
pub const CONTROL: f32 = 4.;
pub const OVERLAY: f32 = 8.;

/// The moving mark next to the selected page belongs to no single control.
pub const PILL: u32 = u32::MAX;

pub const CHEVRON_DOWN: char = '\u{e70d}';
const CHEVRON_SMALL: char = '\u{e96e}';
const CHECK: char = '\u{e73e}';
const STATUS: char = '\u{f136}';
const STATUS_CROSS: char = '\u{f13d}';
const STATUS_CHECK: char = '\u{f13e}';

/// How the person is using a control at this moment.
#[derive(Clone, Copy, Default)]
pub struct State<'a> {
    pub hover: bool,
    pub press: bool,
    pub focus: bool,
    /// Whether the focus came from the keyboard and must be visible.
    pub ring: bool,
    pub edit: Option<(&'a Edit, bool)>,
}

pub struct Painter<'a> {
    pub canvas: &'a Canvas,
    pub theme: &'a Theme,
    pub motion: &'a mut Motion,
}

fn tone(theme: &Theme, tone: Tone) -> Color {
    match tone {
        Tone::Primary => theme.text,
        Tone::Secondary => theme.text_secondary,
        Tone::Critical => theme.critical,
        Tone::Success => theme.success,
    }
}

/// Where a slider's thumb can go.
fn travel(rect: Rect) -> Rect {
    rect.pad(9., 0., 9., 0.)
}

/// The step of a slider below the pointer.
pub fn step_at(rect: Rect, x: f32, last: i32, curve: f32) -> i32 {
    let path = travel(rect);
    (((x - path.x) / path.w).clamp(0., 1.).powf(curve) * last as f32).round() as i32
}

fn thumb_at(rect: Rect, step: i32, last: i32, curve: f32) -> f32 {
    let path = travel(rect);
    path.x + path.w * (step as f32 / last.max(1) as f32).clamp(0., 1.).powf(1. / curve)
}

/// The switch at the right end of a toggle's area.
fn switch(rect: Rect) -> Rect {
    Rect::new(rect.right() - 40., rect.y + (rect.h - 20.) / 2., 40., 20.)
}

pub fn field_text(rect: Rect) -> Rect {
    rect.pad(11., 0., 7., 0.)
}

impl Painter<'_> {
    fn contrast(&self) -> bool {
        self.theme.mode == Mode::Contrast
    }

    fn fade(&mut self, node: &Node, state: State) -> (f32, f32) {
        let hover = f32::from(u8::from(state.hover || state.press));
        let hover = self.motion.to(node.id, Slot::Hover, hover, 83, Curve::Linear);
        let press = self.motion.to(node.id, Slot::Press, f32::from(u8::from(state.press)), 83, Curve::Linear);
        (hover, press)
    }

    /// Background and edge of a standard control.
    fn raised(&mut self, node: &Node, rect: Rect, radius: f32, state: State) {
        let (c, t) = (self.canvas, self.theme);
        let inner = rect.inset(c.hair());
        if !node.enabled {
            c.fill(inner, radius - 1., t.control_disabled);
            return c.stroke(rect, radius, c.hair(), if self.contrast() { t.text_disabled } else { t.stroke });
        }
        let (hover, press) = self.fade(node, state);
        c.fill(inner, radius - 1., t.control.mix(t.control_hover, hover).mix(t.control_pressed, press));
        if state.press || self.contrast() {
            c.stroke(rect, radius, c.hair(), t.stroke);
        } else {
            c.edge(rect, radius, t.stroke, t.stroke_secondary, t.mode == Mode::Light);
        }
    }

    fn label_color(&self, node: &Node, state: State) -> Color {
        let t = self.theme;
        match (node.enabled, state.press, state.hover) {
            (false, ..) => t.text_disabled,
            (_, true, _) | (_, _, true) if self.contrast() => t.on_accent,
            (_, true, _) => t.text_secondary,
            _ => t.text,
        }
    }

    fn ring(&self, rect: Rect, radius: f32) {
        let (c, t) = (self.canvas, self.theme);
        c.stroke(rect, radius, 2., t.focus_outer);
        c.stroke(rect.inset(2.), radius - 2., 1., t.focus_inner);
    }

    pub fn draw(&mut self, node: &Node, rect: Rect, state: State) {
        let (c, t) = (self.canvas, self.theme);
        match &node.kind {
            Kind::Text { style, tone: kind, align, wrap, .. } => {
                let color = if node.enabled { tone(t, *kind) } else { t.text_disabled };
                c.text(&node.name, rect, *style, color, *align, *wrap);
            }
            Kind::Icon { glyph, size, tone: kind } => {
                let color = if node.enabled { tone(t, *kind) } else { t.text_disabled };
                c.icon(*glyph, rect, *size, color);
            }
            Kind::Card => {
                c.fill(rect, CONTROL, if node.enabled { t.card } else { t.control_disabled });
                c.stroke(rect, CONTROL, c.hair(), t.card_stroke);
            }
            Kind::Notice { tone: kind } => {
                let (background, glyph) = match kind {
                    Tone::Success => (t.success_background, STATUS_CHECK),
                    _ => (t.critical_background, STATUS_CROSS),
                };
                c.fill(rect, CONTROL, background);
                c.stroke(rect, CONTROL, c.hair(), t.card_stroke);
                let icon = Rect::new(rect.x + 15., rect.y + 16., 16., 16.);
                c.icon(STATUS, icon, 16., tone(t, *kind));
                c.icon(glyph, icon, 16., t.on_accent);
            }
            Kind::Smoke => c.fill(rect, 0., t.smoke),
            Kind::Dialog { footer } => {
                c.shadow(rect, OVERLAY, 32., 12., if t.is_dark() { 0.37 } else { 0.19 });
                c.fill(rect, OVERLAY, t.dialog_footer);
                let top = rect.pad(0., 0., 0., *footer);
                c.clip(top, || c.fill(Rect { h: top.h + OVERLAY, ..top }, OVERLAY, t.dialog));
                c.fill(Rect::new(rect.x, top.bottom(), rect.w, c.hair()), 0., t.card_stroke);
                c.stroke(rect, OVERLAY, c.hair(), t.surface_stroke);
            }
            Kind::Divider => c.fill(rect, 0., t.divider),
            Kind::CardButton { glyph } => {
                let (hover, press) = self.fade(node, state);
                c.fill(rect, CONTROL, t.card.mix(t.card_hover, hover).mix(t.card_pressed, press));
                if state.hover && !state.press && !self.contrast() {
                    c.edge(rect, CONTROL, t.stroke, t.stroke_secondary, t.mode == Mode::Light);
                } else {
                    let hot = self.contrast() && state.hover;
                    c.stroke(rect, CONTROL, c.hair(), if hot { t.accent } else { t.card_stroke });
                }
                let end = Rect::new(rect.right() - 32., rect.y, 16., rect.h);
                c.icon(*glyph, end, 13., if node.enabled { t.text } else { t.text_disabled });
            }
            Kind::Tab { glyph, selected } => self.tab(node, rect, state, *glyph, *selected),
            Kind::Button { look, glyph } => self.button(node, rect, state, *look, *glyph),
            Kind::Toggle { on } => self.toggle(node, rect, state, *on),
            Kind::Check { on } => self.check(node, rect, state, *on),
            Kind::Combo { options, index, .. } => {
                if state.ring {
                    c.fill(rect.inset(-3.), 6., t.control);
                }
                self.raised(node, rect, CONTROL, state);
                let hot = self.contrast() && (state.hover || state.press);
                let text = options.get(*index).copied().unwrap_or_default();
                let color = self.label_color(node, state);
                c.text(text, rect.pad(12., 0., 38., 1.), Style::Body, color, Align::Left, false);
                let press = self.motion.to(node.id, Slot::Size, f32::from(u8::from(state.press)), 150, Curve::Out);
                let chevron = Rect::new(rect.right() - 27., rect.y + press * 1.9, 14., rect.h);
                let color = match (node.enabled, hot) {
                    (false, _) => t.text_disabled,
                    (_, true) => t.on_accent,
                    _ => t.text_secondary,
                };
                c.icon(CHEVRON_DOWN, chevron, 12., color);
            }
            Kind::Slider { step, last, curve, track, .. } => {
                self.slider(node, rect, state, thumb_at(rect, *step, *last, *curve), *track)
            }
            Kind::Field { text, .. } => self.field(node, rect, state, text),
            Kind::Color { color, .. } => {
                self.raised(node, rect, CONTROL, state);
                let swatch = Rect::new(rect.x + 5., rect.y + 4., 48., rect.h - 8.);
                c.fill(swatch, CONTROL, if node.enabled { *color } else { color.fade(0.4) });
                c.stroke(swatch, CONTROL, c.hair(), t.card_stroke);
                let chevron = Rect::new(swatch.right() + 8., rect.y, 12., rect.h);
                c.icon(CHEVRON_SMALL, chevron, 8., self.label_color(node, state));
            }
            Kind::Spectrum { hue, saturation, shown } => {
                let stops: Vec<_> =
                    (0..=6).map(|i| (i as f32 / 6., crate::picker::hsv(i as f32 / 6., 1., 1.))).collect();
                c.blend(rect, CONTROL, &stops, false);
                let white = Color(0xffffffff);
                c.blend(rect, CONTROL, &[(0., Color(0x00ffffff)), (1., white)], true);
                c.stroke(rect, CONTROL, c.hair(), t.stroke);
                let (x, y) = (rect.x + hue * rect.w, rect.y + (1. - saturation) * rect.h);
                let [r, g, b, _] = shown.channels().map(|v| v.powf(2.2));
                let bright = 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.5;
                let (mark, other) = if bright { (Color(0xff000000), white) } else { (white, Color(0xff000000)) };
                if state.ring {
                    c.ring(x, y, 10., 2., other);
                }
                c.ring(x, y, 8., 2., mark);
            }
            Kind::Swatch { color } => {
                c.fill(rect, CONTROL, *color);
                c.stroke(rect, CONTROL, c.hair(), t.stroke);
            }
            Kind::Progress { fraction } => self.progress(node, rect, *fraction),
            Kind::Row { selected } => {
                let hot = state.hover || state.focus;
                let fill = match (*selected, hot, state.press) {
                    (_, _, true) => Some(t.subtle_pressed),
                    (true, true, _) => Some(t.subtle_pressed),
                    (true, ..) | (_, true, _) => Some(t.subtle_hover),
                    _ => None,
                };
                if let Some(fill) = fill {
                    c.fill(rect, 3., if self.contrast() { t.accent } else { fill });
                }
                let color = if self.contrast() && fill.is_some() { t.on_accent } else { t.text };
                let color = if state.press && !self.contrast() { t.text_secondary } else { color };
                c.text(&node.name, rect.pad(12., 0., 12., 1.), Style::Body, color, Align::Left, false);
                if *selected {
                    let height =
                        self.motion.to(node.id, Slot::Size, if state.press { 10. } else { 16. }, 167, Curve::Out);
                    c.fill(Rect::new(rect.x, rect.y + (rect.h - height) / 2., 3., height), 1.5, t.accent);
                }
                if state.ring {
                    self.ring(rect.inset(-1.), 5.);
                }
            }
            Kind::MenuItem { glyph, checked } => {
                let hot = (state.hover || state.focus || state.press) && node.enabled;
                if hot {
                    let fill = if state.press { t.subtle_pressed } else { t.subtle_hover };
                    c.fill(rect, CONTROL, if self.contrast() { t.accent } else { fill });
                }
                let color = match (node.enabled, hot && self.contrast()) {
                    (false, _) => t.text_disabled,
                    (_, true) => t.on_accent,
                    _ => t.text,
                };
                let icon = Rect::new(rect.x + 11., rect.y, 16., rect.h);
                if let Some(glyph) = glyph {
                    c.icon(*glyph, icon, 16., color);
                } else if *checked == Some(true) {
                    c.icon(CHECK, Rect { w: 12., ..icon }, 12., if hot { color } else { t.text_secondary });
                }
                c.text(&node.name, rect.pad(39., 0., 11., 1.), Style::Body, color, Align::Left, false);
                if state.ring {
                    self.ring(rect, 5.);
                }
            }
        }
        if state.ring {
            match node.kind {
                Kind::Button { .. } | Kind::CardButton { .. } | Kind::Color { .. } => self.ring(rect.inset(-3.), 7.),
                Kind::Combo { .. } => c.stroke(rect.inset(-4.), 7., 2., t.focus_outer),
                Kind::Toggle { .. } => self.ring(rect.pad(-7., -5., -7., -5.), 7.),
                Kind::Check { .. } => self.ring(rect.pad(-7., -3., -3., -3.), 7.),
                Kind::Slider { .. } => self.ring(rect.pad(-7., 0., -7., 0.), 7.),
                Kind::Tab { .. } => self.ring(rect, 5.),
                _ => {}
            }
        }
    }

    fn button(&mut self, node: &Node, rect: Rect, state: State, look: Look, glyph: Option<char>) {
        let (c, t) = (self.canvas, self.theme);
        let (hover, press) = self.fade(node, state);
        let hot = state.hover || state.press;
        let color = match look {
            Look::Standard => {
                self.raised(node, rect, CONTROL, state);
                self.label_color(node, state)
            }
            Look::Accent if !node.enabled => {
                c.fill(rect, CONTROL, t.accent_disabled);
                t.on_accent_disabled
            }
            Look::Accent => {
                c.fill(rect, CONTROL, t.accent.mix(t.accent_hover, hover).mix(t.accent_pressed, press));
                if !state.press {
                    c.edge(rect, CONTROL, t.stroke_on_accent, t.stroke_on_accent_secondary, true);
                }
                if state.press { t.on_accent_secondary } else { t.on_accent }
            }
            Look::Subtle | Look::Link => {
                let fill = Color::CLEAR.mix(t.subtle_hover, hover).mix(t.subtle_pressed, press);
                c.fill(rect, CONTROL, if self.contrast() && !hot { Color::CLEAR } else { fill });
                match (look, node.enabled) {
                    (Look::Link, true) if self.contrast() && hot => t.on_accent,
                    (Look::Link, true) if state.press => t.accent_text_pressed,
                    (Look::Link, true) if state.hover => t.accent_text_hover,
                    (Look::Link, true) => t.accent_text,
                    _ => self.label_color(node, state),
                }
            }
        };
        let (width, _) = c.measure(&node.name, Style::Body, None);
        let icon = if glyph.is_some() { 24. } else { 0. };
        let start = rect.x + ((rect.w - width - icon) / 2.).max(0.);
        if let Some(glyph) = glyph {
            c.icon(glyph, Rect::new(start, rect.y, 16., rect.h), 16., color);
        }
        let text = Rect::new(start + icon, rect.y, rect.right() - start - icon, rect.h - 1.);
        c.text(&node.name, text, Style::Body, color, Align::Left, false);
    }

    fn tab(&mut self, node: &Node, rect: Rect, state: State, glyph: char, selected: bool) {
        let (c, t) = (self.canvas, self.theme);
        let fill = match (selected, state.hover, state.press) {
            (false, false, false) => None,
            (false, _, true) | (true, true, false) => Some(t.subtle_pressed),
            _ => Some(t.subtle_hover),
        };
        if let Some(fill) = fill {
            c.fill(rect, CONTROL, fill);
        }
        let color = match (self.contrast() && fill.is_some(), state.press) {
            (true, _) => t.on_accent,
            (_, true) => t.text_secondary,
            _ => t.text,
        };
        c.icon(glyph, Rect::new(rect.x + 12., rect.y, 16., rect.h), 16., color);
        c.text(&node.name, rect.pad(44., 0., 8., 1.), Style::Body, color, Align::Left, false);
        if selected {
            let y = rect.y + (rect.h - 16.) / 2.;
            // One end arrives first, which stretches the mark on its way.
            let lead = self.motion.to(PILL, Slot::Lead, y, 200, Curve::Travel);
            let trail = self.motion.to(PILL, Slot::Trail, y, 450, Curve::Travel);
            let mark = Rect::new(rect.x, lead.min(trail), 3., (lead - trail).abs() + 16.);
            c.fill(mark, 1.5, if self.contrast() { t.on_accent } else { t.accent });
        }
    }

    fn toggle(&mut self, node: &Node, rect: Rect, state: State, on: bool) {
        let (c, t) = (self.canvas, self.theme);
        let track = switch(rect);
        let slide = self.motion.to(node.id, Slot::Value, f32::from(u8::from(on)), 367, Curve::Travel);
        let (width, height) = match (node.enabled, state.press, state.hover) {
            (false, ..) | (_, false, false) => (12., 12.),
            (_, true, _) => (17., 14.),
            _ => (14., 14.),
        };
        let width = self.motion.to(node.id, Slot::Size, width, 83, Curve::Out);
        let height = self.motion.to(node.id, Slot::Press, height, 83, Curve::Out);
        let (hot, held) = (state.hover || state.press, state.press);
        let knob = if on {
            let fill = match (node.enabled, held, hot) {
                (false, ..) => t.accent_disabled,
                (_, true, _) => t.accent_pressed,
                (_, _, true) => t.accent_hover,
                _ => t.accent,
            };
            c.fill(track, 10., fill);
            if node.enabled { t.on_accent } else { t.on_accent_disabled }
        } else {
            let fill = match (node.enabled, held, hot) {
                (false, ..) => Color::CLEAR,
                (_, true, _) => t.alt_pressed,
                (_, _, true) => t.alt_hover,
                _ => t.alt,
            };
            c.fill(track, 10., fill);
            c.stroke(track, 10., c.hair(), if node.enabled { t.stroke_strong } else { t.stroke_strong_disabled });
            match (node.enabled, self.contrast()) {
                (false, _) => t.text_disabled,
                (_, true) => t.control_strong,
                _ => t.text_secondary,
            }
        };
        // While pressed, the knob grows towards the middle only.
        let edge = if state.press { 3. + width / 2. } else { 9.5 };
        let (off, full) = (edge, 40. - if state.press { edge } else { 10.5 });
        let x = track.x + off + (full - off) * slide;
        c.fill(Rect::new(x - width / 2., track.y + 10. - height / 2., width, height), 7., knob);
        let text = Rect::new(rect.x, rect.y, rect.w - 52., rect.h - 1.);
        let color = if node.enabled { t.text } else { t.text_disabled };
        c.text(if on { "On" } else { "Off" }, text, Style::Body, color, Align::Right, false);
    }

    fn check(&mut self, node: &Node, rect: Rect, state: State, on: bool) {
        let (c, t) = (self.canvas, self.theme);
        let square = Rect::new(rect.x, rect.y + (rect.h - 20.) / 2., 20., 20.);
        if on {
            let fill = match (node.enabled, state.press, state.hover) {
                (false, ..) => t.accent_disabled,
                (_, true, _) => t.accent_pressed,
                (_, _, true) => t.accent_hover,
                _ => t.accent,
            };
            c.fill(square, CONTROL, fill);
            c.icon(CHECK, square, 12., if state.press { t.on_accent_secondary } else { t.on_accent });
        } else {
            let fill = match (node.enabled, state.press, state.hover) {
                (false, ..) => Color::CLEAR,
                (_, true, _) => t.alt_pressed,
                (_, _, true) => t.alt_hover,
                _ => t.alt,
            };
            c.fill(square, CONTROL, fill);
            let edge = if node.enabled && !state.press { t.stroke_strong } else { t.stroke_strong_disabled };
            c.stroke(square, CONTROL, c.hair(), edge);
        }
        let color = if node.enabled { t.text } else { t.text_disabled };
        c.text(&node.name, rect.pad(28., 0., 0., 1.), Style::Body, color, Align::Left, false);
    }

    fn slider(&mut self, node: &Node, rect: Rect, state: State, x: f32, track: Track) {
        let (c, t) = (self.canvas, self.theme);
        let y = rect.y + rect.h / 2.;
        let (hot, held) = (state.hover || state.press, state.press);
        let fill = match (node.enabled, held, hot) {
            (false, ..) => t.accent_disabled,
            (_, true, _) => t.accent_pressed,
            (_, _, true) => t.accent_hover,
            _ => t.accent,
        };
        let (outer, size, dot) = match track {
            Track::Plain => {
                let rest = if node.enabled { t.control_strong } else { t.control_strong_disabled };
                c.fill(Rect::new(rect.x, y - 2., rect.w, 4.), 2., rest);
                // Opaque below the translucent accent shades, or the grey line would show through.
                if x > rect.x {
                    let done = Rect::new(rect.x, y - 2., x - rect.x, 4.);
                    c.fill(done, 2., if t.is_dark() { Color(0xff202020) } else { Color(0xffffffff) });
                    c.fill(done, 2., fill);
                }
                let size = match (node.enabled, held, hot) {
                    (false, ..) => 14.,
                    (_, true, _) => 8.5,
                    (_, _, true) => 14.,
                    _ => 10.3,
                };
                (11., size, if self.contrast() { t.control_strong } else { fill })
            }
            Track::Value(color) => {
                let line = Rect::new(rect.x, y - 6., rect.w, 12.);
                c.blend(line, 6., &[(0., Color(0xff000000)), (1., color)], false);
                c.stroke(line, 6., c.hair(), t.stroke);
                (9., 10., t.text)
            }
        };
        let size = self.motion.to(node.id, Slot::Size, size, 250, Curve::Out);
        // The shadow below the thumb stands for the darker lower half of its edge.
        c.circle(x, y + 0.5, outer, t.stroke_secondary);
        c.circle(x, y, outer, t.control_solid);
        c.ring(x, y, outer, c.hair(), t.stroke);
        c.circle(x, y, size / 2., dot);
    }

    fn field(&mut self, node: &Node, rect: Rect, state: State, text: &str) {
        let (c, t) = (self.canvas, self.theme);
        let inner = rect.inset(c.hair());
        let fill = match (node.enabled, state.focus, state.hover) {
            (false, ..) => t.control_disabled,
            (_, true, _) => t.control_input,
            (_, _, true) if !self.contrast() => t.control_hover,
            _ => t.control,
        };
        c.fill(inner, CONTROL - 1., fill);
        c.stroke(rect, CONTROL, c.hair(), if node.enabled || !self.contrast() { t.stroke } else { t.text_disabled });
        let line = |height: f32, color: Color| {
            let bottom = Rect::new(rect.x, rect.bottom() - height, rect.w, height);
            c.clip(bottom, || {
                c.stroke(rect, CONTROL, height.max(c.hair()), color);
                c.fill(bottom.pad(CONTROL - 1., 0., CONTROL - 1., 0.), 0., color);
            });
        };
        match (node.enabled, state.focus) {
            (true, true) => line(2., t.accent),
            (true, false) => line(c.hair(), t.stroke_strong),
            _ => {}
        }
        let area = field_text(rect);
        let color = if node.enabled { t.text } else { t.text_disabled };
        let Some((edit, caret)) = state.edit else {
            return c.text(text, area.pad(0., 0., 0., 1.), Style::Body, color, Align::Left, false);
        };
        let text = edit.text();
        let carets = c.carets(&text, Style::Body);
        // Keep the caret in view when the text is longer than the field.
        let end = carets[edit.caret()];
        let shift = (end - area.w + 2.).max(0.);
        let line = Rect::new(area.x - shift, area.y, area.w + shift + 1000., area.h - 1.);
        c.clip(area.pad(-1., 0., -1., 0.), || {
            c.text(&text, line, Style::Body, color, Align::Left, false);
            let chosen = edit.selection();
            let height = c.line(Style::Body);
            let top = area.y + (area.h - height) / 2.;
            if !chosen.is_empty() {
                let (from, to) = (carets[chosen.start], carets[chosen.end]);
                let back = Rect::new(line.x + from, top, to - from, height);
                let (fill, over) =
                    if self.contrast() { (t.accent, t.on_accent) } else { (t.selection, Color(0xffffffff)) };
                c.fill(back, 0., fill);
                c.clip(back, || c.text(&text, line, Style::Body, over, Align::Left, false));
            }
            if caret && chosen.is_empty() {
                c.fill(Rect::new(line.x + end, top + 1., c.hair(), height - 2.), 0., t.text);
            }
        });
    }

    fn progress(&mut self, node: &Node, rect: Rect, fraction: Option<f32>) {
        let (c, t) = (self.canvas, self.theme);
        let y = rect.y + rect.h / 2.;
        match fraction {
            Some(fraction) => {
                c.fill(Rect::new(rect.x, y - 0.5, rect.w, c.hair()), 0., t.stroke_strong);
                let done = self.motion.to(node.id, Slot::Value, fraction.clamp(0., 1.), 167, Curve::Out);
                if done > 0. {
                    c.fill(Rect::new(rect.x, y - 1.5, (rect.w * done).max(3.), 3.), 1.5, t.accent);
                }
            }
            None => c.fill(Rect::new(rect.x, y - 0.5, rect.w, c.hair()), 0., t.stroke_strong),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_follows_the_pointer() {
        let rect = Rect::new(10., 0., 218., 32.);
        for curve in [1., 2.] {
            for step in [0, 1, 37, 499, 500] {
                let x = thumb_at(rect, step, 500, curve);
                assert_eq!(step_at(rect, x, 500, curve), step);
            }
            assert_eq!(step_at(rect, -50., 500, curve), 0);
            assert_eq!(step_at(rect, 900., 500, curve), 500);
        }
        // The curve gives the lower tenth of the values nearly a third of the way.
        assert!(thumb_at(rect, 50, 500, 2.) - rect.x > 60.);
    }
}
