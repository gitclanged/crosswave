//! What a window shows. A view describes its controls from scratch after every change; the window keeps what belongs
//! to the person using it, such as focus, the pointer and half-finished animations.
use crate::{
    canvas::{Align, Canvas, Rect, Style},
    theme::Color,
    window::Window,
};
use std::{path::PathBuf, rc::Rc};

/// Identifies a control between two descriptions. Zero is for parts that cannot be used.
pub type Id = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Primary,
    Secondary,
    Critical,
    Success,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Standard,
    Accent,
    /// Invisible until the pointer is over it.
    Subtle,
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Track {
    /// Filled up to the thumb with the accent colour.
    Plain,
    /// From black to this colour.
    Value(Color),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text {
        style: Style,
        tone: Tone,
        align: Align,
        wrap: bool,
        heading: bool,
    },
    Icon {
        glyph: char,
        size: f32,
        tone: Tone,
    },
    Card,
    /// A message with a coloured background and symbol.
    Notice {
        tone: Tone,
    },
    /// Dims everything below a dialog.
    Smoke,
    /// The surface of a dialog with a button area of the given height.
    Dialog {
        footer: f32,
    },
    Divider,
    /// A card that works as a button, with a symbol at its right end.
    CardButton {
        glyph: char,
    },
    Tab {
        glyph: char,
        selected: bool,
    },
    Button {
        look: Look,
        glyph: Option<char>,
    },
    Toggle {
        on: bool,
    },
    Check {
        on: bool,
    },
    /// `groups` are headings in the open list, each with the row that it stands above.
    Combo {
        options: Rc<[&'static str]>,
        index: usize,
        groups: Rc<[(usize, &'static str)]>,
    },
    /// Steps from 0 to `last`. `value` is what the position means, for screen readers. A `curve` above 1 gives low steps
    /// more room.
    Slider {
        step: i32,
        last: i32,
        page: i32,
        range: (f64, f64),
        value: f64,
        curve: f32,
        track: Track,
    },
    Field {
        text: String,
        numeric: bool,
    },
    /// Opens the colour picker.
    Color {
        color: Color,
        default: Color,
    },
    /// Hue from left to right, saturation from top to bottom.
    Spectrum {
        hue: f32,
        saturation: f32,
        shown: Color,
    },
    Swatch {
        color: Color,
    },
    /// `None` while the length of the work is unknown.
    Progress {
        fraction: Option<f32>,
    },
    /// A row of a drop-down list.
    Row {
        selected: bool,
    },
    MenuItem {
        glyph: Option<char>,
        checked: Option<bool>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd)]
pub enum Layer {
    #[default]
    Fixed,
    /// Moves with the scroll bar.
    Scroll,
    /// Above everything else. While such parts exist, only they can be used.
    Dialog,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: Id,
    pub rect: Rect,
    pub kind: Kind,
    /// The visible text, or the name for screen readers if nothing else says what the control is for.
    pub name: String,
    pub help: String,
    pub enabled: bool,
    pub layer: Layer,
}

impl Node {
    pub fn interactive(&self) -> bool {
        self.id != 0
            && !matches!(
                self.kind,
                Kind::Text { .. }
                    | Kind::Icon { .. }
                    | Kind::Card
                    | Kind::Notice { .. }
                    | Kind::Smoke
                    | Kind::Dialog { .. }
                    | Kind::Divider
                    | Kind::Swatch { .. }
                    | Kind::Progress { .. }
            )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Click,
    /// A slider's new step.
    Step(i32),
    /// The chosen row of a drop-down list.
    Choice(usize),
    /// A point of the spectrum, each from 0 to 1.
    Point(f32, f32),
    /// Every change while typing.
    Typing(String),
    /// Typing has ended; the view now says what the field shows.
    Typed,
    Color(Color),
    /// A double click on a value that has a default.
    Reset,
    Drop(PathBuf),
    /// Escape, or a click outside a dialog's reach.
    Cancel,
}

pub trait View {
    fn build(&mut self, ui: &mut Ui);
    fn event(&mut self, window: &Window, id: Id, event: Event);
    /// A message posted to the window by another thread.
    fn message(&mut self, _window: &Window, _message: u32, _value: usize) {}
    /// Whether the window may close now.
    fn closing(&mut self, _window: &Window) -> bool {
        true
    }
}

/// Collects the parts of a window from back to front.
pub struct Ui<'a> {
    pub canvas: &'a Canvas,
    pub width: f32,
    pub height: f32,
    pub(crate) nodes: Vec<Node>,
    /// The visible part of the scrolled layer, and how long that layer is.
    pub(crate) viewport: Rect,
    pub(crate) extent: f32,
    pub(crate) page: u32,
    pub(crate) focus: Id,
    layer: Layer,
}

impl<'a> Ui<'a> {
    /// Measures a view without opening a window.
    pub fn layout(
        view: &mut dyn View,
        (width, height): (f32, f32),
        text_scale: f32,
    ) -> windows::core::Result<Vec<Node>> {
        let canvas = Canvas::new(1., text_scale)?;
        let mut ui = Ui::new(&canvas, width, height);
        view.build(&mut ui);
        Ok(ui.nodes)
    }

    pub(crate) fn new(canvas: &'a Canvas, width: f32, height: f32) -> Self {
        Self {
            canvas,
            width,
            height,
            nodes: Vec::new(),
            viewport: Rect::default(),
            extent: 0.,
            page: 0,
            focus: 0,
            layer: Layer::Fixed,
        }
    }

    /// Everything added from now on scrolls inside `viewport`. Another `page` starts at its top with a short slide.
    pub fn scroll(&mut self, viewport: Rect, page: u32) {
        self.layer = Layer::Scroll;
        self.viewport = viewport;
        self.page = page;
    }

    /// Names the page for a view that does not scroll. On another page the keyboard starts anew, at [`Self::focus`].
    pub fn page(&mut self, page: u32) {
        self.page = page;
    }

    /// Ends the scrolled part, whose lowest point is `extent`.
    pub fn end_scroll(&mut self, extent: f32) {
        self.layer = Layer::Fixed;
        self.extent = extent - self.viewport.y;
    }

    /// Everything added from now on belongs to a dialog. `focus` is its first choice.
    pub fn dialog(&mut self, focus: Id) {
        self.layer = Layer::Dialog;
        self.focus = focus;
        let all = Rect::new(0., 0., self.width, self.height);
        self.add(0, all, Kind::Smoke, "");
    }

    /// Where the keyboard starts in a new window and on another page.
    pub fn focus(&mut self, id: Id) {
        self.focus = id;
    }

    pub fn add(&mut self, id: Id, rect: Rect, kind: Kind, name: impl Into<String>) -> &mut Node {
        self.nodes.push(Node {
            id,
            rect,
            kind,
            name: name.into(),
            help: String::new(),
            enabled: true,
            layer: self.layer,
        });
        let last = self.nodes.len() - 1;
        &mut self.nodes[last]
    }

    /// Adds wrapped text and returns its height.
    pub fn text(&mut self, rect: Rect, text: &str, style: Style, tone: Tone) -> f32 {
        let height = self.canvas.measure(text, style, Some(rect.w)).1;
        let kind = Kind::Text { style, tone, align: Align::Left, wrap: true, heading: false };
        self.add(0, Rect { h: height, ..rect }, kind, text);
        height
    }

    pub fn heading(&mut self, rect: Rect, text: &str, style: Style) -> f32 {
        let height = self.canvas.measure(text, style, Some(rect.w)).1;
        let kind = Kind::Text { style, tone: Tone::Primary, align: Align::Left, wrap: true, heading: true };
        self.add(0, Rect { h: height, ..rect }, kind, text);
        height
    }

    pub fn icon(&mut self, rect: Rect, glyph: char, size: f32) {
        self.add(0, rect, Kind::Icon { glyph, size, tone: Tone::Primary }, "");
    }

    /// Greys out the part that was added last.
    pub fn disable_last(&mut self, disabled: bool) {
        if let Some(node) = self.nodes.last_mut() {
            node.enabled = !disabled;
        }
    }

    /// Width of a button that fits its label.
    pub fn button_width(&self, label: &str) -> f32 {
        (self.canvas.measure(label, Style::Body, None).0 + 24.).max(80.)
    }
}
