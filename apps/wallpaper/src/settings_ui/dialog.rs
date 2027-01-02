//! What all dialogs of the settings window have in common.
use crosswave_ui::{Id, Kind, Look, Rect, Style, Tone, Ui};

const MARGIN: f32 = 24.;
const FOOTER: f32 = 80.;

pub struct Dialog<'a> {
    pub width: f32,
    pub title: &'a str,
    /// A text field above the text: its number, its name and what is in it.
    pub field: Option<(Id, &'a str, &'a str)>,
    pub text: &'a [(&'a str, Style, Tone)],
    /// Further things to do, below the text.
    pub links: &'a [(Id, &'a str)],
    pub yes: (Id, &'a str),
    pub ready: bool,
    pub no: Option<(Id, &'a str)>,
    /// Where the keyboard starts.
    pub focus: Id,
}

impl Dialog<'_> {
    pub fn build(&self, ui: &mut Ui) {
        ui.dialog(self.focus);
        let width = self.width.min(ui.width - 48.);
        let inner = width - MARGIN * 2.;
        let title = ui.canvas.measure(self.title, Style::Subtitle, Some(inner)).1;
        let heights: Vec<_> =
            self.text.iter().map(|(text, style, _)| ui.canvas.measure(text, *style, Some(inner)).1).collect();
        let text = heights.iter().sum::<f32>() + 8. * heights.len().saturating_sub(1) as f32;
        let field = if self.field.is_some() { 44. } else { 0. };
        let links = if self.links.is_empty() { 0. } else { 44. };
        let height = MARGIN + title + 12. + field + text + links + MARGIN + FOOTER;
        let (x, top) = ((ui.width - width) / 2., (ui.height - height) / 2.);
        ui.add(0, Rect::new(x, top, width, height), Kind::Dialog { footer: FOOTER }, self.title);
        let (x, mut y) = (x + MARGIN, top + MARGIN);
        ui.heading(Rect::new(x, y, inner, 0.), self.title, Style::Subtitle);
        y += title + 12.;
        if let Some((id, name, text)) = self.field {
            ui.add(id, Rect::new(x, y, inner, 32.), Kind::Field { text: text.to_owned(), numeric: false }, name);
            y += field;
        }
        for ((text, style, tone), height) in self.text.iter().zip(heights) {
            ui.text(Rect::new(x, y, inner, 0.), text, *style, *tone);
            y += height + 8.;
        }
        // The text of a link starts where the other text does.
        let mut left = x - 12.;
        for (id, label) in self.links {
            let place = Rect::new(left, y + 4., ui.button_width(label), 32.);
            ui.add(*id, place, Kind::Button { look: Look::Link, glyph: None }, *label);
            left += place.w + 4.;
        }
        let first = Rect::new(x, top + height - FOOTER + 24., (inner - 8.) / 2., 32.);
        let second = first.offset(first.w + 8., 0.);
        // A single button is on the right, as in the dialogs of Windows.
        let place = if self.no.is_some() { first } else { second };
        ui.add(self.yes.0, place, Kind::Button { look: Look::Accent, glyph: None }, self.yes.1).enabled = self.ready;
        if let Some((id, label)) = self.no {
            ui.add(id, second, Kind::Button { look: Look::Standard, glyph: None }, label);
        }
    }
}
