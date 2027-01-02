//! The setup wizard. The work happens on a second thread, which only sends values back.
use crate::{Failure, Report, Result, firmware::Source};
use crosswave_scene::import;
use crosswave_ui::{
    Event, Id, Kind, Look, Options, Rect, Style, Tone, Ui, View, Window, copy, files, glyph, run as run_windows,
};
use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::{
        Shell::{ITaskbarList3, TBPF_NOPROGRESS, TaskbarList},
        WindowsAndMessaging::{PostMessageW, WM_APP},
    },
};

const NEWS: u32 = WM_APP + 1;

const NEXT: Id = 1;
const CANCEL: Id = 2;
const BACK: Id = 3;
const BROWSE: Id = 4;
const WEB: Id = 5;
const KEEP: Id = 6;
const COPY: Id = 7;
/// The first number for the controls of a product.
pub const OWN: Id = 20;

const MARGIN: f32 = 32.;

fn size(text_scale: f32) -> (f32, f32) {
    let extra = text_scale - 1.;
    (600. + 240. * extra, 376. + 240. * extra)
}

fn button_height(ui: &Ui) -> f32 {
    (ui.canvas.line(Style::Body) + 8.).max(32.)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Welcome,
    Firmware,
    Options,
    Confirm,
    Progress,
    Done,
    Failed,
}

/// What one of the programs is for. The way through the wizard is the same.
pub trait Product: Clone + Send + 'static {
    /// The title of the window.
    const WINDOW: &str;

    fn source(&mut self) -> &mut Source;

    /// Whether the program takes something away. It then starts with [`Page::Confirm`].
    fn removes(&self) -> bool;

    fn back_from_removal(&mut self) {}

    /// Whether the work can begin.
    fn ready(&self) -> bool {
        true
    }

    fn title(&self, page: Page) -> &'static str;

    /// Adds what is on a page below its title. The choice of an update file, the progress and a failure are the same for
    /// all.
    fn page(&self, page: Page, sheet: &mut Sheet);

    /// A control of the product was pressed. It may lead to another page.
    fn press(&mut self, window: &Window, id: Id) -> Option<Page>;

    /// Goes with a failure to whoever helps.
    fn details(&self) -> String;

    /// Does the work, on a thread of its own.
    fn run(&self, report: &mut Report) -> Result<Option<PathBuf>>;

    fn finished(&mut self, _folder: Option<PathBuf>) {}
}

/// The part of a page below its title. Everything goes below what is there already.
pub struct Sheet<'a, 'b> {
    ui: &'a mut Ui<'b>,
    y: f32,
}

impl Sheet<'_, '_> {
    fn width(&self) -> f32 {
        self.ui.width - MARGIN * 2.
    }

    pub fn space(&mut self, height: f32) {
        self.y += height;
    }

    pub fn say(&mut self, text: &str) {
        let place = Rect::new(MARGIN, self.y, self.width(), 0.);
        self.y += self.ui.text(place, text, Style::Body, Tone::Primary) + 16.;
    }

    /// A card with two lines of text, the second in the given tone, and perhaps a button at its end.
    pub fn card(&mut self, icon: char, lines: (&str, &str), tone: Tone, button: Option<(Id, &str)>) {
        let ui = &mut *self.ui;
        let (x, w) = (MARGIN, ui.width - MARGIN * 2.);
        let control = button.map_or(0., |(_, label)| ui.button_width(label));
        let room = w - 58. - 16. - if control > 0. { control + 24. } else { 0. };
        let one = ui.canvas.measure(lines.0, Style::Body, Some(room)).1;
        let two = if lines.1.is_empty() { 0. } else { ui.canvas.measure(lines.1, Style::Caption, Some(room)).1 };
        let card = Rect::new(x, self.y, w, (one + two + 32.).max(68.));
        ui.add(0, card, Kind::Card, "");
        ui.icon(Rect::new(x + 18., self.y, 20., card.h), icon, 20.);
        let top = self.y + (card.h - one - two) / 2.;
        ui.text(Rect::new(x + 58., top, room, 0.), lines.0, Style::Body, Tone::Primary);
        if !lines.1.is_empty() {
            ui.text(Rect::new(x + 58., top + one, room, 0.), lines.1, Style::Caption, tone);
        }
        if let Some((id, label)) = button {
            let h = button_height(ui);
            let place = Rect::new(card.right() - 16. - control, card.y + (card.h - h) / 2., control, h);
            ui.add(id, place, Kind::Button { look: Look::Standard, glyph: None }, label);
        }
        self.y += card.h + 12.;
    }

    pub fn check(&mut self, id: Id, label: &str, on: bool) {
        let width = self.ui.canvas.measure(label, Style::Body, None).0 + 28. + 8.;
        let h = button_height(self.ui);
        self.ui.add(id, Rect::new(MARGIN, self.y, width, h), Kind::Check { on }, label);
        self.y += h + 4.;
    }

    pub fn button(&mut self, id: Id, label: &str) {
        self.control(id, label, Look::Standard, MARGIN);
    }

    pub fn link(&mut self, id: Id, label: &str) {
        // Its text starts where the other text does.
        self.control(id, label, Look::Link, MARGIN - 12.);
    }

    fn control(&mut self, id: Id, label: &str, look: Look, x: f32) {
        let place = Rect::new(x, self.y, self.ui.button_width(label), button_height(self.ui));
        self.ui.add(id, place, Kind::Button { look, glyph: None }, label);
        self.y += place.h + 4.;
    }
}

enum News {
    Progress(u8, &'static str),
    Finished(Result<Option<PathBuf>>),
}

struct Work {
    news: Receiver<News>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    percent: u8,
    label: &'static str,
}

impl Drop for Work {
    fn drop(&mut self) {
        // Nothing may interrupt a rollback, so the window waits for its end.
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Wizard<P> {
    plan: P,
    page: Page,
    first: Page,
    /// What is in the chosen update file, or why it cannot be used.
    found: std::result::Result<String, String>,
    failure: Option<Failure>,
    copied: Option<bool>,
    work: Option<Work>,
    taskbar: Option<ITaskbarList3>,
    exit: Rc<Cell<u8>>,
}

pub fn run<P: Product>(plan: P) -> Result<u8> {
    // SAFETY: The caller has set up a single-threaded apartment that outlives the window.
    let taskbar = unsafe { CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) }
        .ok()
        // SAFETY: A new object of this thread.
        .filter(|t| unsafe { t.HrInit() }.is_ok());
    let mut wizard = Wizard::new(plan);
    wizard.taskbar = taskbar;
    let exit = wizard.exit.clone();
    wizard.inspect();
    let window = Window::open(
        &Options { title: P::WINDOW, size: size(crosswave_ui::Theme::read().text_scale), min: None, files: true },
        Box::new(wizard),
    )?;
    window.show();
    run_windows();
    Ok(exit.get())
}

impl<P: Product> Wizard<P> {
    fn new(plan: P) -> Self {
        let first = if plan.removes() { Page::Confirm } else { Page::Welcome };
        Self {
            page: first,
            first,
            plan,
            found: Err(String::new()),
            failure: None,
            copied: None,
            work: None,
            taskbar: None,
            exit: Rc::new(Cell::new(1)),
        }
    }

    /// Whether the person can go on.
    fn valid(&mut self) -> bool {
        match self.page {
            Page::Firmware => self.plan.source().keep || self.found.is_ok(),
            Page::Welcome | Page::Options | Page::Confirm => self.plan.ready(),
            _ => true,
        }
    }

    fn inspect(&mut self) {
        self.found = match &self.plan.source().pup {
            Some(path) => import::inspect(path)
                .map(|version| format!("PS3 system software {version}"))
                .map_err(|problem| problem.message.to_owned()),
            None => Err(String::new()),
        };
    }

    fn choose(&mut self, path: PathBuf) {
        let source = self.plan.source();
        (source.pup, source.keep, source.chosen) = (Some(path), false, true);
        self.inspect();
        if self.plan.ready() {
            self.page = Page::Firmware;
        }
    }

    fn start(&mut self, window: HWND) -> Result<()> {
        let (send, news) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (plan, stop, target) = (self.plan.clone(), cancel.clone(), window.0 as usize);
        let tell = move |message| {
            let _ = send.send(message);
            // SAFETY: Only wakes the window. One that is gone rejects the message.
            unsafe {
                let _ = PostMessageW(Some(HWND(target as _)), NEWS, WPARAM(0), LPARAM(0));
            }
        };
        let thread = thread::Builder::new().spawn(move || {
            let mut last = None;
            let result = plan.run(&mut |percent, label| {
                if last != Some((percent, label)) {
                    last = Some((percent, label));
                    tell(News::Progress(percent, label));
                }
                !stop.load(Ordering::Relaxed)
            });
            tell(News::Finished(result));
        })?;
        self.page = Page::Progress;
        self.work = Some(Work { news, cancel, thread: Some(thread), percent: 0, label: "Preparing files" });
        Ok(())
    }

    fn fail(&mut self, failure: Failure) {
        self.failure = Some(failure);
        self.page = Page::Failed;
    }

    fn close(&self, window: &Window, code: u8) {
        self.exit.set(code);
        window.close();
    }

    fn footer(&mut self, ui: &mut Ui) {
        let next = match self.page {
            Page::Welcome | Page::Firmware => "Next",
            Page::Options => "Install",
            Page::Confirm => "Remove",
            Page::Progress => "",
            Page::Done => "Finish",
            Page::Failed => "Close",
        };
        let ended = matches!(self.page, Page::Done | Page::Failed);
        let w = ui.button_width(next).max(ui.button_width("Cancel")).max(104.);
        let h = button_height(ui);
        let mut place = Rect::new(ui.width - MARGIN - w, ui.height - 24. - h, w, h);
        let standard = Kind::Button { look: Look::Standard, glyph: None };
        // Added from left to right, which is the order of the Tab key.
        if !ended {
            place = place.offset(-w - 8., 0.);
        }
        if self.page != self.first && matches!(self.page, Page::Firmware | Page::Options | Page::Confirm) {
            ui.add(BACK, place.offset(-w - 8., 0.), standard.clone(), "Back");
        }
        if !next.is_empty() {
            let look = if self.page == Page::Failed { Look::Standard } else { Look::Accent };
            ui.add(NEXT, place, Kind::Button { look, glyph: None }, next).enabled = self.valid();
        }
        if !ended {
            let cancelling = self.work.as_ref().is_some_and(|w| w.cancel.load(Ordering::Relaxed));
            ui.add(CANCEL, place.offset(w + 8., 0.), standard, "Cancel").enabled = !cancelling;
        }
    }
}

#[cfg(test)]
pub fn layout(plan: impl Product, page: Page, scale: f32) -> Vec<crosswave_ui::Node> {
    let mut wizard = Wizard::new(plan);
    wizard.page = page;
    Ui::layout(&mut wizard, size(scale), scale).unwrap()
}

#[cfg(test)]
pub fn back_from_remove(plan: impl Product, remove: Id) {
    let mut wizard = Wizard::new(plan.clone());
    let options = Options { title: "", size: size(1.), min: None, files: false };
    let window = Window::open(&options, Box::new(Wizard::new(plan))).unwrap();
    wizard.event(&window, remove, Event::Click);
    assert_eq!(wizard.page, Page::Confirm);
    let controls = Ui::layout(&mut wizard, size(1.), 1.).unwrap();
    assert!(controls.iter().any(|n| n.id == BACK));
    wizard.event(&window, BACK, Event::Click);
    assert_eq!(wizard.page, Page::Welcome);
    assert!(!wizard.plan.removes() && wizard.plan.ready());
    assert!(wizard.plan.source().chosen && !wizard.plan.source().known);
}

impl<P: Product> View for Wizard<P> {
    fn build(&mut self, ui: &mut Ui) {
        let w = ui.width - MARGIN * 2.;
        // A small work area or a long path can still need more space than the window has.
        ui.scroll(Rect::new(0., 0., ui.width, ui.height - button_height(ui) - 36.), self.page as u32);
        let title = ui.heading(Rect::new(MARGIN, 28., w, 0.), self.plan.title(self.page), Style::Title);
        let mut sheet = Sheet { ui, y: 28. + title + 12. };
        self.plan.page(self.page, &mut sheet);
        match self.page {
            Page::Firmware => {
                sheet.say("Crosswave contains no Sony files. It makes the wave from the PS3UPDAT.PUP file on this PC.");
                let source = self.plan.source();
                let name = source.pup.as_deref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy());
                let (lines, tone) = match (&self.found, &name) {
                    _ if source.keep => (("Using the wave data on this PC", ""), Tone::Secondary),
                    (Ok(text), Some(name)) => ((&**name, text.as_str()), Tone::Secondary),
                    (Err(text), Some(name)) => ((&**name, text.as_str()), Tone::Critical),
                    _ => (("Drop PS3UPDAT.PUP here or browse for it", ""), Tone::Secondary),
                };
                sheet.card(glyph::OPEN_FILE, lines, tone, Some((BROWSE, "Browse")));
                if source.known {
                    sheet.check(KEEP, "Keep the wave data that is already on this PC", source.keep);
                }
                sheet.link(WEB, "Open Sony’s download page");
            }
            Page::Progress => {
                if let Some(work) = &self.work {
                    let label = if work.cancel.load(Ordering::Relaxed) {
                        "Canceling".to_owned()
                    } else {
                        format!("{}   {} %", work.label, work.percent)
                    };
                    sheet.say(&label);
                    let share = Some(f32::from(work.percent) / 100.);
                    let place = Rect::new(MARGIN, sheet.y - 4., w, 4.);
                    sheet.ui.add(0, place, Kind::Progress { fraction: share }, "Progress");
                }
            }
            Page::Failed => {
                let text = self.failure.as_ref().map_or("", |f| f.message.as_str());
                let (ui, y) = (&mut *sheet.ui, sheet.y);
                let height = ui.canvas.measure(text, Style::Body, Some(w - 44. - 16.)).1;
                ui.add(0, Rect::new(MARGIN, y, w, height + 28.), Kind::Notice { tone: Tone::Critical }, "");
                ui.text(Rect::new(MARGIN + 44., y + 14., w - 60., 0.), text, Style::Body, Tone::Primary);
                let label = match self.copied {
                    None => "Copy details",
                    Some(true) => "Copied",
                    Some(false) => "Try again",
                };
                let place = Rect::new(MARGIN, y + height + 44., ui.button_width("Copy details"), button_height(ui));
                ui.add(COPY, place, Kind::Button { look: Look::Standard, glyph: None }, label);
                sheet.y = place.bottom() + 4.;
            }
            _ => {}
        }
        sheet.ui.end_scroll(sheet.y);
        self.footer(ui);
        // Removing something must not be one careless press of Enter away.
        let valid = self.valid();
        ui.focus(match self.page {
            Page::Progress | Page::Confirm => CANCEL,
            Page::Firmware if !valid => BROWSE,
            _ => NEXT,
        });
    }

    fn event(&mut self, window: &Window, id: Id, event: Event) {
        match (id, event) {
            (_, Event::Drop(path)) => {
                if matches!(self.page, Page::Welcome | Page::Firmware | Page::Options) {
                    self.choose(path);
                }
            }
            (0, Event::Cancel) | (CANCEL, Event::Click) => {
                if self.closing(window) {
                    window.close();
                }
            }
            (NEXT, Event::Click) if self.valid() => match self.page {
                Page::Welcome => self.page = Page::Firmware,
                Page::Firmware => self.page = Page::Options,
                Page::Options | Page::Confirm => {
                    if let Err(e) = self.start(window.hwnd()) {
                        self.fail(e);
                    }
                }
                Page::Progress => {}
                Page::Done | Page::Failed => window.close(),
            },
            (BACK, Event::Click) if self.page != self.first => {
                if self.page == Page::Confirm {
                    self.plan.back_from_removal();
                }
                self.page = if self.page == Page::Options { Page::Firmware } else { Page::Welcome };
            }
            (BROWSE, Event::Click) => {
                match files::choose_file(window.hwnd(), "Choose your PS3 update file", "PS3 update file", "*.pup") {
                    Ok(Some(path)) => self.choose(path),
                    Ok(None) => {}
                    Err(e) => self.found = Err(e.to_string()),
                }
            }
            (WEB, Event::Click) => {
                if !files::open(import::DOWNLOAD_PAGE) {
                    self.found = Err(format!("Open this page in your browser: {}", import::DOWNLOAD_PAGE));
                }
            }
            (KEEP, Event::Click) => {
                let source = self.plan.source();
                source.keep = !source.keep;
            }
            (COPY, Event::Click) => {
                if let Some(error) = &self.failure {
                    let (own, code) = (self.plan.details(), error.code);
                    let text = format!("{}\r\n{own}\r\nExit code: {code}", error.description());
                    self.copied = Some(copy(window.hwnd(), &text));
                }
            }
            (id, Event::Click) if id >= OWN => {
                if let Some(page) = self.plan.press(window, id) {
                    self.page = page;
                }
            }
            _ => {}
        }
    }

    fn message(&mut self, window: &Window, _: u32, _: usize) {
        let Some(work) = &mut self.work else { return };
        let news: Vec<_> = work.news.try_iter().collect();
        for news in news {
            match news {
                News::Progress(percent, label) => {
                    (work.percent, work.label) = (percent, label);
                    if let Some(taskbar) = &self.taskbar {
                        // SAFETY: A live window and an object of this thread.
                        let _ = unsafe { taskbar.SetProgressValue(window.hwnd(), percent.into(), 100) };
                    }
                }
                News::Finished(result) => {
                    self.work = None;
                    if let Some(taskbar) = &self.taskbar {
                        // SAFETY: As above.
                        let _ = unsafe { taskbar.SetProgressState(window.hwnd(), TBPF_NOPROGRESS) };
                    }
                    match result {
                        Ok(folder) => {
                            self.plan.finished(folder);
                            self.exit.set(0);
                            self.page = Page::Done;
                        }
                        Err(e) if e.code == 1 => self.close(window, 1),
                        Err(e) => {
                            self.exit.set(e.code);
                            self.fail(e);
                        }
                    }
                    return;
                }
            }
        }
    }

    /// During the work, closing only asks it to stop. The window goes away once everything is back in place.
    fn closing(&mut self, _: &Window) -> bool {
        match &self.work {
            Some(work) => {
                work.cancel.store(true, Ordering::Relaxed);
                false
            }
            None => true,
        }
    }
}
