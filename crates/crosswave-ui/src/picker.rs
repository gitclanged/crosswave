//! The colour picker that opens from a colour button: a field of hues and saturations, a brightness slider and a box
//! for the colour's code. Every change is shown at once, so there is nothing to confirm.
use crate::{
    canvas::{Rect, Style},
    node::{Event, Id, Kind, Look, Tone, Track, Ui, View},
    theme::Color,
    window::Window,
};

/// A fully saturated, bright colour has all three at 1. The hue runs from 0 to 1.
pub fn hsv(hue: f32, saturation: f32, value: f32) -> Color {
    let channel = |offset: f32| {
        let k = (offset + hue.rem_euclid(1.) * 6.) % 6.;
        let share = value - value * saturation * k.min(4. - k).clamp(0., 1.);
        (share * 255.).round() as u8
    };
    Color::rgb(channel(5.), channel(3.), channel(1.))
}

/// Hue, saturation and value of a colour. Greys have no hue and keep `hue`; black also keeps `saturation`.
pub fn to_hsv(color: Color, hue: f32, saturation: f32) -> (f32, f32, f32) {
    let [r, g, b, _] = color.channels();
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let range = high - low;
    if high == 0. {
        return (hue, saturation, 0.);
    }
    if range == 0. {
        return (hue, 0., high);
    }
    let sixth = if high == r {
        ((g - b) / range).rem_euclid(6.)
    } else if high == g {
        (b - r) / range + 2.
    } else {
        (r - g) / range + 4.
    };
    (sixth / 6., range / high, high)
}

pub fn to_hex(color: Color) -> String {
    format!("#{:06x}", color.0 & 0xffffff)
}

/// Reads `#rrggbb`, `rrggbb` or the short form with three digits.
pub fn from_hex(text: &str) -> Option<Color> {
    let digits = text.trim().trim_start_matches('#');
    let digits = match digits.len() {
        6 => digits.to_owned(),
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        _ => return None,
    };
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(&digits, 16).ok().map(|rgb| Color(0xff000000 | rgb))
}

const FIELD: Id = 1;
const VALUE: Id = 2;
const CODE: Id = 3;
const RESET: Id = 4;

pub const SIZE: (f32, f32) = (288., 416.);

pub struct Picker {
    default: Color,
    hue: f32,
    saturation: f32,
    value: f32,
}

impl Picker {
    pub fn new(color: Color, default: Color) -> Self {
        let (hue, saturation, value) = to_hsv(color, 0., 0.);
        Self { default, hue, saturation, value }
    }

    fn set(&mut self, color: Color) {
        (self.hue, self.saturation, self.value) = to_hsv(color, self.hue, self.saturation);
    }

    fn color(&self) -> Color {
        hsv(self.hue, self.saturation, self.value)
    }
}

impl View for Picker {
    fn build(&mut self, ui: &mut Ui) {
        let (x, width) = (16., ui.width - 32.);
        let full = hsv(self.hue, self.saturation, 1.);
        let field = Kind::Spectrum { hue: self.hue, saturation: self.saturation, shown: full };
        ui.add(FIELD, Rect::new(x, 16., width, 256.), field, "Hue and saturation").help = to_hex(self.color());
        let step = (self.value * 255.).round() as i32;
        let slider = Kind::Slider {
            step,
            last: 255,
            page: 25,
            range: (0., 100.),
            value: f64::from((self.value * 100.).round()),
            curve: 1.,
            track: Track::Value(full),
        };
        ui.add(VALUE, Rect::new(x, 280., width, 32.), slider, "Brightness");
        let swatch = Rect::new(x, 324., 48., 32.);
        ui.add(0, swatch, Kind::Swatch { color: self.color() }, "");
        let box_width = 132.;
        let label = Rect::new(x + 60., 324., width - 60. - box_width - 12., 32.);
        let text = Kind::Text {
            style: Style::Body,
            tone: Tone::Primary,
            align: crate::canvas::Align::Right,
            wrap: false,
            heading: false,
        };
        ui.add(0, label, text, "Hex");
        let code = Kind::Field { text: to_hex(self.color()), numeric: false };
        ui.add(CODE, Rect::new(x + width - box_width, 324., box_width, 32.), code, "Hex colour code");
        let reset = Kind::Button { look: Look::Standard, glyph: None };
        let enabled = self.color() != self.default;
        ui.add(RESET, Rect::new(x, 368., width, 32.), reset, "Reset to default").enabled = enabled;
        ui.focus(FIELD);
    }

    fn event(&mut self, window: &Window, id: Id, event: Event) {
        let before = self.color();
        match (id, event) {
            (FIELD, Event::Point(hue, height)) => {
                self.hue = hue;
                self.saturation = 1. - height;
                // On black, no choice in the field would have any effect.
                if self.value == 0. {
                    self.value = 1.;
                }
            }
            (VALUE, Event::Step(step)) => self.value = step as f32 / 255.,
            (CODE, Event::Typing(text)) => {
                if let Some(color) = from_hex(text.trim()) {
                    self.set(color);
                }
            }
            (RESET, Event::Click) | (VALUE, Event::Reset) => self.set(self.default),
            _ => {}
        }
        if self.color() != before {
            window.tell_owner(Event::Color(self.color()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_round_trip() {
        for rgb in [0x000000, 0xffffff, 0x0b3d91, 0x5cb4e9, 0xff0000, 0x00ff00, 0x0000ff, 0x808080, 0x123456, 0xfe01a0]
        {
            let color = Color(0xff000000 | rgb);
            let (h, s, v) = to_hsv(color, 0., 0.);
            assert_eq!(hsv(h, s, v), color, "{rgb:06x}");
            assert_eq!(from_hex(&to_hex(color)), Some(color));
        }
    }

    #[test]
    fn greys_keep_the_chosen_hue() {
        assert_eq!(to_hsv(Color(0xff000000), 0.3, 0.7), (0.3, 0.7, 0.));
        assert_eq!(to_hsv(Color(0xffffffff), 0.3, 0.7), (0.3, 0., 1.));
    }

    #[test]
    fn codes_may_be_short_but_not_wrong() {
        assert_eq!(from_hex("#fff"), Some(Color(0xffffffff)));
        assert_eq!(from_hex(" 0B3d91 "), Some(Color(0xff0b3d91)));
        for bad in ["", "#", "#12345", "#12345g", "#+12345", "#1234567"] {
            assert_eq!(from_hex(bad), None, "{bad}");
        }
    }
}
