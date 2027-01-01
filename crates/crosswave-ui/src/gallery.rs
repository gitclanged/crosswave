//! Draws the controls without a window, in every theme. With `CROSSWAVE_GALLERY=folder` the pictures are kept as BMP
//! files to look at.
use crate::{
    canvas::{Align, Canvas, Rect, Style, pixels},
    draw::{Painter, State},
    glyph,
    menu::{self, Item, List, Menu},
    motion::Motion,
    node::{Kind, Layer, Look, Tone, Track, Ui, View},
    picker::{Picker, SIZE},
    theme::{Color, Theme},
    window::Window,
};
use std::rc::Rc;
use windows::Win32::Foundation::RECT;

const BLUE: [u32; 7] = [0x99ebff, 0x4cc2ff, 0x0091f8, 0x0078d4, 0x0067c0, 0x003e92, 0x001a68];

struct Controls;

impl View for Controls {
    fn build(&mut self, ui: &mut Ui) {
        ui.heading(Rect::new(16., 12., 300., 0.), "Controls", Style::Title);
        let mut y = 60.;
        let mut at = |h: f32| {
            y += h + 8.;
            y - h - 8.
        };
        let button = |look| Kind::Button { look, glyph: None };
        for (i, look) in [Look::Standard, Look::Accent, Look::Subtle, Look::Link].into_iter().enumerate() {
            let place = Rect::new(16. + i as f32 * 90., 60., 82., 32.);
            ui.add(1 + i as u32, place, button(look), "Button");
            ui.add(5 + i as u32, place.offset(0., 40.), button(look), "Button").enabled = false;
        }
        at(72.);
        for on in [false, true] {
            let row = at(32.);
            for (i, enabled) in [true, false].into_iter().enumerate() {
                let x = 16. + i as f32 * 190.;
                ui.add(20, Rect::new(x, row, 80., 32.), Kind::Toggle { on }, "Toggle").enabled = enabled;
                ui.add(21, Rect::new(x + 90., row, 90., 32.), Kind::Check { on }, "Check").enabled = enabled;
            }
        }
        let row = at(32.);
        let options: Rc<[&str]> = Rc::new(["First", "Second"]);
        ui.add(30, Rect::new(16., row, 130., 32.), Kind::Combo { options, index: 1, groups: Rc::default() }, "Combo");
        ui.add(31, Rect::new(154., row, 90., 32.), Kind::Field { text: "0.25".into(), numeric: true }, "Field");
        let color = Color::rgb(20, 120, 220);
        ui.add(32, Rect::new(252., row, 88., 32.), Kind::Color { color, default: color }, "Colour");
        for (step, track) in [(30, Track::Plain), (70, Track::Value(color))] {
            let slider = Kind::Slider { step, last: 100, page: 10, range: (0., 1.), value: 0., curve: 1., track };
            ui.add(40, Rect::new(16., at(32.), 324., 32.), slider, "Slider");
        }
        let area = Rect::new(16., at(68.), 350., 68.);
        ui.add(0, area, Kind::Card, "");
        ui.icon(Rect::new(34., area.y, 20., 68.), glyph::WAVE, 20.);
        ui.text(Rect::new(74., area.y + 16., 200., 0.), "A card", Style::Body, Tone::Primary);
        ui.text(Rect::new(74., area.y + 36., 200., 0.), "With a description", Style::Caption, Tone::Secondary);
        ui.add(50, Rect::new(16., at(68.), 350., 68.), Kind::CardButton { glyph: glyph::CHEVRON_RIGHT }, "Another");
        for (i, selected) in [true, false].into_iter().enumerate() {
            let tab = Kind::Tab { glyph: glyph::COLOUR, selected };
            ui.add(60 + i as u32, Rect::new(16. + i as f32 * 176., at(0.), 170., 36.), tab, "Page");
        }
        at(32.);
        ui.add(0, Rect::new(16., at(8.), 350., 4.), Kind::Progress { fraction: Some(0.4) }, "");
        let centred = Kind::Text {
            style: Style::Caption,
            tone: Tone::Critical,
            align: Align::Center,
            wrap: false,
            heading: false,
        };
        ui.add(0, Rect::new(16., at(20.), 350., 16.), centred, "Something went wrong");
    }

    fn event(&mut self, _: &Window, _: u32, _: crate::node::Event) {}
}

/// Returns how many different colours the picture has.
fn draw(name: &str, view: &mut dyn View, theme: &Theme, scale: f32, (width, height): (f32, f32)) -> usize {
    let mut canvas = Canvas::new(scale, 1.).unwrap();
    let nodes = {
        let mut ui = Ui::new(&canvas, width, height);
        view.build(&mut ui);
        ui.nodes
    };
    let size = ((width * scale).round() as i32, (height * scale).round() as i32);
    let all = RECT { right: size.0, bottom: size.1, ..Default::default() };
    let menu = name.starts_with("menu");
    let image = pixels(&mut canvas, size, &all, |canvas, clip| {
        canvas.fill(clip, 0., if menu { theme.flyout } else { theme.base });
        let mut motion = Motion::new(false);
        let mut painter = Painter { canvas, theme, motion: &mut motion };
        for layer in [Layer::Fixed, Layer::Scroll, Layer::Dialog] {
            for node in nodes.iter().filter(|n| n.layer == layer) {
                // The pointer rests on the second line of a menu.
                painter.draw(node, node.rect, State { hover: menu && node.id == 2, ..Default::default() });
            }
        }
    })
    .unwrap();
    if let Some(folder) = std::env::var_os("CROSSWAVE_GALLERY") {
        let mut file = b"BM".to_vec();
        for value in [54 + image.len() as u32 * 4, 0, 54, 40, size.0 as u32, -size.1 as u32, 1 | 32 << 16] {
            file.extend(value.to_le_bytes());
        }
        file.resize(54, 0);
        file.extend(image.iter().flat_map(|p| p.to_le_bytes()));
        std::fs::write(std::path::Path::new(&folder).join(format!("{name}.bmp")), file).unwrap();
    }
    let mut colours = image;
    colours.sort_unstable();
    colours.dedup();
    colours.len()
}

#[test]
fn every_theme_draws_controls_menus_and_the_colour_picker() {
    let accent = BLUE.map(|rgb| Color(0xff000000 | rgb));
    let themes = [("light", Theme::light(accent)), ("dark", Theme::dark(accent)), ("contrast", Theme::contrast())];
    for (name, theme) in themes {
        for scale in [1., 1.5] {
            let percent = scale * 100.;
            assert!(draw(&format!("controls-{name}-{percent}"), &mut Controls, &theme, scale, (382., 580.)) > 50);
            let items = vec![
                Item::new(1, "Settings"),
                Item::new(2, "Pause"),
                Item::checked(3, "Start with Windows", true),
                Item::Divider,
                Item::new(4, "Open settings folder"),
                Item::new(5, "About Crosswave"),
                Item::Divider,
                Item::new(6, "Exit"),
            ];
            let size = menu::size(&items, &Canvas::new(scale, 1.).unwrap());
            let mut menu = Menu::new(items, false);
            assert!(draw(&format!("menu-{name}-{percent}"), &mut menu, &theme, scale, size) > 20);
            let groups = Rc::new([(1, "Yours"), (3, "Built in")]);
            let mut list = List::new(Rc::new(["Auto", "My own settings", "Late night", "Silk", "Embers"]), 2, groups);
            let size = (190., list.height());
            assert!(draw(&format!("menu-list-{name}-{percent}"), &mut list, &theme, scale, size) > 20);
            let mut picker = Picker::new(Color::rgb(11, 61, 145), Color::rgb(0, 0, 0));
            assert!(draw(&format!("picker-{name}-{percent}"), &mut picker, &theme, scale, SIZE) > 1000);
        }
    }
}
