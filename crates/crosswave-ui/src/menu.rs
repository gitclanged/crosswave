//! Drop-down lists and menus.
use crate::{
    canvas::{Canvas, Rect, Style},
    node::{Event, Id, Kind, Tone, Ui, View},
    window::{Window, run},
};
use std::{cell::Cell, rc::Rc};
use windows::core::Result;

const PITCH: f32 = 37.;
const TALLEST: f32 = 504.;
/// Height of a heading with the line above it.
const HEADING: f32 = 36.;

/// The open list of a drop-down box.
pub(crate) struct List {
    options: Rc<[&'static str]>,
    index: usize,
    groups: Rc<[(usize, &'static str)]>,
}

impl List {
    pub fn new(options: Rc<[&'static str]>, index: usize, groups: Rc<[(usize, &'static str)]>) -> Self {
        Self { options, index, groups }
    }

    fn full(&self) -> f32 {
        self.top(self.options.len()) + 4.
    }

    fn top(&self, row: usize) -> f32 {
        let headings = self.groups.iter().filter(|(first, _)| *first <= row).count();
        4. + row as f32 * PITCH + headings as f32 * HEADING
    }

    pub fn height(&self) -> f32 {
        self.full().min(TALLEST)
    }

    /// Distance between the top of the list and the middle of a row.
    pub fn middle(&self, index: usize) -> f32 {
        (self.top(index) + PITCH / 2.).min(self.height() - PITCH / 2. - 4.)
    }
}

impl View for List {
    fn build(&mut self, ui: &mut Ui) {
        ui.scroll(Rect::new(0., 0., ui.width, ui.height), 1);
        for (i, option) in self.options.iter().enumerate() {
            let top = self.top(i);
            if let Some((_, heading)) = self.groups.iter().find(|(first, _)| *first == i) {
                let y = top - HEADING;
                if i > 0 {
                    ui.add(0, Rect::new(0., y + 2., ui.width, 1.), Kind::Divider, "");
                }
                ui.text(Rect::new(17., y + 13., ui.width - 34., 0.), heading, Style::Caption, Tone::Secondary);
            }
            let row = Rect::new(5., top + 2., ui.width - 10., PITCH - 4.);
            ui.add(i as Id + 1, row, Kind::Row { selected: i == self.index }, *option);
        }
        ui.end_scroll(self.full());
        ui.focus(self.index as Id + 1);
    }

    fn event(&mut self, window: &Window, id: Id, event: Event) {
        if event == Event::Click {
            window.tell_owner(Event::Choice(id as usize - 1));
        }
    }
}

/// One line of a menu.
#[derive(Clone)]
pub enum Item {
    Action { id: Id, text: String, glyph: Option<char>, checked: Option<bool>, enabled: bool },
    Divider,
}

impl Item {
    pub fn new(id: Id, text: impl Into<String>) -> Self {
        Self::Action { id, text: text.into(), glyph: None, checked: None, enabled: true }
    }

    /// A line that can be switched on and off.
    pub fn checked(id: Id, text: impl Into<String>, on: bool) -> Self {
        Self::Action { id, text: text.into(), glyph: None, checked: Some(on), enabled: true }
    }

    fn height(&self) -> f32 {
        if matches!(self, Self::Divider) { 5. } else { 32. }
    }
}

/// The point of the screen at which a menu opens.
#[derive(Clone, Copy, Debug)]
pub struct MenuAnchor {
    pub x: i32,
    pub y: i32,
    /// Whether the menu lies above the point.
    pub above: bool,
}

pub(crate) struct Menu {
    items: Vec<Item>,
    chosen: Rc<Cell<Option<Id>>>,
    keyboard: bool,
}

impl Menu {
    pub fn new(items: Vec<Item>, keyboard: bool) -> Self {
        Self { items, chosen: Rc::default(), keyboard }
    }
}

pub(crate) fn size(items: &[Item], canvas: &Canvas) -> (f32, f32) {
    let width = |item: &Item| match item {
        Item::Action { text, .. } => canvas.measure(text, Style::Body, None).0,
        Item::Divider => 0.,
    };
    let widest = items.iter().map(width).fold(0., f32::max);
    ((widest + 39. + 24. + 8.).ceil().max(160.), items.iter().map(Item::height).sum::<f32>() + 4.)
}

impl View for Menu {
    fn build(&mut self, ui: &mut Ui) {
        ui.scroll(Rect::new(0., 0., ui.width, ui.height), 1);
        let mut y = 2.;
        for item in &self.items {
            match item {
                Item::Divider => {
                    ui.add(0, Rect::new(0., y + 2., ui.width, 1.), Kind::Divider, "");
                }
                Item::Action { id, text, glyph, checked, enabled } => {
                    let kind = Kind::MenuItem { glyph: *glyph, checked: *checked };
                    ui.add(*id, Rect::new(4., y + 2., ui.width - 8., 28.), kind, text.as_str()).enabled = *enabled;
                    if self.keyboard {
                        ui.focus(*id);
                        self.keyboard = false;
                    }
                }
            }
            y += item.height();
        }
        ui.end_scroll(y + 2.);
    }

    fn event(&mut self, window: &Window, id: Id, event: Event) {
        match event {
            Event::Click => self.chosen.set(Some(id)),
            Event::Cancel => {}
            _ => return,
        }
        window.close();
    }
}

/// Shows a menu and waits for a choice. Runs its own message loop, so it needs a thread without other windows.
pub fn show(items: Vec<Item>, anchor: MenuAnchor, keyboard: bool) -> Result<Option<Id>> {
    let lines = items.clone();
    let menu = Menu::new(items, keyboard);
    let chosen = menu.chosen.clone();
    let _window = Window::open_menu(Box::new(menu), |canvas| size(&lines, canvas), anchor)?;
    run();
    Ok(chosen.get())
}
