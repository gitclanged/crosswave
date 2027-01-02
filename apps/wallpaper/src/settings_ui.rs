//! The settings window has a thread of its own, so that a dialog or a resize never stops the wave.
mod dialog;
mod export;
mod library;
mod model;
mod view;

pub use model::Page;

use crate::display;
use crosswave_core::{displays::Display, settings::Settings};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};
use windows::{
    Win32::{
        Foundation::*,
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
    core::HSTRING,
};

const REFRESH: u32 = WM_APP + 10;
/// Brings the window to the front. The value is the number of a page plus one, or zero to stay.
const FRONT: u32 = WM_APP + 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    OpenFile,
    ChooseFirmware,
    Align,
}

/// A display that is connected now.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

impl From<&display::Display> for Screen {
    fn from(display: &display::Display) -> Self {
        let (width, height) = display.size();
        Self { id: display.key.clone(), name: display.name.clone(), width, height, hz: display.hz }
    }
}

// Only values cross threads. The wallpaper skips any number of positions that a slider passed in between.
struct Shared {
    can_align: bool,
    settings: Settings,
    displays: Vec<Display>,
    screens: Vec<Screen>,
    /// The names of `screens` for a drop-down list, which needs them for as long as the program runs.
    names: Arc<[&'static str]>,
    path: PathBuf,
    changed: bool,
    actions: Vec<Action>,
    closed: bool,
    window: usize,
}

struct Snapshot {
    can_align: bool,
    settings: Settings,
    displays: Vec<Display>,
    screens: Vec<Screen>,
    names: Rc<[&'static str]>,
    path: PathBuf,
}

pub struct Update {
    pub changed: Option<(Settings, Vec<Display>)>,
    pub actions: Vec<Action>,
    pub closed: bool,
}

#[derive(Clone)]
pub struct Editor {
    shared: Arc<Mutex<Shared>>,
    controller: usize,
}

fn signal(target: usize, message: u32, value: usize) {
    if target != 0 {
        // SAFETY: Nonblocking wake-up only. A closing HWND can reject it.
        unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), message, WPARAM(value), LPARAM(0));
        }
    }
}

fn number(page: Page) -> usize {
    model::pages().iter().position(|p| *p == page).unwrap_or(0) + 1
}

impl Editor {
    pub fn open(
        controller: HWND,
        settings: &Settings,
        displays: &[Display],
        path: &Path,
        page: Page,
    ) -> crate::Result<Self> {
        let editor = Self {
            shared: Arc::new(Mutex::new(Shared {
                can_align: false,
                settings: settings.clone(),
                displays: displays.to_vec(),
                screens: Vec::new(),
                names: Arc::new([]),
                path: path.to_owned(),
                changed: false,
                actions: Vec::new(),
                closed: false,
                window: 0,
            })),
            controller: controller.0 as usize,
        };
        let ui = editor.clone();
        std::thread::Builder::new().spawn(move || {
            let result = crate::win::Com::init().map_err(Into::into).and_then(|_com| view::run(ui.clone(), page));
            if let Err(e) = result {
                crate::log!("settings: {e}");
            }
            ui.shared.lock().unwrap().closed = true;
            ui.notify();
        })?;
        Ok(editor)
    }

    pub fn activate(&self, page: Option<Page>) {
        signal(self.shared.lock().unwrap().window, FRONT, page.map_or(0, number));
    }

    pub fn replace(&self, settings: &Settings, displays: &[Display]) {
        let mut shared = self.shared.lock().unwrap();
        shared.settings = settings.clone();
        shared.displays = displays.to_vec();
        shared.changed = false;
        signal(shared.window, REFRESH, 0);
    }

    pub fn screens(&self, screens: Vec<Screen>) {
        let mut shared = self.shared.lock().unwrap();
        if shared.screens != screens {
            shared.names = names(&screens, &shared.names);
            shared.screens = screens;
            signal(shared.window, REFRESH, 0);
        }
    }

    pub fn can_align(&self, available: bool) {
        let mut shared = self.shared.lock().unwrap();
        shared.can_align = available;
        signal(shared.window, REFRESH, 0);
    }

    pub fn take(&self) -> Update {
        let mut shared = self.shared.lock().unwrap();
        Update {
            changed: std::mem::take(&mut shared.changed).then(|| (shared.settings.clone(), shared.displays.clone())),
            actions: std::mem::take(&mut shared.actions),
            closed: shared.closed,
        }
    }

    fn attach(&self, window: HWND) {
        self.shared.lock().unwrap().window = window.0 as usize;
    }

    fn snapshot(&self) -> Snapshot {
        let shared = self.shared.lock().unwrap();
        Snapshot {
            can_align: shared.can_align,
            settings: shared.settings.clone(),
            displays: shared.displays.clone(),
            screens: shared.screens.clone(),
            names: shared.names.iter().copied().collect(),
            path: shared.path.clone(),
        }
    }

    fn edit(&self, change: impl FnOnce(&mut Settings, &mut Vec<Display>)) {
        {
            let mut shared = self.shared.lock().unwrap();
            let Shared { settings, displays, changed, .. } = &mut *shared;
            change(settings, displays);
            *changed = true;
        }
        self.notify();
    }

    fn request(&self, action: Action) {
        self.shared.lock().unwrap().actions.push(action);
        self.notify();
    }

    fn notify(&self) {
        signal(self.controller, crate::win::EDITOR, 0);
    }
}

/// Labels for the displays. The few bytes of a new name stay in memory until the program ends.
fn names(screens: &[Screen], known: &[&'static str]) -> Arc<[&'static str]> {
    let label = |(i, screen): (usize, &Screen)| {
        let text = format!("{}: {}", i + 1, screen.name);
        known.iter().copied().find(|k| *k == text).unwrap_or_else(|| text.leak())
    };
    screens.iter().enumerate().map(label).collect()
}

pub fn open_path(path: &Path) -> crate::Result<()> {
    // SAFETY: NUL-terminated path lives through the call. Use the user's
    // default verb for both .ini documents and Explorer folders.
    let result = unsafe { ShellExecuteW(None, None, &HSTRING::from(path.as_os_str()), None, None, SW_SHOWNORMAL) };
    if result.0 as usize <= 32 {
        return Err(format!("cannot open {} (ShellExecute {})", path.display(), result.0 as usize).into());
    }
    Ok(())
}
