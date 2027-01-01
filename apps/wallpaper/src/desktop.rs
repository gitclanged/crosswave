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
            let raised = GetWindowLongW(progman, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
            if raised {
                let view = child(progman, VIEW);
                if view.is_none() && child(progman, WORKER).is_none() {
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
            for (wp, lp) in [(0xd, 1), (0, 0)] {
                SendMessageTimeoutW(progman, SPAWN_WORKER, WPARAM(wp), LPARAM(lp), SMTO_ABORTIFHUNG, 500, None);
                if let Some(found) = legacy(progman, pid) {
                    return Ok(found);
                }
            }
            Err(Error::new(E_FAIL, "waiting for Explorer's wallpaper WorkerW"))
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
