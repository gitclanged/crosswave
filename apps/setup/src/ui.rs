//! The setup wizard. The work happens on a second thread, which only sends values back.
use crate::{Failure, Result, install::Plan};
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
const STARTUP: Id = 7;
const LAUNCH: Id = 8;
const REMOVE: Id = 9;
const COPY: Id = 10;

const MARGIN: f32 = 32.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Welcome,
    Firmware,
    Options,
    Confirm,
    Progress,
    Done,
    Failed,
}

enum News {
    Progress(u8, &'static str),
    Finished(Result<()>),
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

struct Wizard {
    plan: Plan,
    page: Page,
    /// What is in the chosen update file, or why it cannot be used.
    found: std::result::Result<String, String>,
    failure: Option<Failure>,
    copied: Option<bool>,
    work: Option<Work>,
    taskbar: Option<ITaskbarList3>,
    exit: Rc<Cell<u8>>,
}

pub fn run(plan: Plan) -> Result<u8> {
    // SAFETY: The caller has set up a single-threaded apartment that outlives the window.
    let taskbar = unsafe { CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) }
        .ok()
        // SAFETY: A new object of this thread.
        .filter(|t| unsafe { t.HrInit() }.is_ok());
    let exit = Rc::new(Cell::new(1));
    let mut wizard = Wizard {
        page: if plan.options.uninstall { Page::Confirm } else { Page::Welcome },
        plan,
        found: Err(String::new()),
        failure: None,
        copied: None,
        work: None,
        taskbar,
        exit: exit.clone(),
    };
    wizard.inspect();
    let window = Window::open(
        &Options { title: "Crosswave setup", size: (600., 376.), min: None, files: true },
        Box::new(wizard),
    )?;
    window.show();
    run_windows();
    Ok(exit.get())
}

impl Wizard {
    /// Whether the person can go on.
    fn valid(&self) -> bool {
        self.page != Page::Firmware || self.plan.keep || self.found.is_ok()
    }

    fn inspect(&mut self) {
        self.found = match &self.plan.options.pup {
            Some(path) => import::inspect(path)
                .map(|version| format!("PS3 system software {version}"))
                .map_err(|problem| problem.message.to_owned()),
            None => Err(String::new()),
        };
    }

    fn choose(&mut self, path: PathBuf) {
        self.plan.options.pup = Some(path);
        self.plan.keep = false;
        self.inspect();
        self.page = Page::Firmware;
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

    fn title(&self) -> &'static str {
        match (self.page, self.plan.options.uninstall) {
            (Page::Welcome, _) => "Welcome to Crosswave",
            (Page::Firmware, _) => "Choose your PS3 update file",
            (Page::Options, _) => "Choose how Crosswave starts",
            (Page::Confirm, _) => "Remove Crosswave?",
            (Page::Progress, false) => "Installing Crosswave",
            (Page::Progress, true) => "Removing Crosswave",
            (Page::Done, false) => "Crosswave is ready",
            (Page::Done, true) => "Crosswave was removed",
            (Page::Failed, false) => "Crosswave couldn’t be installed",
            (Page::Failed, true) => "Crosswave couldn’t be removed",
        }
    }

    fn footer(&self, ui: &mut Ui) {
        let next = match self.page {
            Page::Welcome | Page::Firmware => "Next",
            Page::Options => "Install",
            Page::Confirm => "Remove",
            Page::Progress => "",
            Page::Done => "Finish",
            Page::Failed => "Close",
        };
        let ended = matches!(self.page, Page::Done | Page::Failed);
        let mut place = Rect::new(ui.width - MARGIN - 104., ui.height - 24. - 32., 104., 32.);
        let standard = Kind::Button { look: Look::Standard, glyph: None };
        // Added from left to right, which is the order of the Tab key.
        if !ended {
            place = place.offset(-112., 0.);
        }
        if matches!(self.page, Page::Firmware | Page::Options) {
            ui.add(BACK, place.offset(-112., 0.), standard.clone(), "Back");
        }
        if !next.is_empty() {
            let look = if self.page == Page::Failed { Look::Standard } else { Look::Accent };
            ui.add(NEXT, place, Kind::Button { look, glyph: None }, next).enabled = self.valid();
        }
        if !ended {
            let cancelling = self.work.as_ref().is_some_and(|w| w.cancel.load(Ordering::Relaxed));
            ui.add(CANCEL, place.offset(112., 0.), standard, "Cancel").enabled = !cancelling;
        }
    }

    /// A card with two lines of text. Returns the place for a control at its end.
    fn card(ui: &mut Ui, y: &mut f32, icon: char, lines: (&str, &str), tone: Tone, control: f32) -> Rect {
        let (x, w) = (MARGIN, ui.width - MARGIN * 2.);
        let room = w - 58. - 16. - if control > 0. { control + 24. } else { 0. };
        let one = ui.canvas.measure(lines.0, Style::Body, Some(room)).1;
        let two = if lines.1.is_empty() { 0. } else { ui.canvas.measure(lines.1, Style::Caption, Some(room)).1 };
        let card = Rect::new(x, *y, w, (one + two + 32.).max(68.));
        ui.add(0, card, Kind::Card, "");
        ui.icon(Rect::new(x + 18., *y, 20., card.h), icon, 20.);
        let top = *y + (card.h - one - two) / 2.;
        ui.text(Rect::new(x + 58., top, room, 0.), lines.0, Style::Body, Tone::Primary);
        if !lines.1.is_empty() {
            ui.text(Rect::new(x + 58., top + one, room, 0.), lines.1, Style::Caption, tone);
        }
        *y += card.h + 12.;
        Rect::new(card.right() - 16. - control, card.y + (card.h - 32.) / 2., control, 32.)
    }

    fn check(ui: &mut Ui, y: &mut f32, id: Id, label: &str, on: bool) {
        let width = ui.canvas.measure(label, Style::Body, None).0 + 28. + 8.;
        ui.add(id, Rect::new(MARGIN, *y, width, 32.), Kind::Check { on }, label);
        *y += 36.;
    }
}

impl View for Wizard {
    fn build(&mut self, ui: &mut Ui) {
        let w = ui.width - MARGIN * 2.;
        let mut y = 28.;
        y += ui.heading(Rect::new(MARGIN, y, w, 0.), self.title(), Style::Title) + 12.;
        let say = |ui: &mut Ui, y: &mut f32, text: &str| {
            *y += ui.text(Rect::new(MARGIN, *y, w, 0.), text, Style::Body, Tone::Primary) + 16.;
        };
        let folder = self.plan.dir.display().to_string();
        match self.page {
            Page::Welcome => {
                say(ui, &mut y, "Crosswave brings the flowing PS3 menu background to your Windows desktop.");
                let hint = if self.plan.keep {
                    "You can keep the wave data that is already on this PC."
                } else {
                    "You need your PS3 update file to get started. You can download it from Sony for free."
                };
                say(ui, &mut y, hint);
            }
            Page::Firmware => {
                let text = "Crosswave contains no Sony files. It makes the wave from the PS3UPDAT.PUP file on this PC.";
                say(ui, &mut y, text);
                let name = self.plan.options.pup.as_deref().and_then(|p| p.file_name());
                let name = name.map(|n| n.to_string_lossy().into_owned());
                let (lines, tone) = match (&self.found, name) {
                    _ if self.plan.keep => (("Using the wave data on this PC".to_owned(), ""), Tone::Secondary),
                    (Ok(text), Some(name)) => ((name, text.as_str()), Tone::Secondary),
                    (Err(text), Some(name)) => ((name, text.as_str()), Tone::Critical),
                    _ => (("Drop PS3UPDAT.PUP here or browse for it".to_owned(), ""), Tone::Secondary),
                };
                let width = ui.button_width("Browse");
                let place = Self::card(ui, &mut y, glyph::OPEN_FILE, (&lines.0, lines.1), tone, width);
                ui.add(BROWSE, place, Kind::Button { look: Look::Standard, glyph: None }, "Browse");
                if self.plan.known().is_some() {
                    Self::check(ui, &mut y, KEEP, "Keep the wave data that is already on this PC", self.plan.keep);
                }
                let label = "Open Sony’s download page";
                let place = Rect::new(MARGIN - 12., y, ui.button_width(label), 32.);
                ui.add(WEB, place, Kind::Button { look: Look::Link, glyph: None }, label);
            }
            Page::Options => {
                Self::check(ui, &mut y, STARTUP, "Start with Windows", self.plan.startup);
                Self::check(ui, &mut y, LAUNCH, "Start Crosswave now", self.plan.options.launch);
                y += 12.;
                Self::card(ui, &mut y, glyph::FOLDER, ("Install location", &folder), Tone::Secondary, 0.);
            }
            Page::Confirm => {
                say(ui, &mut y, "Setup closes Crosswave and removes the program and its wave data.");
                Self::card(ui, &mut y, glyph::FOLDER, ("Install location", &folder), Tone::Secondary, 0.);
                Self::check(
                    ui,
                    &mut y,
                    REMOVE,
                    "Also remove my settings and presets",
                    self.plan.options.remove_settings,
                );
            }
            Page::Progress => {
                if let Some(work) = &self.work {
                    let label = if work.cancel.load(Ordering::Relaxed) {
                        "Cancelling".to_owned()
                    } else {
                        format!("{}   {} %", work.label, work.percent)
                    };
                    say(ui, &mut y, &label);
                    let share = Some(f32::from(work.percent) / 100.);
                    ui.add(0, Rect::new(MARGIN, y - 4., w, 4.), Kind::Progress { fraction: share }, "Progress");
                }
            }
            Page::Done => {
                let text = match (self.plan.options.uninstall, self.plan.options.remove_settings) {
                    (true, true) => "Setup removed Crosswave, your settings and your presets.",
                    (true, false) => {
                        "Your settings and presets are still on this PC for the next time you install Crosswave."
                    }
                    _ => {
                        "You can open Crosswave from the Start menu. Right-click its icon in the notification area to \
                         change the wave."
                    }
                };
                say(ui, &mut y, text);
            }
            Page::Failed => {
                let text = self.failure.as_ref().map_or("", |f| f.message.as_str());
                let height = ui.canvas.measure(text, Style::Body, Some(w - 44. - 16.)).1;
                ui.add(0, Rect::new(MARGIN, y, w, height + 28.), Kind::Notice { tone: Tone::Critical }, "");
                ui.text(Rect::new(MARGIN + 44., y + 14., w - 60., 0.), text, Style::Body, Tone::Primary);
                y += height + 44.;
                let label = match self.copied {
                    None => "Copy details",
                    Some(true) => "Copied",
                    Some(false) => "Try again",
                };
                let place = Rect::new(MARGIN, y, ui.button_width("Copy details"), 32.);
                ui.add(COPY, place, Kind::Button { look: Look::Standard, glyph: None }, label);
            }
        }
        self.footer(ui);
        ui.page(self.page as u32);
        // Removing something must not be one careless press of Enter away.
        ui.focus(match self.page {
            Page::Progress | Page::Confirm => CANCEL,
            Page::Firmware if !self.valid() => BROWSE,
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
            (BACK, Event::Click) => {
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
            (KEEP, Event::Click) => self.plan.keep = !self.plan.keep,
            (STARTUP, Event::Click) => self.plan.startup = !self.plan.startup,
            (LAUNCH, Event::Click) => self.plan.options.launch = !self.plan.options.launch,
            (REMOVE, Event::Click) => self.plan.options.remove_settings = !self.plan.options.remove_settings,
            (COPY, Event::Click) => {
                if let Some(error) = &self.failure {
                    let (folder, code) = (self.plan.dir.display(), error.code);
                    let text = format!("{}\r\nFolder: {folder}\r\nExit code: {code}", error.description());
                    self.copied = Some(copy(window.hwnd(), &text));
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
                        Ok(()) => {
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
