//! All callbacks run on the message thread. Queue value events instead of
//! borrowing the application across reentrant calls into user32 or DXGI.
use crate::{
    activity,
    args::{Command, Size},
    import_ui,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Dwm::*,
        System::{Com::*, LibraryLoader::*, Threading::*},
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, PCWSTR, PWSTR, Result, w},
};

/// Gives back all memory that is not needed at the moment.
pub fn shrink() {
    // SAFETY: Both sizes at their maximum ask for nothing but this. What is needed after all comes back by itself.
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

const PREVIEW: PCWSTR = w!("Crosswave.Preview");
pub const WALL: PCWSTR = w!("Crosswave.Wallpaper");
pub const TRAY: u32 = WM_APP + 1;
pub const EDITOR: u32 = WM_APP + 2;
/// Space or Enter on the icon. The Windows metadata lacks this macro.
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

thread_local! {
    static TASKBAR: Cell<u32> = const { Cell::new(0) };
    static IPC: Cell<u32> = const { Cell::new(0) };
    static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
}

#[derive(Debug)]
pub enum Event {
    Align(crate::align::Input),
    Editor,
    Command(Command),
    /// Where the icon's menu should open, and whether the keyboard asked for it.
    Menu {
        at: (i32, i32),
        keyboard: bool,
    },
    Taskbar,
    Layout,
    Coverage,
    Power,
    Display(bool),
    Suspend(bool),
    Session(u32),
}

/// The name of something that only one copy may have. Development copies can have a name of their own, which keeps
/// them apart from the one that the desktop uses.
fn unique(name: &str) -> HSTRING {
    let own = std::env::var("CROSSWAVE_INSTANCE").map(|name| format!(".{name}")).unwrap_or_default();
    HSTRING::from(format!("{name}{own}"))
}

fn controller_class() -> HSTRING {
    unique("Crosswave.Controller.v1")
}

pub fn post(event: Event) {
    EVENTS.with_borrow_mut(|events| events.push_back(event));
}

/// What has to be settled before anything else happens in the process.
pub fn prepare() -> Result<()> {
    // SAFETY: Nothing has loaded a library by name or made a window yet. Files next to a portable copy must not run.
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
    }
}

pub struct Com;
impl Com {
    pub fn init() -> Result<Self> {
        // SAFETY: Each thread that shows windows calls this once, first. Balanced in Drop.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: Created on this thread and outlives all COM interfaces.
        unsafe { CoUninitialize() }
    }
}

pub struct Handle(pub HANDLE);
impl Handle {
    pub fn ready(&self) -> Result<bool> {
        // SAFETY: One zero-time query on an owned waitable handle.
        match unsafe { WaitForSingleObject(self.0, 0) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(Error::from_thread()),
        }
    }

    pub fn new(handle: HANDLE) -> Result<Self> {
        if handle.is_invalid() { Err(Error::from_hresult(E_HANDLE)) } else { Ok(Self(handle)) }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Sole owner of a closeable kernel handle.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// The program behind a window, if it is another file than ours, such as an earlier version of a portable copy.
fn other_program(window: HWND) -> Option<Handle> {
    let mut pid = 0;
    let mut path = vec![0; 32768];
    let mut length = path.len() as u32;
    // SAFETY: Asks only for the right to wait and to read the path. The length is that of the buffer.
    let process = unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid).ok()?);
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length).ok()?;
        process
    };
    let theirs = std::fs::canonicalize(OsString::from_wide(&path[..length as usize])).ok()?;
    let ours = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    (theirs != ours).then_some(process)
}

/// Keep the mutex alive until all primary windows are gone. A secondary
/// launch can arrive between CreateMutex and CreateWindow.
///
/// A copy from another file gives way, or an update would seem to change nothing while the old version still runs.
pub fn claim(command: Command) -> Result<Option<Handle>> {
    // SAFETY: Named objects and messages use static NUL-terminated strings.
    unsafe {
        let ipc = RegisterWindowMessageW(w!("Crosswave.Command.v1"));
        if ipc == 0 {
            return Err(Error::from_thread());
        }
        IPC.set(ipc);
        let mutex = Handle(CreateMutexW(None, false, &unique(r"Local\Crosswave.Single.v1"))?);
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Ok(Some(mutex));
        }
        let starts = matches!(command, Command::Show | Command::Settings | Command::Assets);
        let replace = |window, message, command: Command| -> Result<bool> {
            let Some(process) = other_program(window).filter(|_| starts) else { return Ok(false) };
            PostMessageW(Some(window), message, WPARAM(command as usize), LPARAM(0))?;
            if WaitForSingleObject(process.0, 10_000) != WAIT_OBJECT_0 {
                return Err(Error::new(E_FAIL, "another copy of Crosswave did not close"));
            }
            Ok(true)
        };
        for _ in 0..100 {
            if let Ok(hwnd) = FindWindowW(&controller_class(), None) {
                if replace(hwnd, ipc, Command::Exit)? {
                    return Ok(Some(mutex));
                }
                // Opening a program that runs already has to show something.
                let command = if command == Command::Show { Command::Settings } else { command };
                if command == Command::Settings {
                    allow_front(hwnd);
                }
                PostMessageW(Some(hwnd), ipc, WPARAM(command as usize), LPARAM(0))?;
                return Ok(None);
            }
            // The first copy may still be asking for the PS3 update file.
            if let Ok(hwnd) = FindWindowW(crosswave_ui::CLASS, &HSTRING::from(import_ui::TITLE)) {
                if replace(hwnd, WM_CLOSE, Command::Exit)? {
                    return Ok(Some(mutex));
                }
                allow_front(hwnd);
                let message = if command == Command::Exit { WM_CLOSE } else { import_ui::FRONT };
                PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0))?;
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(Error::new(E_FAIL, "existing Crosswave controller unavailable"))
    }
}

/// Lets the other copy's window come to the front.
fn allow_front(hwnd: HWND) {
    let mut pid = 0;
    // SAFETY: Only asks for the owner of a window and passes our own right on to it.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
    }
}

/// Sends a command to the controller window from another thread.
pub fn send(controller: HWND, command: Command) {
    // SAFETY: Registration returns the number that the controller knows. A
    // window that is gone rejects the message.
    unsafe {
        let ipc = RegisterWindowMessageW(w!("Crosswave.Command.v1"));
        let _ = PostMessageW(Some(controller), ipc, WPARAM(command as usize), LPARAM(0));
    }
}

pub struct Window(pub HWND);

impl Window {
    pub fn alive(&self) -> bool {
        let mut pid = 0;
        // SAFETY: Handles may have gone stale during Explorer restart.
        unsafe { GetWindowThreadProcessId(self.0, Some(&mut pid)) == GetCurrentThreadId() && pid == std::process::id() }
    }

    pub fn controller() -> Result<Self> {
        // SAFETY: Static classes, callbacks and resources live for the process.
        unsafe {
            let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
            if taskbar == 0 {
                return Err(Error::from_thread());
            }
            TASKBAR.set(taskbar);
            let instance = GetModuleHandleW(None)?.into();
            let cursor = LoadCursorW(None, IDC_ARROW)?;
            let controller = controller_class();
            let classes = [
                (PCWSTR(controller.as_ptr()), controller_proc as _),
                (PREVIEW, preview_proc as _),
                (WALL, wall_proc as _),
                (crate::align::CLASS, crate::align::procedure as _),
            ];
            for (name, proc) in classes {
                let class = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: name,
                    lpfnWndProc: Some(proc),
                    hCursor: cursor,
                    ..Default::default()
                };
                if RegisterClassW(&class) == 0 {
                    return Err(Error::from_thread());
                }
            }
            // A message-only window would miss shell broadcasts.
            Ok(Self(CreateWindowExW(
                WS_EX_TOOLWINDOW,
                &controller,
                w!("Crosswave"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?))
        }
    }

    pub fn preview((width, height): Size) -> Result<Self> {
        let mut r = RECT { right: width as i32, bottom: height as i32, ..Default::default() };
        // SAFETY: Registered class, valid client rectangle and optional dark
        // frame attribute. Older DWM versions can ignore this attribute.
        unsafe {
            AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0), GetDpiForSystem())?;
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PREVIEW,
                w!("Crosswave"),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                r.right - r.left,
                r.bottom - r.top,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            let dark = 1i32;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of_val(&dark) as u32,
            );
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            Ok(Self(hwnd))
        }
    }

    pub fn client(&self) -> Result<RECT> {
        let mut rect = RECT::default();
        // SAFETY: Valid output storage. Failure propagates for stale windows.
        unsafe {
            GetClientRect(self.0, &mut rect)?;
        }
        Ok(rect)
    }

    pub fn minimized(&self) -> bool {
        // SAFETY: User32 tests the borrowed preview handle.
        unsafe { IsIconic(self.0).as_bool() }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if self.alive() {
            // SAFETY: Own window on this thread, still alive.
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

unsafe extern "system" fn controller_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        EDITOR => post(Event::Editor),
        WM_CLOSE => post(Event::Command(Command::Exit)),
        WM_DISPLAYCHANGE => crate::align::layout_changed(),
        WM_SETTINGCHANGE | WM_DPICHANGED => post(Event::Layout),
        WM_WTSSESSION_CHANGE => post(Event::Session(w.0 as u32)),
        WM_POWERBROADCAST => {
            // SAFETY: Forward the untouched OS notification payload synchronously.
            unsafe {
                activity::power_event(w.0 as u32, l);
            }
            return LRESULT(1);
        }
        // Low word: what happened. The position comes in the other argument.
        TRAY => match l.0 as u32 & 0xffff {
            NIN_SELECT | NIN_KEYSELECT => post(Event::Command(Command::Settings)),
            WM_CONTEXTMENU => {
                let at = (i32::from(w.0 as u16 as i16), i32::from((w.0 >> 16) as u16 as i16));
                let mut pointer = POINT::default();
                // SAFETY: Writes one point on the stack.
                let known = unsafe { GetCursorPos(&mut pointer) }.is_ok();
                let keyboard = known && (pointer.x - at.0).abs().max((pointer.y - at.1).abs()) > 2;
                post(Event::Menu { at, keyboard });
            }
            _ => {}
        },
        m if m == TASKBAR.get() => post(Event::Taskbar),
        m if m == IPC.get() => {
            if let Some(cmd) = Command::decode(w.0) {
                post(Event::Command(cmd))
            }
        }
        // SAFETY: Unhandled messages passed through verbatim.
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
    LRESULT(0)
}

unsafe extern "system" fn preview_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            post(Event::Command(Command::Exit));
            return LRESULT(0);
        }
        WM_SIZE | WM_EXITSIZEMOVE => post(Event::Layout),
        WM_DPICHANGED => {
            // SAFETY: Suggested RECT is valid during WM_DPICHANGED only. Another program could send the message without one.
            unsafe {
                if let Some(r) = (l.0 as *const RECT).as_ref() {
                    let flags = SWP_NOACTIVATE | SWP_NOZORDER;
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
                }
            }
        }
        _ => {}
    }
    // SAFETY: No retained message pointers, original parameters.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

unsafe extern "system" fn wall_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_NCDESTROY | WM_DPICHANGED | WM_DPICHANGED_AFTERPARENT => post(Event::Layout),
        _ => {}
    }
    // SAFETY: Other messages are standard child window messages.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

pub fn pump() -> VecDeque<Event> {
    let mut msg = MSG::default();
    // SAFETY: Dispatch only messages returned for this thread. The budget
    // prevents a flood of input from starving render deadlines.
    unsafe {
        for _ in 0..256 {
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                break;
            }
            if msg.message == WM_QUIT {
                post(Event::Command(Command::Exit));
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    EVENTS.with_borrow_mut(std::mem::take)
}

pub struct Timer(Handle);
impl Timer {
    pub fn new() -> Result<Self> {
        // SAFETY: Private auto-reset timer, no callbacks. Fall back gracefully
        // when high-resolution timers are unavailable.
        unsafe {
            let create = |flags| CreateWaitableTimerExW(None, None, flags, TIMER_ALL_ACCESS.0);
            Ok(Self(Handle(create(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION).or_else(|_| create(0))?)))
        }
    }

    /// Return the consumed latency handle's index, or None on timeout/input.
    pub fn wait(&self, handles: &mut Vec<HANDLE>, until: Instant) -> Result<Option<usize>> {
        if EVENTS.with_borrow(|q| !q.is_empty()) {
            return Ok(None);
        }
        let count = handles.len();
        // SAFETY: The timer and every supplied swap chain remain alive for
        // the entire wait. No message dispatch here can destroy them.
        unsafe {
            let remaining = until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            // A coarse message timeout suffices for the housekeeping poll.
            // Arm a high-resolution timer only for short frame deadlines.
            let timeout = if remaining <= Duration::from_millis(250) {
                let due = -(remaining.as_nanos().div_ceil(100) as i64);
                let Handle(timer) = self.0;
                SetWaitableTimer(timer, &due, 0, None, None, false)?;
                handles.push(timer);
                INFINITE
            } else {
                remaining.as_millis() as u32
            };
            let result = MsgWaitForMultipleObjectsEx(Some(handles), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            if result == WAIT_FAILED {
                return Err(Error::from_thread());
            }
            let index = (result.0 - WAIT_OBJECT_0.0) as usize;
            Ok((index < count).then_some(index))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::align::{Input::Key, procedure};
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    #[test]
    fn either_display_change_precedes_done_in_the_same_pump() {
        for receive in [controller_proc, procedure] {
            // SAFETY: Neither message uses the window handle or carries a pointer.
            unsafe {
                receive(HWND::default(), WM_DISPLAYCHANGE, WPARAM(0), LPARAM(0));
                procedure(HWND::default(), WM_KEYDOWN, WPARAM(VK_RETURN.0.into()), LPARAM(1));
            }
            let mut events = pump();
            assert!(matches!(events.pop_front(), Some(Event::Align(Key(VK_ESCAPE, _)))));
            assert!(matches!(events.pop_front(), Some(Event::Layout)));
            assert!(matches!(events.pop_front(), Some(Event::Align(Key(VK_RETURN, _)))));
        }
    }

    #[test]
    fn held_keys_switch_nothing_back_and_forth_during_alignment() {
        for key in [VK_RETURN, VK_R, VK_T, VK_V, VK_LEFT, VK_PRIOR, VK_NEXT, VK_ADD] {
            // SAFETY: The key handler only reads the key and flags, with no window or pointers.
            unsafe {
                procedure(HWND::default(), WM_KEYDOWN, WPARAM(key.0.into()), LPARAM(1 | (1 << 30)));
            }
            let mut events = pump();
            if matches!(key, VK_RETURN | VK_R | VK_T | VK_V) {
                assert!(events.is_empty());
            } else {
                assert!(matches!(events.pop_front(), Some(Event::Align(Key(k, _))) if k == key));
            }
        }
    }
}
