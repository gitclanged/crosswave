//! Explorer owns every window except Crosswave.Wallpaper. We never hide,
//! reparent, destroy, refresh or change styles on another process's windows.
use crate::{
    display::Display,
    win::{WALL, Window},
};
use windows::{
    Win32::{
        Foundation::*, Graphics::Gdi::ScreenToClient, System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{Error, PCWSTR, Result, w},
};

const VIEW: PCWSTR = w!("SHELLDLL_DefView");
const WORKER: PCWSTR = w!("WorkerW");
const SPAWN_WORKER: u32 = 0x052c;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Desktop {
    pub parent: HWND,
    pub view: Option<HWND>,
    raised: bool,
}

fn child(parent: HWND, name: PCWSTR) -> Option<HWND> {
    // SAFETY: Search only, no access to other processes' window data.
    unsafe { FindWindowExW(Some(parent), None, name, None).ok() }
}

fn process(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: Valid output slot even if the handle is stale.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

// Several applications create unrelated hidden top-level WorkerW windows.
// Only accept a visible WorkerW owned by the current shell.
fn worker_after(mut after: Option<HWND>, pid: u32) -> Option<HWND> {
    // SAFETY: Read-only z-order queries. Bound the walk in case Explorer
    // rearranges its windows while we enumerate them.
    unsafe {
        for _ in 0..256 {
            let hwnd = FindWindowExW(None, after, WORKER, None).ok()?;
            if process(hwnd) == pid && IsWindowVisible(hwnd).as_bool() {
                return Some(hwnd);
            }
            after = Some(hwnd);
        }
    }
    None
}

/// Whether the layers of the desktop are children of this window, as in Windows 11 24H2 and later.
fn raised(progman: HWND) -> bool {
    // SAFETY: Only reads the style of a window.
    unsafe { GetWindowLongW(progman, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0 }
}

/// Asks Explorer for a layer behind the icons until `look` finds it. Explorer keeps the layer until it restarts, so on most
/// PCs with another live wallpaper it is there already.
fn open_layer<T>(progman: HWND, look: impl Fn() -> Option<T>) -> Option<T> {
    [(0xd, 1), (0, 0)].into_iter().find_map(|(w, l)| {
        // SAFETY: A bounded request without pointers.
        unsafe {
            SendMessageTimeoutW(progman, SPAWN_WORKER, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, 500, None);
        }
        look()
    })
}

/// Without the layer, the icon view of a raised desktop is opaque and hides everything behind it.
fn open_raised_layer(progman: HWND, first: bool) {
    let worker = || child(progman, WORKER);
    if worker().is_some() {
        return;
    }
    if open_layer(progman, worker).is_some() {
        crate::log!("Explorer opened the layer behind the icons");
    } else if first {
        crate::log!("Explorer opens no layer behind the icons, so the wallpaper may be hidden");
    }
}

fn legacy(progman: HWND, pid: u32) -> Option<Desktop> {
    let mut owner = progman;
    for _ in 0..32 {
        if let Some(view) = child(owner, VIEW) {
            return Some(Desktop { parent: worker_after(Some(owner), pid)?, view: Some(view), raised: false });
        }
        owner = worker_after((owner != progman).then_some(owner), pid)?;
    }
    None
}

impl Desktop {
    #[cfg(test)]
    pub fn test_shell(parent: HWND, view: Option<HWND>) -> Self {
        Self { parent, view, raised: true }
    }

    pub fn find(previous: Option<Self>) -> Result<Self> {
        // SAFETY: All handles are borrowed shell windows. Only a bounded
        // shell request is sent, never a command to another wallpaper.
        unsafe {
            let progman = FindWindowW(w!("Progman"), None)?;
            let pid = process(progman);
            if pid == 0 || pid != process(GetShellWindow()) {
                return Err(Error::new(E_FAIL, "Explorer is restarting"));
            }
            let raised = raised(progman);
            if raised {
                let view = child(progman, VIEW);
                if view.is_some() {
                    open_raised_layer(progman, previous.is_none());
                } else if child(progman, WORKER).is_none() {
                    return Err(Error::new(E_FAIL, "raised desktop is not ready"));
                }
                return Ok(Self { parent: progman, view, raised });
            }
            if let Some(found) = legacy(progman, pid) {
                return Ok(found);
            }
            // Hiding the icons can temporarily remove DefView. Preserve a
            // previously identified back layer until the view returns.
            if let Some(old) = previous
                && !old.raised
                && process(old.parent) == pid
                && IsWindowVisible(old.parent).as_bool()
                && child(old.parent, VIEW).is_none()
            {
                return Ok(old);
            }
            open_layer(progman, || legacy(progman, pid))
                .ok_or_else(|| Error::new(E_FAIL, "waiting for Explorer's wallpaper WorkerW"))
        }
    }

    pub fn create(&self, display: &Display) -> Result<Window> {
        let mut style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;
        if self.raised {
            style |= WS_EX_LAYERED;
        }
        let (width, height) = display.size();
        // SAFETY: Class is registered and parent was selected from the
        // shell. On partial failure Window drops only our own new child.
        unsafe {
            let window = Window(CreateWindowExW(
                style,
                WALL,
                w!("Crosswave"),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                width as i32,
                height as i32,
                Some(self.parent),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?);
            if self.raised {
                SetLayeredWindowAttributes(window.0, COLORREF(0), 255, LWA_ALPHA)?;
            }
            self.place(&window, display)?;
            Ok(window)
        }
    }

    /// Repair only if displaced. Adjacent Crosswave windows form one group
    /// below the icon view. Never reorder any other app's windows.
    pub fn place(&self, window: &Window, display: &Display) -> Result<()> {
        let hwnd = window.0;
        let r = display.bounds;
        let (width, height) = display.size();
        // SAFETY: Only modify a live child we own. All coordinates start
        // in physical, virtual-screen space and may be negative.
        unsafe {
            if !window.alive() || GetParent(hwnd)? != self.parent {
                return Err(Error::new(E_HANDLE, "desktop child lost"));
            }
            let anchor = if self.raised { self.view.unwrap_or(HWND_TOP) } else { HWND_TOP };
            let mut above = GetWindow(hwnd, GW_HWNDPREV).unwrap_or(HWND_TOP);
            while above != HWND_TOP && process(above) == std::process::id() {
                above = GetWindow(above, GW_HWNDPREV).unwrap_or(HWND_TOP);
            }
            let mut current = RECT::default();
            GetWindowRect(hwnd, &mut current)?;
            if current == r && above == anchor && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 {
                return Ok(());
            }
            let mut point = POINT { x: r.left, y: r.top };
            ScreenToClient(self.parent, &mut point).ok()?;
            SetWindowPos(
                hwnd,
                Some(anchor),
                point.x,
                point.y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::Monitors;
    use std::{
        cell::Cell,
        thread,
        time::{Duration, Instant},
    };
    use windows::Win32::{
        Graphics::Gdi::{CreateSolidBrush, GetDC, GetPixel, ReleaseDC},
        UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
    };

    thread_local! {
        /// How often the shell was asked, and which request it understands.
        static ASKED: Cell<(u32, usize)> = const { Cell::new((0, 0)) };
    }

    /// An Explorer that opens the layer only when it is asked, as on a PC that never had a live wallpaper.
    unsafe extern "system" fn shell(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: Called by Windows with a live window of this thread.
        unsafe {
            if message == SPAWN_WORKER {
                let (count, understood) = ASKED.get();
                ASKED.set((count + 1, understood));
                if w.0 == understood {
                    window(WORKER, Some(hwnd));
                }
            }
            DefWindowProcW(hwnd, message, w, l)
        }
    }

    fn window(class: PCWSTR, parent: Option<HWND>) -> HWND {
        // SAFETY: Registers a class of this process, which may exist already, and makes a hidden window of it.
        unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(shell), lpszClassName: class, ..Default::default() };
            RegisterClassW(&class);
            let style = if parent.is_some() { WS_CHILD } else { WS_POPUP };
            let name = class.lpszClassName;
            CreateWindowExW(Default::default(), name, None, style, 0, 0, 1, 1, parent, None, None, None).unwrap()
        }
    }

    #[test]
    fn a_fresh_raised_desktop_is_asked_once_for_the_layer_behind_the_icons() {
        for (understood, expected) in [(0xd, 1), (0, 2), (1, 2)] {
            ASKED.set((0, understood));
            let progman = window(w!("Crosswave.TestShell"), None);
            window(VIEW, Some(progman));
            open_raised_layer(progman, true);
            assert_eq!(ASKED.get().0, expected);
            let opened = child(progman, WORKER).is_some();
            assert_eq!(opened, understood != 1);
            if opened {
                open_raised_layer(progman, true);
                assert_eq!(ASKED.get().0, expected, "an open layer needs no request");
            }
            // SAFETY: A window of this thread, which takes its children with it.
            unsafe { DestroyWindow(progman) }.unwrap();
        }
    }

    const PINK: COLORREF = COLORREF(0x00b4_14ff);

    /// The top-level window that covers the desktop at a point, if one does.
    fn cover(desktop: &Desktop, (x, y): (i32, i32)) -> Option<HWND> {
        // SAFETY: Only looks for windows.
        let [top, icons] =
            unsafe { [WindowFromPoint(POINT { x, y }), desktop.view.unwrap()].map(|w| GetAncestor(w, GA_ROOT)) };
        (top != icons && !top.is_invalid()).then_some(top)
    }

    /// How much of the uncovered desktop shows a wallpaper in one plain color, from 0 to 1.
    fn visible(desktop: &Desktop, display: &Display) -> f32 {
        let window = desktop.create(display).unwrap();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            crate::win::pump();
            thread::sleep(Duration::from_millis(20));
        }
        desktop.place(&window, display).unwrap();
        let (width, height) = display.size();
        let points: Vec<_> = (0..400)
            .map(|i| (width as i32 * (i % 20 * 2 + 1) / 40, height as i32 * (i / 20 * 2 + 1) / 40))
            .map(|(x, y)| (display.bounds.left + x, display.bounds.top + y))
            .collect();
        for &point in &points {
            if let Some(window) = cover(desktop, point) {
                let mut name = [0; 64];
                // SAFETY: The name fits its buffer. Nobody is using the PC, so its windows may go away.
                unsafe {
                    let length = GetClassNameW(window, &mut name) as usize;
                    println!("out of the way: {}", String::from_utf16_lossy(&name[..length]));
                    let _ = ShowWindow(window, SW_HIDE);
                }
            }
        }
        thread::sleep(Duration::from_secs(1));
        let free: Vec<_> = points.into_iter().filter(|&point| cover(desktop, point).is_none()).collect();
        assert!(free.len() > 200, "other windows cover the desktop");
        // SAFETY: Reads the screen and gives the context back.
        unsafe {
            let screen = GetDC(None);
            let seen = free.iter().filter(|&&(x, y)| GetPixel(screen, x, y) == PINK).count();
            ReleaseDC(None, screen);
            seen as f32 / free.len() as f32
        }
    }

    /// Run on a new PC, where no program has asked for the layer yet, this fails without [`open_raised_layer`].
    #[test]
    #[ignore = "colors the real desktop and reads the screen, so only for a PC that nobody is using"]
    fn the_wallpaper_can_be_seen_behind_the_icons() {
        // SAFETY: Registers the class of the wallpaper with a plain color. Nothing else in this process uses it.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let class = WNDCLASSW {
                lpfnWndProc: Some(shell),
                lpszClassName: WALL,
                hbrBackground: CreateSolidBrush(PINK),
                hInstance: GetModuleHandleW(None).unwrap().into(),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
        }
        let display = Monitors::default().query().unwrap().remove(0);
        // SAFETY: Only looks for a window.
        let progman = unsafe { FindWindowW(w!("Progman"), None) }.expect("Explorer is not running");
        let hidden = Desktop { parent: progman, view: child(progman, VIEW), raised: raised(progman) };
        let fresh = hidden.raised && child(progman, WORKER).is_none();
        let before = fresh.then(|| visible(&hidden, &display));
        let desktop = Desktop::find(None).unwrap();
        let after = visible(&desktop, &display);
        println!("{desktop:?}, layer missing at first: {fresh}, visible without it {before:?}, with it {after}");
        assert!(after > 0.5, "the wallpaper is hidden");
    }
}
