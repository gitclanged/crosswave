//! The settings window: pages on the left, cards on the right. Every change is applied at once.
use super::{
    Action, Editor, FRONT, Snapshot,
    dialog::Dialog,
    export::Export,
    library::{Library, Row},
    model::{self, Page, Scale},
};
use crate::startup;
use crosswave_core::{
    displays::{self, Display},
    presets::{self, Presets},
    settings::{DESCRIPTORS, Descriptor, Kind as Setting, MUSIC_MANUAL, PICTURE, Rgb, Settings},
};
use crosswave_ui::{
    Color, Event, Id, Kind, Look, Options, Rect, Style, Tone, Track, Ui, View, Window, glyph, run as run_windows,
};
use std::{collections::HashMap, rc::Rc};

const PANE: f32 = 232.;
const MARGIN: f32 = 28.;
/// Wider cards would put too much space between a label and its control.
const WIDEST: f32 = 1000.;
/// On cards narrower than this, the control goes below its label.
const NARROW: f32 = 476.;
const TOP: f32 = 76.;
const GAP: f32 = 4.;

const TABS: Id = 10;
const RESET: Id = 100;
const STARTUP: Id = 101;
const FIRMWARE: Id = 102;
const FILE: Id = 103;
const RESET_ALL: Id = 104;
const DISPLAY: Id = 105;
const SHOWN: Id = 106;
const FOLLOW: Id = 107;
const ADOPT: Id = 108;
const SAVE: Id = 109;
const RENAME: Id = 110;
const DELETE: Id = 111;
const ALIGN: Id = 112;
const EXPORT: Id = 113;
const YES: Id = 200;
const NO: Id = 201;
const NAME: Id = 202;
/// Each setting has two numbers: for its control and for the box with its value.
const CONTROLS: Id = 1000;

#[derive(Clone, Copy, PartialEq)]
enum Question {
    ResetPage,
    ResetAll,
    SavePreset,
    RenamePreset,
    DeletePreset,
}

struct Panel {
    editor: Editor,
    page: usize,
    display: String,
    question: Option<Question>,
    /// The dialog about Wallpaper Engine.
    export: Option<Export>,
    startup: bool,
    options: Vec<Rc<[&'static str]>>,
    library: Library,
    /// The preset that was chosen last, even if its settings have been changed since.
    preset: String,
    /// The name in the dialog for it.
    name: String,
    /// Where *Change* has made the user's own strength that of a stronger preset: the strength before and after.
    raised: HashMap<String, [f32; 2]>,
}

pub fn run(editor: Editor, page: Page) -> crate::Result<()> {
    let options = DESCRIPTORS
        .iter()
        .map(|d| match d.kind {
            Setting::Choice { options, .. } => options.iter().map(|(_, label)| *label).collect(),
            _ => Rc::default(),
        })
        .collect();
    let page = model::pages().iter().position(|p| *p == page).unwrap_or(0);
    let model = editor.snapshot();
    let library = Library::open(&model.path);
    let preset = library.presets().current(&model.settings).unwrap_or_default().to_owned();
    let panel = Panel {
        editor: editor.clone(),
        page,
        display: String::new(),
        question: None,
        export: None,
        startup: startup::enabled(),
        options,
        library,
        preset,
        name: String::new(),
        raised: HashMap::new(),
    };
    let window = Window::open(
        &Options { title: "Crosswave settings", size: (980., 700.), min: Some((640., 420.)), files: false },
        Box::new(panel),
    )?;
    editor.attach(window.hwnd());
    window.show();
    run_windows();
    editor.attach(Default::default());
    Ok(())
}

/// Stacks the cards of a page.
struct Stack {
    x: f32,
    w: f32,
    y: f32,
}

impl Stack {
    /// Adds a card and returns the place for its control, which is `control` wide.
    fn card(&mut self, ui: &mut Ui, icon: char, label: &str, help: &str, control: f32, enabled: bool) -> Rect {
        let narrow = self.w < NARROW && control > 0.;
        let left = self.x + 58.;
        let room = if narrow || control == 0. { self.w - 58. - 16. } else { self.w - 58. - 24. - control - 16. };
        let label_height = ui.canvas.measure(label, Style::Body, Some(room)).1;
        let help_height = if help.is_empty() { 0. } else { ui.canvas.measure(help, Style::Caption, Some(room)).1 };
        let text = label_height + help_height;
        let height = (text + 32.).max(68.) + if narrow { 44. } else { 0. };
        let card = Rect::new(self.x, self.y, self.w, height);
        ui.add(0, card, Kind::Card, "").enabled = enabled;
        let head = if narrow { height - 44. } else { height };
        ui.icon(Rect::new(self.x + 18., self.y, 20., head), icon, 20.);
        ui.disable_last(!enabled);
        let top = self.y + (head - text) / 2.;
        ui.text(Rect::new(left, top, room, 0.), label, Style::Body, Tone::Primary);
        ui.disable_last(!enabled);
        if !help.is_empty() {
            ui.text(Rect::new(left, top + label_height, room, 0.), help, Style::Caption, Tone::Secondary);
            ui.disable_last(!enabled);
        }
        self.y += height + GAP;
        if narrow {
            Rect::new(left, card.y + head, control.min(room), 32.)
        } else {
            Rect::new(card.right() - 16. - control, card.y + (height - 32.) / 2., control, 32.)
        }
    }

    fn button(&mut self, ui: &mut Ui, id: Id, icon: char, label: &str, help: &str, button: &str) {
        let width = ui.button_width(button);
        let place = self.card(ui, icon, label, help, width, true);
        ui.add(id, place, Kind::Button { look: Look::Standard, glyph: None }, button).help = label.to_owned();
    }

    fn toggle(&mut self, ui: &mut Ui, id: Id, icon: char, label: &str, help: &str, on: bool) {
        let place = self.card(ui, icon, label, help, 80., true);
        let switch = Rect::new(place.right() - 80., place.y, 80., 32.);
        ui.add(id, switch, Kind::Toggle { on }, label).help = help.to_owned();
    }

    fn heading(&mut self, ui: &mut Ui, text: &str) {
        self.y += 26.;
        self.y += ui.heading(Rect::new(self.x + 1., self.y, self.w, 0.), text, Style::BodyStrong) + 6.;
    }
}

fn shade(color: Rgb) -> Color {
    let [r, g, b] = color.0.map(|v| (v * 255.).round() as u8);
    Color::rgb(r, g, b)
}

impl Panel {
    fn page(&self) -> Page {
        model::pages()[self.page]
    }

    /// The display whose settings are shown, even if it is switched off right now.
    fn display<'a>(&self, model: &'a Snapshot) -> Option<&'a super::Screen> {
        model.screens.iter().find(|s| s.id == self.display).or_else(|| model.screens.first())
    }

    /// The display that the page is about, or nothing for all of them.
    fn place(&self, model: &Snapshot) -> String {
        let screen = self.display(model).filter(|_| self.page() == Page::Displays);
        screen.map_or_else(String::new, |screen| screen.id.clone())
    }

    /// What applies to the display that the page is about.
    fn settings(&self, model: &Snapshot) -> Settings {
        displays::settings_for(&model.displays, &self.place(model), &model.settings)
    }

    fn setting(&self, ui: &mut Ui, stack: &mut Stack, index: usize, settings: &Settings, note: Option<bool>) {
        let d = &DESCRIPTORS[index];
        let id = CONTROLS + index as Id * 2;
        let enabled = model::enabled(d, settings);
        let value = settings.get(d.key).unwrap_or_default();
        let help = match note {
            Some(true) if matches!(d.kind, Setting::Slider { .. }) => "Only on this display. Double-click to undo.",
            Some(true) => "Only on this display.",
            Some(false) => "Same as on all displays.",
            None => d.help,
        };
        let icon = model::icon(d.key);
        let label = &*if note.is_some() { model::full_label(d) } else { d.label.into() };
        let last = match d.kind {
            Setting::Toggle { .. } => {
                let place = stack.card(ui, icon, label, help, 80., enabled);
                ui.add(id, place, Kind::Toggle { on: value == "true" }, label)
            }
            Setting::Slider { min, max, .. } => {
                let scale = Scale::for_kind(d.kind).expect("a slider");
                let step = scale.position(&value).unwrap_or(0);
                let wide = if stack.w < 620. { 200. } else { 264. };
                let place = stack.card(ui, icon, label, help, wide, enabled);
                let (field, gap) = (68., 12.);
                let slider = Kind::Slider {
                    step,
                    last: scale.last,
                    page: (scale.last / 10).max(1),
                    range: (min.into(), max.into()),
                    value: value.parse().unwrap_or_default(),
                    curve: scale.curve,
                    track: Track::Plain,
                };
                let line = Rect::new(place.x, place.y, place.w - field - gap, 32.);
                let node = ui.add(id, line, slider, label);
                node.enabled = enabled;
                help.clone_into(&mut node.help);
                let place = Rect::new(place.right() - field, place.y, field, 32.);
                ui.add(id + 1, place, Kind::Field { text: value, numeric: true }, label)
            }
            Setting::Color { default } => {
                let place = stack.card(ui, icon, label, help, 88., enabled);
                let color = Rgb::parse(&value).unwrap_or(default);
                let kind = Kind::Color { color: shade(color), default: shade(default) };
                ui.add(id, Rect::new(place.right() - 88., place.y, 88., 32.), kind, label)
            }
            Setting::Choice { options, default } => {
                let mut labels = self.options[index].clone();
                let mut index = options.iter().position(|(v, _)| *v == value).unwrap_or(default);
                let mut groups = Rc::default();
                if d.key == "music_mode" {
                    let list = self.library.rows(&self.place(&self.editor.snapshot()), settings);
                    (labels, index, groups) = (list.labels, list.index, list.groups);
                }
                let widest = labels.iter().map(|l| ui.canvas.measure(l, Style::Body, None).0).fold(0., f32::max);
                let width = (widest + 54.).ceil().clamp(120., 320.);
                let place = stack.card(ui, icon, label, help, width, enabled);
                ui.add(id, place, Kind::Combo { options: labels, index, groups }, label)
            }
        };
        last.enabled = enabled;
        help.clone_into(&mut last.help);
    }

    fn group(
        &self,
        ui: &mut Ui,
        stack: &mut Stack,
        group: &str,
        settings: &Settings,
        note: impl Fn(&str) -> Option<bool>,
    ) {
        for (index, d) in DESCRIPTORS.iter().enumerate().filter(|(_, d)| model::listed(d, group)) {
            if model::visible(d, settings) {
                self.setting(ui, stack, index, settings, note(d.key));
            }
            if d.key == "music_mode" && settings.music_enabled {
                self.preset_cards(ui, stack, settings);
            }
        }
    }

    /// What can be done with the chosen look.
    fn preset_cards(&self, ui: &mut Ui, stack: &mut Stack, settings: &Settings) {
        if settings.has_preset() {
            let help = "Copies it to your own settings, in place of what you had there.";
            stack.button(ui, ADOPT, glyph::EDIT, "Change this preset", help, "Change");
        } else if settings.music_mode == MUSIC_MANUAL {
            if let Some(name) = self.library.presets().current(settings) {
                let (rename, delete) = (ui.button_width("Rename"), ui.button_width("Delete"));
                let help = "Change anything below, then save it again under this or another name.";
                let place = stack.card(ui, glyph::SAVE, name, help, rename + 8. + delete, true);
                let button = Kind::Button { look: Look::Standard, glyph: None };
                name.clone_into(&mut ui.add(RENAME, Rect { w: rename, ..place }, button.clone(), "Rename").help);
                let place = Rect { x: place.x + rename + 8., w: delete, ..place };
                name.clone_into(&mut ui.add(DELETE, place, button, "Delete").help);
            } else {
                let help = "Keeps your settings for the visualizer under a name in the list above.";
                stack.button(ui, SAVE, glyph::SAVE, "Save as a preset", help, "Save");
            }
        }
        if let Some(problem) = &self.library.problem {
            stack.card(ui, glyph::INFO, "Your presets", problem, 0., true);
        }
    }

    fn displays_page(&self, ui: &mut Ui, stack: &mut Stack, model: &Snapshot) {
        if let Some(i) = DESCRIPTORS
            .iter()
            .position(|d| d.group == Page::Displays.title() && !crosswave_core::settings::alignment_key(d.key))
        {
            self.setting(ui, stack, i, &model.settings, None);
        }
        if model.settings.seamless
            && model.can_align
            && model.screens.iter().any(|s| displays::shown(&model.displays, &s.id))
        {
            stack.button(
                ui,
                ALIGN,
                glyph::POSITION,
                "Align displays",
                "Move and scale the picture in full screen, then check the timing.",
                "Align",
            );
        }
        let Some(screen) = self.display(model) else { return };
        let own = model.displays.iter().find(|d| d.id == screen.id);
        let names: Rc<[&'static str]> = model.names.clone();
        let index = model.screens.iter().position(|s| s.id == screen.id).unwrap_or(0);
        let width = (names.iter().map(|n| ui.canvas.measure(n, Style::Body, None).0).fold(0., f32::max) + 54.)
            .ceil()
            .clamp(120., 320.);
        let mut help = format!("{} × {} pixels", screen.width, screen.height);
        if screen.hz > 0 {
            help += &format!(", {} Hz", screen.hz);
        }
        let place = stack.card(ui, glyph::DISPLAY, "Display", &help, width, true);
        ui.add(DISPLAY, place, Kind::Combo { options: names, index, groups: Rc::default() }, "Display").help = help;
        let shown = own.is_none_or(|d| d.shown);
        let help = "When off, this display keeps the Windows wallpaper.";
        stack.toggle(ui, SHOWN, glyph::POWER, "Show Crosswave on this display", help, shown);
        if model.settings.seamless {
            if shown {
                let settings = own.map_or_else(Settings::default, |d| d.apply(&Settings::DEFAULT));
                let info = format!("Scale {:.1}%   ·   Delay {} ms", settings.desk_scale * 100., settings.desk_delay);
                stack.card(ui, glyph::CLOCK, "Alignment", &info, 0., true);
            }
            return;
        }
        stack.heading(ui, "Only for this display");
        let settings = own.map_or_else(|| model.settings.clone(), |d| d.apply(&model.settings));
        for key in PICTURE {
            let Some(index) = DESCRIPTORS.iter().position(|d| d.key == *key) else { continue };
            self.setting(ui, stack, index, &settings, Some(own.is_some_and(|d| d.changed(key))));
        }
        stack.heading(ui, "Music");
        self.group(ui, stack, "Music", &settings, |key| Some(own.is_some_and(|d| d.changed(key))));
        stack.y += 12.;
        let label = "Use the same settings as all displays";
        let place = Rect::new(stack.x, stack.y, ui.button_width(label), 32.);
        ui.add(FOLLOW, place, Kind::Button { look: Look::Standard, glyph: None }, label).enabled =
            own.is_some_and(|d| !d.shown || d.has_own_picture());
        stack.y += 32.;
    }

    fn general_page(&self, ui: &mut Ui, stack: &mut Stack, model: &Snapshot) {
        let help = "Crosswave starts when you sign in.";
        stack.toggle(ui, STARTUP, glyph::POWER, "Start with Windows", help, self.startup);
        let help = "The wave is made from your own copy of the PS3 update.";
        stack.button(ui, FIRMWARE, glyph::OPEN_FILE, "PS3 update file", help, "Choose another file");
        let help = "Puts the wave there, with your present look and presets.";
        stack.button(ui, EXPORT, glyph::SHARE, "Wallpaper Engine", help, "Export");
        let path = model.path.display().to_string();
        stack.button(ui, FILE, glyph::SETTINGS, "Settings file", &path, "Open");
        let help = "Sets everything back to the original look, on all displays.";
        stack.button(ui, RESET_ALL, glyph::UNDO, "Reset all settings", help, "Reset");
        stack.heading(ui, "About");
        let title = concat!("Crosswave ", env!("CARGO_PKG_VERSION"));
        let help = "The PS3 menu background, made from your own PS3 update file.\n\
                    Free software under the MIT License. Not affiliated with Sony.\n\
                    Source and licenses: github.com/gitclanged/crosswave";
        stack.card(ui, glyph::INFO, title, help, 0., true);
    }

    fn ask(&self, ui: &mut Ui, question: Question) {
        let taken = self.library.presets().taken(&presets::clean(&self.name));
        let other = taken.is_some_and(|name| name != self.preset);
        let (title, text, button) = match question {
            Question::ResetPage if self.page() == Page::Group("Music") => (
                "Reset music?".to_owned(),
                "All settings on this page go back to the original look. Your saved presets stay.",
                "Reset",
            ),
            Question::ResetPage => (
                format!("Reset {}?", self.page().title().to_lowercase()),
                "All settings on this page go back to the original look.",
                "Reset",
            ),
            Question::ResetAll => (
                "Reset all settings?".to_owned(),
                "Everything goes back to the original look, on all displays. Only your saved presets stay. You cannot undo \
                 this.",
                "Reset",
            ),
            Question::SavePreset if taken.is_some() => {
                ("Save as a preset".to_owned(), "This replaces your preset with the same name.", "Replace")
            }
            Question::SavePreset => {
                ("Save as a preset".to_owned(), "It will be in the list, above the built-in presets.", "Save")
            }
            Question::RenamePreset if other => {
                ("Rename the preset".to_owned(), "Another of your presets has this name.", "Rename")
            }
            Question::RenamePreset => ("Rename the preset".to_owned(), "Choose a new name.", "Rename"),
            Question::DeletePreset => (
                format!("Delete “{}”?", self.preset),
                "The wallpaper keeps its look, but the preset leaves the list. You cannot undo this.",
                "Delete",
            ),
        };
        let named = matches!(question, Question::SavePreset | Question::RenamePreset);
        let ready = !named || !(presets::clean(&self.name).is_empty() || (question == Question::RenamePreset && other));
        Dialog {
            width: 400.,
            title: &title,
            field: named.then_some((NAME, "Name", self.name.as_str())),
            text: &[(text, Style::Body, Tone::Primary)],
            links: &[],
            yes: (YES, button),
            ready,
            no: Some((NO, "Cancel")),
            focus: if named { NAME } else { NO },
        }
        .build(ui);
    }

    fn answer(&mut self, question: Question) {
        let name = presets::clean(&self.name);
        match question {
            Question::ResetPage => {
                if let Page::Group(group) = self.page() {
                    self.editor.edit(|settings, _| model::reset(settings, group));
                }
            }
            Question::ResetAll => self.editor.edit(|settings, displays| {
                *settings = Settings::default();
                displays.clear();
            }),
            Question::SavePreset => {
                let settings = self.settings(&self.editor.snapshot());
                if self.library.change(|presets| presets.save(&name, &settings)) {
                    self.preset = name;
                }
            }
            Question::RenamePreset => {
                if self.library.change(|presets| presets.rename(&self.preset, &name)) {
                    self.preset = name;
                }
            }
            Question::DeletePreset => {
                if self.library.change(|presets| presets.remove(&self.preset)) {
                    self.preset.clear();
                }
            }
        }
    }

    /// Opens a dialog about the chosen preset.
    fn ask_preset(&mut self, question: Question) {
        let current = self.library.presets().current(&self.settings(&self.editor.snapshot())).map(str::to_owned);
        if let Some(current) = current {
            self.preset = current;
        }
        self.name = if self.library.presets().taken(&self.preset).is_some() {
            self.preset.clone()
        } else {
            self.library.free_name()
        };
        self.question = Some(question);
    }

    /// Takes the visualizer's look from the list of presets, for all displays or only for one.
    fn take(&mut self, choose: impl FnOnce(&mut Presets, &str, &mut Settings)) {
        let model = self.editor.snapshot();
        let (place, mut settings) = (self.place(&model), self.settings(&model));
        if !self.library.change(|presets| choose(presets, &place, &mut settings)) {
            return;
        }
        if self.page() == Page::Displays {
            self.own(|display, shared| display.take_music(&settings, shared));
        } else {
            self.editor.edit(|shared, _| *shared = shared.with_music_from(&settings));
        }
    }

    fn choose_look(&mut self, d: &Descriptor, index: usize) {
        let model = self.editor.snapshot();
        let list = self.library.rows(&self.place(&model), &self.settings(&model));
        match list.rows.get(index) {
            Some(Row::Saved(name)) => {
                self.take(|presets, place, settings| presets.choose(name, place, settings));
                (*name).clone_into(&mut self.preset);
            }
            Some(&Row::Mode(MUSIC_MANUAL)) => self.take(Presets::choose_own),
            Some(&Row::Mode(mode)) => {
                if let Setting::Choice { options, .. } = d.kind
                    && let Some((value, _)) = options.get(mode)
                {
                    let (place, own) = (self.place(&model), self.settings(&model));
                    if own.music_mode == MUSIC_MANUAL && self.library.presets().current(&own).is_some() {
                        // The user's own settings, which the saved preset has replaced, come back with the change.
                        self.take(|presets, place, settings| presets.choose_mode(mode, place, settings));
                    } else {
                        self.change(d, Some(value));
                    }
                    // Not earlier: with another strength, nobody would know the saved preset. What has just come back may also
                    // have a strength of its own.
                    if let Some([before, after]) = self.raised.remove(&place)
                        && self.settings(&self.editor.snapshot()).music_strength == after
                        && let Some(strength) = DESCRIPTORS.iter().find(|d| d.key == "music_strength")
                    {
                        // Every other preset would be that strong too.
                        self.change(strength, Some(&before.to_string()));
                    }
                }
            }
            None => {}
        }
    }

    /// Changes a setting, for all displays or only for the one that is being looked at.
    fn change(&self, d: &Descriptor, value: Option<&str>) {
        if self.page() != Page::Displays || d.group == Page::Displays.title() {
            return self.editor.edit(|settings, _| {
                let default = Settings::default().get(d.key).unwrap_or_default();
                let _ = settings.set(d.key, value.unwrap_or(&default));
            });
        }
        self.own(|display, shared| {
            if let Some(value) = value {
                let _ = display.set(d.key, value);
            }
            // Back at the value of all displays, this one follows them again. Lists and switches have no other way.
            if value.is_none() || display.apply(shared).get(d.key) == shared.get(d.key) {
                display.follow(d.key);
            }
        });
    }

    fn own(&self, change: impl FnOnce(&mut Display, &Settings)) {
        let model = self.editor.snapshot();
        let Some(screen) = self.display(&model) else { return };
        self.editor.edit(|settings, displays| {
            let index = displays.iter().position(|d| d.id == screen.id).unwrap_or_else(|| {
                displays.push(Display::new(&screen.id, &screen.name));
                displays.len() - 1
            });
            change(&mut displays[index], settings);
            if displays[index].is_plain() {
                displays.remove(index);
            }
        });
    }

    fn adopt_preset(&mut self) {
        let model = self.editor.snapshot();
        let (place, before) = (self.place(&model), self.settings(&model).music_strength);
        if self.page() == Page::Displays {
            self.own(Display::adopt_preset);
        } else {
            self.editor.edit(|settings, _| settings.adopt_preset());
        }
        let after = self.settings(&self.editor.snapshot()).music_strength;
        if after != before {
            self.raised.insert(place, [before, after]);
        }
    }

    fn setting_event(&mut self, id: Id, event: Event) {
        let Some(d) = DESCRIPTORS.get(((id - CONTROLS) / 2) as usize) else { return };
        if let ("music_mode", Event::Choice(index)) = (d.key, &event) {
            return self.choose_look(d, *index);
        }
        let value = match (d.kind, event) {
            (_, Event::Reset) => return self.change(d, None),
            (Setting::Toggle { .. }, Event::Click) => {
                let settings = self.settings(&self.editor.snapshot());
                (settings.get(d.key).as_deref() != Some("true")).to_string()
            }
            (Setting::Slider { .. }, Event::Step(step)) => match Scale::for_kind(d.kind) {
                Some(scale) => scale.value(step),
                None => return,
            },
            // What is not a number yet, such as a lone minus sign, waits for the next key.
            (Setting::Slider { .. }, Event::Typing(text)) => text.replace(',', "."),
            (Setting::Choice { options, .. }, Event::Choice(index)) => match options.get(index) {
                Some((value, _)) => (*value).to_owned(),
                None => return,
            },
            (Setting::Color { .. }, Event::Color(color)) => format!("#{:06x}", color.0 & 0xffffff),
            _ => return,
        };
        self.change(d, Some(&value));
    }
}

impl View for Panel {
    fn build(&mut self, ui: &mut Ui) {
        let model = self.editor.snapshot();
        let pages = model::pages();
        let last = pages.len() - 1;
        for (i, page) in pages.iter().enumerate() {
            // The last one is about the program, not the picture, so it sits apart at the bottom.
            let y = if i == last { (ui.height - 48.).max(8. + i as f32 * 40.) } else { 8. + i as f32 * 40. };
            let kind = Kind::Tab { glyph: page.icon(), selected: i == self.page };
            ui.add(TABS + i as Id, Rect::new(4., y + 2., PANE - 8., 36.), kind, page.title());
        }
        ui.focus(TABS + self.page as Id);

        let room = ui.width - PANE - MARGIN * 2.;
        let width = room.min(WIDEST);
        let page = self.page();
        ui.heading(Rect::new(PANE + MARGIN, 18., width, 0.), page.title(), Style::Title);
        let mut stack = Stack { x: PANE + MARGIN, w: width, y: TOP + 2. };
        ui.scroll(Rect::new(PANE, TOP, ui.width - PANE, ui.height - TOP), self.page as u32 + 1);
        match page {
            Page::Group(group) => {
                self.group(ui, &mut stack, group, &model.settings, |_| None);
                stack.y += 12.;
                let label = "Reset this page";
                let place = Rect::new(stack.x, stack.y, ui.button_width(label), 32.);
                let changed = model::differs(&model.settings, group);
                ui.add(RESET, place, Kind::Button { look: Look::Standard, glyph: None }, label).enabled = changed;
                stack.y += 32.;
            }
            Page::Displays => self.displays_page(ui, &mut stack, &model),
            Page::General => self.general_page(ui, &mut stack, &model),
        }
        ui.end_scroll(stack.y + 24.);
        if let Some(question) = self.question {
            self.ask(ui, question);
        }
        if let Some(export) = &self.export {
            export.build(ui);
        }
    }

    fn event(&mut self, window: &Window, id: Id, event: Event) {
        if let Some(export) = &mut self.export {
            let model = self.editor.snapshot();
            if !export.event(window.hwnd(), id, event, &model.settings, &model.displays, self.library.presets()) {
                self.export = None;
            }
            return;
        }
        let pages = model::pages();
        match (id, event) {
            (0, Event::Cancel) => self.question = None,
            (NO, Event::Click) => self.question = None,
            (YES, Event::Click) => {
                if let Some(question) = self.question.take() {
                    self.answer(question);
                }
            }
            (NAME, Event::Typing(name)) => self.name = name,
            (SAVE, Event::Click) => self.ask_preset(Question::SavePreset),
            (RENAME, Event::Click) => self.ask_preset(Question::RenamePreset),
            (DELETE, Event::Click) => self.ask_preset(Question::DeletePreset),
            (RESET, Event::Click) => self.question = Some(Question::ResetPage),
            (RESET_ALL, Event::Click) => self.question = Some(Question::ResetAll),
            (ADOPT, Event::Click) => self.adopt_preset(),
            (STARTUP, Event::Click) => {
                if let Err(e) = startup::set(!self.startup) {
                    crate::log!("start with Windows: {e}");
                }
                self.startup = startup::enabled();
            }
            (FIRMWARE, Event::Click) => self.editor.request(Action::ChooseFirmware),
            (FILE, Event::Click) => self.editor.request(Action::OpenFile),
            (EXPORT, Event::Click) => self.export = Some(Export::new()),
            (ALIGN, Event::Click) => self.editor.request(Action::Align),
            (DISPLAY, Event::Choice(index)) => {
                if let Some(screen) = self.editor.snapshot().screens.get(index) {
                    screen.id.clone_into(&mut self.display);
                }
            }
            (SHOWN, Event::Click) => self.own(|display, _| display.shown = !display.shown),
            (FOLLOW, Event::Click) => self.own(|display, _| {
                display.shown = true;
                display.follow_picture();
            }),
            (id, Event::Click) if (TABS..TABS + pages.len() as Id).contains(&id) => {
                self.page = (id - TABS) as usize;
                self.startup = startup::enabled();
            }
            (id, event) if id >= CONTROLS => self.setting_event(id, event),
            _ => {}
        }
    }

    fn message(&mut self, window: &Window, message: u32, value: usize) {
        // After REFRESH there is nothing to do: the window reads everything again after each message.
        if message == FRONT {
            if let Some(page) = value.checked_sub(1) {
                self.page = page.min(model::pages().len() - 1);
                self.question = None;
                self.export = None;
            }
            window.activate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_ui::{Screen, Shared};
    use std::sync::{Arc, Mutex};

    fn panel(shared: Settings, page: Page, folder: &str) -> (Panel, Editor) {
        let screens = ["A", "B"].map(|id| Screen { id: id.into(), name: id.into(), width: 1280, height: 720, hz: 60 });
        let path = std::path::Path::new(env!("OUT_DIR")).join(folder).join("settings.ini");
        let editor = Editor {
            controller: 0,
            shared: Arc::new(Mutex::new(Shared {
                can_align: true,
                settings: shared,
                screens: screens.into(),
                displays: vec![],
                names: Arc::new([]),
                path: path.clone(),
                actions: vec![],
                changed: false,
                closed: false,
                window: 0,
            })),
        };
        let panel = Panel {
            editor: editor.clone(),
            page: model::pages().iter().position(|p| *p == page).unwrap(),
            display: "B".into(),
            question: None,
            export: None,
            startup: false,
            options: vec![],
            library: Library::open(&path),
            preset: String::new(),
            name: String::new(),
            raised: HashMap::new(),
        };
        (panel, editor)
    }

    #[test]
    fn the_displays_switch_is_shared_and_keeps_the_selected_displays_overrides() {
        let (mut panel, editor) = panel(Settings::default(), Page::Displays, "view-seamless");
        let id = DESCRIPTORS
            .iter()
            .position(|d| d.group == Page::Displays.title() && matches!(d.kind, Setting::Toggle { .. }))
            .unwrap();
        let toggle = CONTROLS + 2 * id as Id;
        panel.own(|d, _| d.set("music_enabled", "true").unwrap());
        let saved = editor.snapshot().displays;
        panel.setting_event(toggle, Event::Click);
        let model = editor.snapshot();
        assert!(model.settings.seamless);
        assert!(!panel.settings(&model).music_enabled);
        assert_eq!(model.displays, saved);
        panel.setting_event(toggle, Event::Click);
        let model = editor.snapshot();
        assert!(!model.settings.seamless);
        assert!(panel.settings(&model).music_enabled);
        assert_eq!(model.displays, saved);
    }

    #[test]
    fn own_presets_are_saved_chosen_renamed_and_deleted() {
        let folder = std::path::Path::new(env!("OUT_DIR")).join("view-presets");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mine =
            Settings { music_enabled: true, music_mode: MUSIC_MANUAL, music_strength: 1.5, ..Settings::default() };
        let (mut panel, editor) = panel(mine, Page::Group("Music"), "view-presets");
        let mode = DESCRIPTORS.iter().find(|d| d.key == "music_mode").unwrap();
        let settings = || editor.snapshot().settings;

        panel.ask_preset(Question::SavePreset);
        assert_eq!(panel.name, "My preset");
        panel.name = "  Bass room ".into();
        panel.answer(Question::SavePreset);
        assert!(panel.library.presets().names().eq(["Bass room"]));
        // Changed afterwards, the settings have no name. Saving offers the same one again.
        editor.edit(|settings, _| settings.music_strength = 0.4);
        panel.ask_preset(Question::SavePreset);
        assert_eq!(panel.name, "Bass room");
        // The saved one is the third row, after the unsaved settings, and these are kept.
        panel.choose_look(mode, 2);
        assert_eq!((settings().music_strength, settings().music_mode), (1.5, MUSIC_MANUAL));
        panel.choose_look(mode, 1);
        assert_eq!(settings().music_strength, 0.4);

        panel.choose_look(mode, 2);
        panel.ask_preset(Question::RenamePreset);
        panel.name = "Basement".into();
        panel.answer(Question::RenamePreset);
        // On one display only.
        panel.page = model::pages().iter().position(|p| *p == Page::Displays).unwrap();
        editor.edit(|settings, _| settings.music_strength = 0.9);
        let list = panel.library.rows("B", &settings());
        panel.choose_look(mode, list.labels.iter().position(|l| *l == "Basement").unwrap());
        let own = editor.snapshot().displays;
        assert_eq!((own.len(), own[0].apply(&settings()).music_strength, settings().music_strength), (1, 1.5, 0.9));
        panel.ask_preset(Question::DeletePreset);
        panel.answer(Question::DeletePreset);
        assert!(panel.library.presets().names().next().is_none());
        assert_eq!(editor.snapshot().displays, own);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_stronger_preset_that_was_changed_does_not_strengthen_the_others() {
        for page in [Page::Group("Music"), Page::Displays] {
            let (mut panel, editor) = panel(Settings::default(), page, "view-strength");
            let now = |panel: &Panel| panel.settings(&editor.snapshot());
            panel.change(DESCRIPTORS.iter().find(|d| d.key == "music_enabled").unwrap(), Some("true"));
            let choose = |panel: &mut Panel, label: &str| {
                let model = panel.editor.snapshot();
                let (place, own) = (panel.place(&model), panel.settings(&model));
                let index = panel.library.rows(&place, &own).labels.iter().position(|l| *l == label).unwrap();
                panel.choose_look(DESCRIPTORS.iter().find(|d| d.key == "music_mode").unwrap(), index);
            };
            for _ in 0..3 {
                choose(&mut panel, "Supernova");
                assert_eq!(now(&panel).music_strength, 1.0);
                panel.adopt_preset();
                assert_eq!((now(&panel).music_strength, now(&panel).music_mode), (1.25, MUSIC_MANUAL));
            }
            choose(&mut panel, "Silk");
            assert_eq!(now(&panel).music_strength, 1.0);
            // What the user has chosen since then stays.
            choose(&mut panel, "Ultraviolet");
            panel.adopt_preset();
            panel.change(DESCRIPTORS.iter().find(|d| d.key == "music_strength").unwrap(), Some("0.5"));
            choose(&mut panel, "Silk");
            assert_eq!(now(&panel).music_strength, 0.5);
        }
    }

    #[test]
    fn auto_gets_its_settings_back_after_a_stronger_preset_that_was_saved() {
        let setting = |key: &str| DESCRIPTORS.iter().find(|d| d.key == key).unwrap();
        for (page, strength, returns) in [
            (Page::Group("Music"), None, 1.0),
            (Page::Group("Music"), Some("0.5"), 0.5),
            (Page::Displays, None, 1.0),
            (Page::Displays, Some("0.5"), 0.5),
        ] {
            let folder = std::path::Path::new(env!("OUT_DIR")).join("view-club");
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            let (mut panel, editor) = panel(Settings::default(), page, "view-club");
            let now = |panel: &Panel| panel.settings(&editor.snapshot());
            let choose = |panel: &mut Panel, label: &str| {
                let model = panel.editor.snapshot();
                let (place, own) = (panel.place(&model), panel.settings(&model));
                let index = panel.library.rows(&place, &own).labels.iter().position(|l| *l == label).unwrap();
                panel.choose_look(setting("music_mode"), index);
            };
            panel.change(setting("music_enabled"), Some("true"));
            choose(&mut panel, "Supernova");
            panel.adopt_preset();
            panel.name = "Club".into();
            panel.answer(Question::SavePreset);
            panel.change(setting("music_colors"), Some("0"));
            panel.change(setting("music_spin"), Some("0"));
            if let Some(strength) = strength {
                panel.change(setting("music_strength"), Some(strength));
            }
            choose(&mut panel, "Club");
            assert_eq!((now(&panel).music_colors, now(&panel).music_strength), (1.6, 1.25));
            choose(&mut panel, "Auto");
            let now = now(&panel);
            assert_eq!((now.music_mode, now.music_colors, now.music_spin), (0, 0.0, 0.0));
            // That of the preset goes with it, and one that the user has chosen returns.
            assert_eq!(now.music_strength, returns);
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn display_controls_use_the_selected_displays_music_and_reset_to_shared_values() {
        let shared = Settings { music_strength: 1.5, ..Settings::default() };
        let (mut panel, editor) = panel(shared.clone(), Page::Displays, "view-displays");
        let control = |key: &str| CONTROLS + 2 * DESCRIPTORS.iter().position(|d| d.key == key).unwrap() as Id;
        let update = || {
            let (settings, displays) = editor.take().changed.unwrap();
            assert_eq!(settings, shared);
            assert_eq!(displays.len(), 1);
            assert_eq!(displays[0].id, "B");
            displays[0].clone()
        };
        let range = DESCRIPTORS.iter().find(|d| d.key == "music_wave_range").unwrap();
        let subwoofer = |label: &&str| *label == "Subwoofer";
        let subwoofer = panel.library.rows("B", &shared).labels.iter().position(subwoofer).unwrap();
        panel.setting_event(control("music_enabled"), Event::Click);
        panel.setting_event(control("music_mode"), Event::Choice(subwoofer));
        let own = update().apply(&shared);
        assert!(own.music_enabled && own.has_preset() && !model::visible(range, &own));
        panel.adopt_preset();
        let own = update().apply(&shared);
        assert!(model::visible(range, &own) && model::enabled(range, &own));
        assert_eq!(own.get(range.key).as_deref(), Some("bass"));
        panel.setting_event(control("music_strength"), Event::Step(0));
        assert!(update().changed("music_strength"));
        panel.setting_event(control("music_strength") + 1, Event::Reset);
        assert!(!update().changed("music_strength"));
        panel.setting_event(control("music_enabled"), Event::Click);
        let own = update();
        assert!(!own.changed("music_enabled") && !model::enabled(range, &own.apply(&shared)));
    }
}
