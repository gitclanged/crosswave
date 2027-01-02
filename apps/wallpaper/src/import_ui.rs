//! Asks for the PS3 update file when there is no wave data yet, as with the portable version, or when the person wants
//! to use another file.
use crate::assets;
use crosswave_scene::import::{self, Problems};
use crosswave_ui::{
    Event, Id, Kind, Look, Options, Rect, Style, Tone, Ui, View, Window, files, glyph, run as run_windows,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_APP},
    },
    core::HSTRING,
};

pub const TITLE: &str = "Crosswave – PS3 update file";
const NEWS: u32 = WM_APP + 1;
/// Brings the window to the front.
pub const FRONT: u32 = WM_APP + 2;

const BROWSE: Id = 1;
const WEB: Id = 2;
const START: Id = 3;
const CANCEL: Id = 4;

enum News {
    Progress(f32, &'static str),
    Done(Result<(), Problems>),
}

struct Work {
    news: Receiver<News>,
    cancel: Arc<AtomicBool>,
    share: f32,
    label: &'static str,
}

struct Import {
    file: Option<PathBuf>,
    /// What is in the file, or why it cannot be used.
    found: Result<String, String>,
    work: Option<Work>,
    done: Arc<AtomicBool>,
}

impl Import {
    fn choose(&mut self, path: PathBuf) {
        self.found = match import::inspect(&path) {
            Ok(version) => Ok(format!("PS3 system software {version}")),
            Err(problem) => {
                crate::log!("import: {} {}", problem.message, problem.details);
                Err(problem.message.to_owned())
            }
        };
        self.file = Some(path);
    }

    fn start(&mut self, window: HWND) {
        let Some(path) = self.file.clone().filter(|_| self.found.is_ok()) else { return };
        let (send, news) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (stop, target) = (cancel.clone(), window.0 as usize);
        let tell = move |message| {
            let _ = send.send(message);
            // SAFETY: Only wakes the window. One that is gone rejects the message.
            unsafe {
                let _ = PostMessageW(Some(HWND(target as _)), NEWS, WPARAM(0), LPARAM(0));
            }
        };
        let work = move || {
            let mut last = -1.;
            let pack = import::build(&path, &mut |share, label| {
                // Often enough to look smooth, without flooding the window.
                if share - last >= 0.005 {
                    last = share;
                    tell(News::Progress(share, label));
                }
                !stop.load(Ordering::Relaxed)
            });
            tell(News::Done(pack.and_then(|pack| {
                assets::save(&pack).map_err(|e| Problems {
                    message: "The wave data couldn’t be saved. Free some space and try again.",
                    details: e.to_string(),
                    cancelled: false,
                })
            })));
        };
        match std::thread::Builder::new().spawn(work) {
            Ok(_) => self.work = Some(Work { news, cancel, share: 0., label: "Opening the PS3 update file" }),
            Err(e) => self.found = Err(e.to_string()),
        }
    }
}

impl View for Import {
    fn build(&mut self, ui: &mut Ui) {
        let (x, w) = (24., ui.width - 48.);
        let mut y = 24.;
        y += ui.heading(Rect::new(x, y, w, 0.), "Choose your PS3 update file", Style::Subtitle) + 8.;
        let text = "Crosswave contains no Sony files. It makes the wave from the PS3UPDAT.PUP file, which you can \
                    download from Sony for free.";
        y += ui.text(Rect::new(x, y, w, 0.), text, Style::Body, Tone::Primary) + 16.;

        let card = Rect::new(x, y, w, 84.);
        ui.add(0, card, Kind::Card, "");
        ui.icon(Rect::new(x + 18., y, 20., card.h), glyph::OPEN_FILE, 20.);
        let button = if self.work.is_some() { 0. } else { ui.button_width("Browse") };
        let inside = Rect::new(x + 58., y, w - 58. - 16. - button - 24., card.h);
        if let Some(work) = &self.work {
            let label = format!("{}   {:.0} %", work.label, work.share * 100.);
            ui.text(Rect::new(inside.x, y + 22., w - 74., 0.), &label, Style::Body, Tone::Primary);
            let bar = Rect::new(inside.x, y + 50., w - 58. - 16., 8.);
            ui.add(0, bar, Kind::Progress { fraction: Some(work.share) }, "Progress");
        } else {
            let name = self.file.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());
            let name = name.unwrap_or_else(|| "Drop PS3UPDAT.PUP here or browse for it".to_owned());
            let (note, tone) = match &self.found {
                Ok(text) => (text.as_str(), Tone::Secondary),
                Err(text) => (text.as_str(), Tone::Critical),
            };
            let one = ui.canvas.measure(&name, Style::Body, Some(inside.w)).1;
            let two = if note.is_empty() { 0. } else { ui.canvas.measure(note, Style::Caption, Some(inside.w)).1 };
            let top = y + (card.h - one - two) / 2.;
            ui.text(Rect::new(inside.x, top, inside.w, 0.), &name, Style::Body, Tone::Primary);
            if !note.is_empty() {
                ui.text(Rect::new(inside.x, top + one, inside.w, 0.), note, Style::Caption, tone);
            }
            let place = Rect::new(card.right() - 16. - button, y + 26., button, 32.);
            ui.add(BROWSE, place, Kind::Button { look: Look::Standard, glyph: None }, "Browse");
            let label = "Open Sony’s download page";
            let place = Rect::new(x - 12., card.bottom() + 8., ui.button_width(label), 32.);
            ui.add(WEB, place, Kind::Button { look: Look::Link, glyph: None }, label);
        }

        let wide = 120.;
        let bottom = ui.height - 24. - 32.;
        let place = Rect::new(ui.width - 24. - wide, bottom, wide, 32.);
        let ready = self.work.is_none() && self.file.is_some() && self.found.is_ok();
        ui.add(START, place.offset(-wide - 8., 0.), Kind::Button { look: Look::Accent, glyph: None }, "Continue")
            .enabled = ready;
        ui.add(CANCEL, place, Kind::Button { look: Look::Standard, glyph: None }, "Cancel");
        ui.page(u32::from(ready) + 2 * u32::from(self.work.is_some()));
        ui.focus(match (ready, &self.work) {
            (_, Some(_)) => CANCEL,
            (true, None) => START,
            (false, None) => BROWSE,
        });
    }

    fn event(&mut self, window: &Window, id: Id, event: Event) {
        match (id, event) {
            (_, Event::Drop(path)) if self.work.is_none() => self.choose(path),
            (BROWSE, Event::Click) => {
                match files::choose_file(window.hwnd(), "Choose your PS3 update file", "PS3 update file", "*.pup") {
                    Ok(Some(path)) => self.choose(path),
                    Ok(None) => {}
                    Err(e) => crate::log!("import: {e}"),
                }
            }
            (WEB, Event::Click) => {
                if !files::open(import::DOWNLOAD_PAGE) {
                    self.found = Err(format!("Open this page in your browser: {}", import::DOWNLOAD_PAGE));
                }
            }
            (START, Event::Click) => self.start(window.hwnd()),
            (CANCEL, Event::Click) | (0, Event::Cancel) => match &self.work {
                Some(work) => work.cancel.store(true, Ordering::Relaxed),
                None => window.close(),
            },
            _ => {}
        }
    }

    fn message(&mut self, window: &Window, message: u32, _: usize) {
        if message == FRONT {
            return window.activate();
        }
        let Some(work) = &mut self.work else { return };
        for news in work.news.try_iter().collect::<Vec<_>>() {
            match news {
                News::Progress(share, label) => (work.share, work.label) = (share, label),
                News::Done(result) => {
                    self.work = None;
                    match result {
                        Ok(()) => {
                            self.done.store(true, Ordering::Relaxed);
                            window.close();
                        }
                        Err(problem) if problem.cancelled => {}
                        Err(problem) => {
                            crate::log!("import: {} {}", problem.message, problem.details);
                            self.found = Err(problem.message.to_owned());
                        }
                    }
                    return;
                }
            }
        }
    }

    fn closing(&mut self, _: &Window) -> bool {
        if let Some(work) = &self.work {
            work.cancel.store(true, Ordering::Relaxed);
        }
        true
    }
}

/// Shows the window until there is new wave data or the person gives up. Returns whether there is. The thread must be a
/// single-threaded COM apartment without other windows.
pub fn run(file: Option<PathBuf>) -> crate::Result<bool> {
    let chosen = file.is_some();
    let done = Arc::new(AtomicBool::new(false));
    let mut view = Import { file: None, found: Ok(String::new()), work: None, done: done.clone() };
    let exe = std::env::current_exe().ok();
    let downloads = std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("Downloads"));
    if let Some(path) = file.or_else(|| import::suggest(&[exe.as_deref().and_then(Path::parent), downloads.as_deref()]))
    {
        view.choose(path);
    }
    let window = Window::open(&Options { title: TITLE, size: (560., 316.), min: None, files: true }, Box::new(view))?;
    if chosen {
        // Named on the command line, so there is nothing to confirm.
        window.deliver(START, Event::Click);
    }
    window.show();
    run_windows();
    Ok(done.load(Ordering::Relaxed))
}

/// Brings the window to the front, if there is one in this or another copy of the program.
pub fn activate() {
    // SAFETY: Only finds a window by its title and posts a message to it.
    unsafe {
        if let Ok(window) = FindWindowW(crosswave_ui::CLASS, &HSTRING::from(TITLE)) {
            let _ = PostMessageW(Some(window), FRONT, WPARAM(0), LPARAM(0));
        }
    }
}
