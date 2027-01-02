//! Full-screen alignment uses temporary popups on the drawing thread. Input is queued as values like all other
//! Win32 messages, so a synchronous callback can never borrow the running renderer.
use crate::{
    display::Display,
    win::{self, Window},
};
use crosswave_core::{
    desk::{self, Desk, Panel},
    displays,
    settings::Settings,
};
use crosswave_ui::{Color, Kind, Look, Overlay, Rect, Style, Tone};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ClientToScreen,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

pub const CLASS: PCWSTR = w!("Crosswave.Alignment");

pub fn window(display: &Display, first: bool) -> crate::Result<Window> {
    let r = display.bounds;
    // SAFETY: Only a new window of our registered class is shown. Coordinates are physical desktop pixels.
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            w!("Align displays"),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        let window = Window(hwnd);
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        )?;
        if first {
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(window)
    }
}

#[derive(Debug)]
pub enum Input {
    Key(VIRTUAL_KEY, bool),
    Pointer(u32, [i32; 2], f32),
    Release,
    /// Another program has come to the front.
    Left,
}

/// The controller and the alignment windows can receive the broadcast in either order.
/// Cancel before a queued Enter can save corrections for the previous displays or DPI.
pub fn layout_changed() {
    win::post(win::Event::Align(Input::Key(VK_ESCAPE, false)));
    win::post(win::Event::Layout);
}

pub unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let post = |input| win::post(win::Event::Align(input));
    // SAFETY: All data is copied synchronously. Mouse capture belongs only to our window during the drag.
    unsafe {
        match msg {
            WM_CLOSE => post(Input::Key(VK_ESCAPE, false)),
            WM_ACTIVATEAPP if w.0 == 0 => post(Input::Left),
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(w.0 as u16);
                let once = matches!(key, VK_RETURN | VK_R | VK_T | VK_V);
                if !once || l.0 & (1 << 30) == 0 {
                    // Many keyboards have the plus sign above another one, where it needs Shift.
                    let sign = matches!(key, VK_ADD | VK_SUBTRACT | VK_OEM_PLUS | VK_OEM_MINUS);
                    let modifier = if sign { VK_CONTROL } else { VK_SHIFT };
                    post(Input::Key(key, GetKeyState(modifier.0 as i32) < 0));
                }
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEWHEEL => {
                let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
                if msg != WM_MOUSEWHEEL {
                    let _ = ClientToScreen(hwnd, &mut p);
                }
                if msg == WM_LBUTTONDOWN {
                    SetCapture(hwnd);
                }
                post(Input::Pointer(msg, [p.x, p.y], (w.0 >> 16) as i16 as f32 / 120.));
                if msg == WM_LBUTTONUP {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => post(Input::Release),
            WM_DPICHANGED | WM_DISPLAYCHANGE => layout_changed(),
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
    }
    LRESULT(0)
}

struct Screen {
    number: usize,
    origin: [i32; 2],
    base: Panel,
    edit: Settings,
    scale: f32,
}

impl Screen {
    fn panel(&self) -> Panel {
        self.base.adjusted(&self.edit)
    }
    fn local(&self, point: [i32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| (point[i] - self.origin[i]) as f32)
    }
    fn contains(&self, point: [i32; 2]) -> bool {
        let local = self.local(point);
        (0..2).all(|i| local[i] >= 0. && local[i] < self.base.pixels[i] as f32)
    }
    fn card(&self) -> Rect {
        let [w, h] = CARD.map(|v| (v * self.scale).round());
        Rect::new(((self.base.pixels[0] as f32 - w) * 0.5).round(), (24. * self.scale).round(), w, h)
    }
    fn button(&self, [x, y]: [f32; 2]) -> u32 {
        let r = self.card();
        BUTTONS.into_iter().find(|&id| button(id).contains((x - r.x) / self.scale, (y - r.y) / self.scale)).unwrap_or(0)
    }
    fn pan(&mut self, [dx, dy]: [f32; 2]) {
        let density = self.panel().density;
        self.edit.desk_x -= dx / density;
        self.edit.desk_y -= dy / density;
        self.edit.constrain_alignment();
    }
    fn zoom(&mut self, factor: f32, anchor: [f32; 2]) {
        let before = self.panel().at(anchor);
        self.edit.desk_scale *= factor;
        self.edit.constrain_alignment();
        let after = self.panel().at(anchor);
        self.edit.desk_x += before[0] - after[0];
        self.edit.desk_y += before[1] - after[1];
        self.edit.constrain_alignment();
    }
}

struct Drag {
    start: [f32; 2],
    original: Settings,
    edge: Option<usize>,
}

impl Drag {
    fn apply(&self, screen: &mut Screen, at: [f32; 2]) {
        screen.edit.clone_from(&self.original);
        if let Some(axis) = self.edge {
            let mut anchor = screen.base.pixels.map(|n| n as f32 * 0.5);
            anchor[axis] = if self.start[axis] < anchor[axis] { 2. * anchor[axis] } else { 0. };
            let ratio = (at[axis] - anchor[axis]) / (self.start[axis] - anchor[axis]);
            screen.zoom(ratio, anchor);
        } else {
            screen.pan([at[0] - self.start[0], at[1] - self.start[1]]);
        }
    }
}

const CARD: [f32; 2] = [464., 188.];
const TIMING: u32 = 1;
const RESET: u32 = 2;
const CANCEL: u32 = 3;
const DONE: u32 = 4;
const BUTTONS: [u32; 4] = [TIMING, RESET, CANCEL, DONE];
fn button(id: u32) -> Rect {
    Rect::new(16. + (id - 1) as f32 * 110., 140., 102., 32.)
}

pub struct Session {
    screens: Vec<Screen>,
    pointer: usize,
    selected: usize,
    drag: Option<Drag>,
    pressed: u32,
    hover: u32,
    timing: bool,
    vertical: bool,
    revision: u64,
}

pub enum Response {
    Continue,
    Changed,
    Cancel,
    Done,
}

fn screens(displays: &[Display], saved: &[displays::Display]) -> Vec<Screen> {
    let monitors: Vec<_> = displays.iter().map(Display::monitor).collect();
    desk::guess(&monitors)
        .into_iter()
        .zip(monitors)
        .zip(displays)
        .map(|((base, m), d)| {
            let edit = saved.iter().find(|s| s.id == d.key).map(|s| s.apply(&Settings::DEFAULT)).unwrap_or_default();
            let scale = (m.dpi.max(96) as f32 / 96.)
                .min(m.pixels[0] as f32 / (CARD[0] + 24.))
                .min(m.pixels[1] as f32 / (CARD[1] + 48.));
            Screen { number: d.id + 1, origin: m.origin, base, edit, scale }
        })
        .collect()
}

pub fn panels(displays: &[Display], saved: &[displays::Display]) -> Vec<Panel> {
    screens(displays, saved).iter().map(Screen::panel).collect()
}

impl Session {
    pub fn new(displays: &[Display], saved: &[displays::Display], connected: &[crate::settings_ui::Screen]) -> Self {
        let mut screens = screens(displays, saved);
        // A switched-off display is still numbered on the Displays page.
        for (screen, display) in screens.iter_mut().zip(displays) {
            if let Some(index) = connected.iter().position(|d| d.id == display.key) {
                screen.number = index + 1;
            }
        }
        let mut point = POINT::default();
        // SAFETY: GetCursorPos writes only the local point.
        let _ = unsafe { GetCursorPos(&mut point) };
        let pointer = screens.iter().position(|s| s.contains([point.x, point.y])).unwrap_or(0);
        Self::start(screens, pointer)
    }

    #[cfg(debug_assertions)]
    pub fn proof(panels: &[Panel], timing: bool) -> Self {
        let screens = panels
            .iter()
            .enumerate()
            .map(|(i, &base)| Screen {
                number: i + 1,
                origin: [0, 0],
                base,
                edit: Settings { desk_delay: base.delay, ..Settings::default() },
                scale: 1.5,
            })
            .collect();
        let mut session = Self::start(screens, panels.len() / 2);
        session.timing = timing;
        session
    }

    fn start(screens: Vec<Screen>, pointer: usize) -> Self {
        Self {
            screens,
            pointer,
            selected: pointer,
            drag: None,
            pressed: 0,
            hover: 0,
            timing: false,
            vertical: false,
            revision: 1,
        }
    }

    pub fn panels(&self) -> Vec<Panel> {
        self.screens.iter().map(Screen::panel).collect()
    }
    pub fn scale(&self, i: usize) -> f32 {
        self.screens[i].scale
    }
    pub fn save(&self, displays: &[Display], saved: &mut Vec<displays::Display>) {
        for (d, screen) in displays.iter().zip(&self.screens) {
            if let Some(existing) = saved.iter_mut().find(|s| s.id == d.key) {
                existing.align(&screen.edit);
            } else {
                let mut new = displays::Display::new(&d.key, &d.name);
                new.align(&screen.edit);
                if !new.is_plain() {
                    saved.push(new);
                }
            }
        }
        saved.retain(|d| !d.is_plain());
    }

    fn action(&mut self, id: u32) -> Response {
        match id {
            CANCEL => return Response::Cancel,
            DONE => return Response::Done,
            TIMING => self.timing = !self.timing,
            RESET => {
                self.drag = None;
                let edit = &mut self.screens[self.selected].edit;
                if self.timing {
                    edit.desk_delay = Settings::DEFAULT.desk_delay;
                } else {
                    *edit = Settings { desk_delay: edit.desk_delay, ..Settings::default() };
                }
                return Response::Changed;
            }
            _ => {}
        }
        Response::Continue
    }

    pub fn input(&mut self, input: Input) -> Response {
        let last = (self.selected, self.pointer, self.hover, self.pressed, self.timing);
        let response = match input {
            Input::Key(key, more) => self.key(key, more),
            Input::Left => Response::Cancel,
            Input::Pointer(msg, p, steps) => self.pointer(msg, p, steps),
            Input::Release => {
                self.drag = None;
                self.pressed = 0;
                Response::Continue
            }
        };
        if matches!(response, Response::Changed)
            || last != (self.selected, self.pointer, self.hover, self.pressed, self.timing)
        {
            self.revision += 1;
        }
        response
    }

    /// `more`: whether the key for larger or finer steps is down as well.
    fn key(&mut self, key: VIRTUAL_KEY, more: bool) -> Response {
        let step = if more { 10. } else { 1. };
        let screen = &mut self.screens[self.selected];
        match key {
            VK_ESCAPE => return self.action(CANCEL),
            VK_RETURN => return self.action(DONE),
            VK_R => return self.action(RESET),
            VK_T => return self.action(TIMING),
            VK_V => {
                self.vertical = !self.vertical;
                return Response::Continue;
            }
            VK_TAB => {
                self.drag = None;
                let count = self.screens.len();
                self.selected = (self.selected + if more { count - 1 } else { 1 }) % count;
                return Response::Continue;
            }
            VK_LEFT => screen.pan([-step, 0.]),
            VK_RIGHT => screen.pan([step, 0.]),
            VK_UP => screen.pan([0., -step]),
            VK_DOWN => screen.pan([0., step]),
            VK_PRIOR | VK_NEXT => {
                let step = if more { 0.001 } else { 0.01 };
                let anchor = screen.base.pixels.map(|v| v as f32 / 2.);
                screen.zoom(if key == VK_PRIOR { 1. + step } else { 1. / (1. + step) }, anchor);
            }
            VK_SUBTRACT | VK_OEM_MINUS | VK_ADD | VK_OEM_PLUS => {
                let direction = if matches!(key, VK_SUBTRACT | VK_OEM_MINUS) { -step } else { step };
                screen.edit.desk_delay += direction;
                screen.edit.constrain_alignment();
                self.timing = true;
            }
            _ => return Response::Continue,
        }
        // The next movement would restore the settings from the start of the drag.
        self.drag = None;
        Response::Changed
    }

    fn pointer(&mut self, msg: u32, point: [i32; 2], wheel: f32) -> Response {
        if msg == WM_MOUSEWHEEL {
            self.drag = None;
        } else if let Some(drag) = &self.drag {
            let screen = &mut self.screens[self.selected];
            drag.apply(screen, screen.local(point));
            if msg == WM_LBUTTONUP {
                self.drag = None;
            }
            return Response::Changed;
        }
        let Some(i) = self.screens.iter().position(|s| s.contains(point)) else { return Response::Continue };
        let screen = &mut self.screens[i];
        let at = screen.local(point);
        if self.pointer != i {
            self.pointer = i;
            self.selected = i;
            self.pressed = 0;
        }
        self.hover = screen.button(at);
        if msg == WM_LBUTTONUP && std::mem::take(&mut self.pressed) == self.hover {
            return self.action(self.hover);
        }
        if msg == WM_MOUSEWHEEL {
            self.selected = i;
            screen.zoom(1.01_f32.powf(wheel), at);
            return Response::Changed;
        }
        if msg == WM_LBUTTONDOWN {
            self.pressed = self.hover;
            if self.hover == 0 && !screen.card().contains(at[0], at[1]) {
                self.selected = i;
                let edge =
                    (0..2).find(|&axis| at[axis].min(screen.base.pixels[axis] as f32 - at[axis]) <= 18. * screen.scale);
                self.drag = Some(Drag { start: at, original: screen.edit.clone(), edge });
            }
        }
        Response::Continue
    }

    pub fn draw(
        &self,
        i: usize,
        overlay: &mut Overlay,
        revision: &mut u64,
        desk: Desk,
        time: f64,
        history: Option<(&crosswave_scene::timing::Timeline, u32)>,
    ) -> crate::Result<()> {
        let panel = self.screens[i].panel();
        let card = (i == self.pointer).then(|| self.screens[i].card());
        if card.is_some() && *revision != self.revision {
            let chosen = &self.screens[self.selected];
            let title = format!(
                "Display {}    ·    {:.1}%    ·    {:.1} ppi    ·    {} ms",
                chosen.number,
                100. * chosen.edit.desk_scale,
                chosen.panel().density * 25.4,
                chosen.edit.desk_delay
            );
            let offset = format!(
                "Screen offset    {:+.2} mm across    ·    {:+.2} mm down",
                chosen.edit.desk_x, chosen.edit.desk_y
            );
            let instructions = if self.timing {
                "Use + or − on the faster display until the bar is straight. Hold Ctrl for 10 ms. V turns the bar. Tab selects a display."
            } else {
                "Drag to move. Scroll or drag an edge to scale. Arrows move one pixel, Shift moves ten. Tab selects a display."
            };
            overlay.panel(CARD, self.hover, self.pressed, |ui| {
                ui.heading(Rect::new(16., 14., 432., 0.), &title, Style::BodyStrong);
                ui.text(Rect::new(16., 37., 432., 0.), &offset, Style::Caption, Tone::Secondary);
                ui.text(Rect::new(16., 64., 432., 0.), instructions, Style::Body, Tone::Primary);
                let labels = [
                    if self.timing { "Guides (T)" } else { "Timing (T)" },
                    "Reset (R)",
                    "Cancel (Esc)",
                    "Done (Enter)",
                ];
                for (id, label) in BUTTONS.into_iter().zip(labels) {
                    let look = if id == DONE { Look::Accent } else { Look::Standard };
                    ui.add(id, button(id), Kind::Button { look, glyph: None }, label);
                }
            })?;
            *revision = self.revision;
        }
        overlay.paint(card, |canvas| {
            let white = Color::rgb(255, 255, 255);
            let black = Color::rgb(0, 0, 0);
            let [w, h] = panel.pixels.map(|n| n as f32);
            let start = panel.origin();
            let pitch = panel.density;
            if self.timing {
                let axis = usize::from(!self.vertical);
                let age = history.map_or(0., |(timeline, rate)| timeline.age(panel.delay, rate));
                let phase = (time - age).max(0.).rem_euclid(1.) as f32;
                let value = (desk.origin[axis] + phase * desk.size[axis] - start[axis]) * pitch;
                let (a, b) = if self.vertical { ([value, 0.], [value, h]) } else { ([0., value], [w, value]) };
                canvas.line(a, b, pitch * 3.5, black);
                canvas.line(a, b, pitch * 2., white);
            } else {
                // Anchor guides in millimetres rather than to a changing bounding box. Both colour strokes
                // cross a seam even when the background on one side is particularly bright.
                let spacing = 40. * pitch;
                let lines = |axis: usize, length: f32| {
                    let first = (-start[axis] * pitch).rem_euclid(spacing);
                    (0..=((length / spacing) as u32 + 1)).map(move |n| first + n as f32 * spacing)
                };
                for (width, colour) in [(2.5, black.fade(0.4)), (1., white.fade(0.85))] {
                    for x in lines(0, w) {
                        canvas.line([x, 0.], [x, h], width, colour);
                    }
                    for y in lines(1, h) {
                        canvas.line([0., y], [w, y], width, colour);
                    }
                    for x in lines(0, w) {
                        for y in lines(1, h) {
                            canvas.ring([x - spacing * 0.5, y - spacing * 0.5], spacing * 0.42, width, colour);
                        }
                    }
                }
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        let screens = (0..2)
            .map(|i| Screen {
                number: i + 1,
                origin: [i as i32 * 1200 - 1200, 0],
                base: Panel { pixels: [1200, 1920], centre: [i as f32 * 240., 0.], density: 5., delay: 0. },
                edit: Settings::default(),
                scale: 1.,
            })
            .collect();
        Session::start(screens, 0)
    }

    #[test]
    fn precision_drag_and_scale_keep_the_chosen_point_under_the_pointer() {
        let mut s = session();
        let before = s.panels()[0].at([360., 840.]);
        s.input(Input::Pointer(WM_LBUTTONDOWN, [-840, 840], 0.));
        s.input(Input::Pointer(WM_MOUSEMOVE, [-815, 860], 0.));
        s.input(Input::Pointer(WM_LBUTTONUP, [-790, 830], 0.));
        assert_eq!(s.panels()[0].at([410., 830.]), before);
        s.input(Input::Pointer(WM_MOUSEWHEEL, [-790, 830], 1.));
        let scaled = s.panels()[0].at([410., 830.]);
        for i in 0..2 {
            assert!((scaled[i] - before[i]).abs() < 0.001);
        }
        let start = s.panels()[0];
        s.input(Input::Pointer(WM_LBUTTONDOWN, [-1, 960], 0.));
        s.input(Input::Pointer(WM_LBUTTONUP, [-201, 960], 0.));
        assert!(s.panels()[0].density < start.density);
        assert!((s.panels()[0].origin()[0] - start.origin()[0]).abs() < 0.001);
    }

    #[test]
    fn edits_during_a_drag_survive_movement_and_release() {
        let point = [-815, 860];
        for edit in [
            Input::Key(VK_ADD, false),
            Input::Key(VK_LEFT, true),
            Input::Key(VK_PRIOR, false),
            Input::Key(VK_R, false),
            Input::Pointer(WM_MOUSEWHEEL, point, 1.),
        ] {
            let mut s = session();
            s.input(Input::Pointer(WM_LBUTTONDOWN, [-840, 840], 0.));
            s.input(Input::Pointer(WM_MOUSEMOVE, point, 0.));
            let before = s.panels();
            s.input(edit);
            let edited = s.panels();
            assert_ne!(edited, before);
            s.input(Input::Pointer(WM_MOUSEMOVE, [-810, 860], 0.));
            s.input(Input::Pointer(WM_LBUTTONUP, [-790, 830], 0.));
            assert_eq!(s.panels(), edited);
        }
    }

    #[test]
    fn tab_keys_timing_reset_and_cancel_are_local_to_the_draft() {
        let mut s = session();
        s.input(Input::Key(VK_TAB, false));
        s.input(Input::Key(VK_UP, true));
        s.input(Input::Key(VK_LEFT, false));
        assert_eq!(s.panels()[0].centre, [0., 0.]);
        assert_eq!(s.panels()[1].centre, [240.2, 2.]);
        s.input(Input::Key(VK_ADD, true));
        s.input(Input::Key(VK_OEM_MINUS, false));
        assert!(s.timing);
        assert_eq!(s.panels()[1].delay, 9.);
        for _ in 0..20 {
            s.input(Input::Key(VK_ADD, true));
        }
        assert_eq!(s.panels()[1].delay, 100.);
        s.input(Input::Key(VK_R, false));
        assert_eq!(s.panels()[1].centre, [240.2, 2.]);
        assert_eq!(s.panels()[1].delay, 0.);
        s.input(Input::Key(VK_T, false));
        s.input(Input::Key(VK_R, false));
        assert_eq!(s.panels()[1].centre, [240., 0.]);
        assert!(matches!(s.input(Input::Key(VK_ESCAPE, false)), Response::Cancel));
    }

    #[test]
    fn done_merges_calibration_by_id_and_keeps_the_absent_display() {
        let mut s = session();
        let displays = ["A", "B"].map(|id| Display { key: id.into(), ..Display::preview(RECT::default()) });
        let mut saved = vec![displays::Display::new("B", "Right"), displays::Display::new("C", "Hidden")];
        saved[0].set("wave_scale", "2").unwrap();
        saved[1].shown = false;
        let unchanged = saved.clone();
        s.input(Input::Key(VK_LEFT, true));
        s.input(Input::Key(VK_TAB, false));
        s.input(Input::Key(VK_ADD, true));
        assert_eq!(saved, unchanged);
        let b = button(DONE);
        let panel = s.screens[0].card();
        let pt = [(panel.x + b.x) as i32 - 1199, (panel.y + b.y) as i32 + 1];
        s.input(Input::Pointer(WM_LBUTTONDOWN, pt, 0.));
        assert!(matches!(s.input(Input::Pointer(WM_LBUTTONUP, pt, 0.)), Response::Done));
        s.save(&displays, &mut saved);
        assert_eq!(saved[1], unchanged[1]);
        let right = saved[0].apply(&Settings::DEFAULT);
        assert_eq!((right.wave_scale, right.desk_delay), (2., 10.));
        assert_eq!(saved[2].id, "A");
        assert_eq!(saved[2].apply(&Settings::DEFAULT).desk_x, 2.);
    }
}
