//! Event-driven pause reasons. Accessibility hooks are out-of-context and
//! delivered on this thread. Callbacks only mark coverage dirty.
use crate::{
    display::Display,
    win::{Event, post},
};
use crosswave_core::settings::Settings;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Dwm::*,
        System::{Power::*, RemoteDesktop::*, SystemServices::*, Threading::GetCurrentProcessId},
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::{BOOL, PWSTR},
};

#[derive(Default)]
pub struct Activity {
    pub manual: bool,
    pub suspended: bool,
    pub screen_off: bool,
    locked: bool,
    disconnected: bool,
    battery: bool,
    saver: bool,
}

impl Activity {
    pub fn paused(&self, settings: &Settings) -> bool {
        self.manual || self.resting() || self.saver || self.battery && settings.pause_on_battery
    }

    /// Whether nobody can see anything until Windows says otherwise.
    pub fn resting(&self) -> bool {
        self.screen_off || self.session_inactive()
    }

    pub fn session_inactive(&self) -> bool {
        self.suspended || self.locked || self.disconnected
    }

    pub fn power(&mut self) {
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: Fully writable status buffer.
        if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
            self.battery = status.ACLineStatus == 0;
            self.saver = status.SystemStatusFlag == 1;
        }
    }

    pub fn session(&mut self, event: u32) {
        match event {
            WTS_SESSION_LOCK => self.locked = true,
            WTS_SESSION_UNLOCK => self.locked = false,
            WTS_REMOTE_DISCONNECT | WTS_CONSOLE_DISCONNECT => self.disconnected = true,
            WTS_REMOTE_CONNECT | WTS_CONSOLE_CONNECT => {
                self.disconnected = false;
                self.screen_off = false;
                self.query_session();
            }
            _ => {}
        }
    }

    pub fn query_session(&mut self) {
        let mut data = PWSTR::null();
        let mut bytes = 0;
        // SAFETY: Local session query. Read only a complete level-1 reply
        // from the WTS allocation, then release it with its matching API.
        unsafe {
            if WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut data, &mut bytes).is_ok() {
                if bytes as usize >= size_of::<WTSINFOEXW>() && !data.is_null() {
                    let info = &*data.0.cast::<WTSINFOEXW>();
                    if info.Level == 1 {
                        let state = info.Data.WTSInfoExLevel1;
                        self.locked = state.SessionFlags as u32 == WTS_SESSIONSTATE_LOCK;
                        self.disconnected = state.SessionState == WTSDisconnected;
                    }
                }
                WTSFreeMemory(data.0.cast());
            }
        }
    }
}

pub unsafe fn power_event(kind: u32, l: LPARAM) {
    match kind {
        PBT_APMSUSPEND => post(Event::Suspend(true)),
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => post(Event::Suspend(false)),
        PBT_POWERSETTINGCHANGE if l.0 != 0 => {
            // SAFETY: During the PBT_POWERSETTINGCHANGE callback lParam
            // points to a variable-size POWERBROADCAST_SETTING. The session
            // state is a DWORD in 0..=2, with its low byte at Data[0].
            let setting = unsafe { &*(l.0 as *const POWERBROADCAST_SETTING) };
            if setting.PowerSetting == GUID_SESSION_DISPLAY_STATUS && setting.DataLength >= 4 {
                post(Event::Display(setting.Data[0] == 0));
            } else {
                post(Event::Power);
            }
        }
        _ => post(Event::Power),
    }
}

pub struct Notifications {
    hwnd: HWND,
    wts: bool,
    power: Vec<HPOWERNOTIFY>,
    hooks: Vec<HWINEVENTHOOK>,
}

impl Notifications {
    pub fn new(hwnd: HWND) -> Self {
        let mut power = Vec::new();
        // SAFETY: The hidden top-level controller outlives these
        // registrations. No DLL injection or cross-thread callback.
        unsafe {
            let wts = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION).is_ok();
            if !wts {
                crate::log!("WTS registration failed, polling session status");
            }
            for guid in [GUID_SESSION_DISPLAY_STATUS, GUID_POWER_SAVING_STATUS, GUID_ACDC_POWER_SOURCE] {
                match RegisterPowerSettingNotification(HANDLE(hwnd.0), &guid, DEVICE_NOTIFY_WINDOW_HANDLE) {
                    Ok(n) => power.push(n),
                    Err(e) => crate::log!("power registration failed: {e}"),
                }
            }
            Self { hwnd, wts, power, hooks: Vec::new() }
        }
    }

    /// Whether to report when windows move, which may cover a display.
    pub fn watch(&mut self, on: bool) {
        // SAFETY: Each hook is released once on the thread that made it. No DLL injection or cross-thread callback.
        unsafe {
            for hook in self.hooks.drain(..) {
                let _ = UnhookWinEvent(hook);
            }
            if !on {
                return;
            }
            for (first, last) in [
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
                (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
                (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            ] {
                let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
                let hook = SetWinEventHook(first, last, None, Some(hook), 0, 0, flags);
                if !hook.is_invalid() {
                    self.hooks.push(hook);
                }
            }
        }
    }

    /// Whether Windows reports when the user locks the PC and comes back.
    pub fn session(&self) -> bool {
        self.wts
    }

    pub fn poll_session(&self, activity: &mut Activity) {
        if !self.wts {
            activity.query_session();
        }
    }
}

impl Drop for Notifications {
    fn drop(&mut self) {
        self.watch(false);
        // SAFETY: Match successful registrations once on their thread.
        unsafe {
            for n in self.power.drain(..) {
                let _ = UnregisterPowerSettingNotification(n);
            }
            if self.wts {
                let _ = WTSUnRegisterSessionNotification(self.hwnd);
            }
        }
    }
}

unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != 0 || child != 0 {
        return;
    }
    // Programs show and hide parts of their windows all the time, and only whole windows can cover a display.
    // SAFETY: A query that fails for windows that are gone already.
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if root.is_invalid() || root == hwnd {
        post(Event::Coverage)
    }
}

fn covers(window: RECT, display: &Display, maximized: bool) -> bool {
    let inside =
        |r: RECT| window.left <= r.left && window.top <= r.top && window.right >= r.right && window.bottom >= r.bottom;
    inside(display.bounds) || (maximized && inside(display.work))
}

struct Coverage<'a> {
    displays: &'a [Display],
    covered: &'a mut [bool],
}

pub fn coverage(displays: &[Display]) -> Vec<bool> {
    let mut covered = vec![false; displays.len()];
    let mut check = Coverage { displays, covered: &mut covered };
    // SAFETY: EnumWindows is synchronous. The callback has exclusive
    // access to check for the duration of enumeration.
    unsafe {
        let _ = EnumWindows(Some(inspect), LPARAM((&raw mut check) as isize));
    }
    covered
}

unsafe extern "system" fn inspect(hwnd: HWND, param: LPARAM) -> BOOL {
    // SAFETY: EnumWindows supplied a top-level handle and our scoped
    // Coverage pointer. All queried output buffers are local and sized.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        // The settings may cover the wallpaper that is being set up.
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        if process == GetCurrentProcessId() {
            return BOOL(1);
        }
        let check = &mut *(param.0 as *mut Coverage<'_>);
        let mut bounds = RECT::default();
        if GetWindowRect(hwnd, &mut bounds).is_err() {
            return BOOL(1);
        }
        let maximized = IsZoomed(hwnd).as_bool();
        if !check.displays.iter().any(|d| covers(bounds, d, maximized)) {
            return BOOL(1);
        }
        let mut name = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut name);
        let name = String::from_utf16_lossy(&name[..len as usize]);
        // Show Desktop can raise the icon host above other top-level
        // windows. Nothing below that host occludes this wallpaper.
        if matches!(name.as_str(), "Progman" | "WorkerW")
            && FindWindowExW(Some(hwnd), None, windows::core::w!("SHELLDLL_DefView"), None).is_ok()
        {
            return BOOL(0);
        }
        if matches!(name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return BOOL(1);
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of_val(&cloaked) as u32);
        if cloaked != 0 {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex_style & WS_EX_LAYERED.0 != 0 {
            let mut alpha = 255;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
            if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_ok()
                && flags.contains(LWA_ALPHA)
                && alpha < 255
            {
                return BOOL(1);
            }
        }
        for (display, covered) in check.displays.iter().zip(check.covered.iter_mut()) {
            *covered |= covers(bounds, display, maximized);
        }
        BOOL::from(!check.covered.iter().all(|v| *v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_origin_work_area_and_spanning_fullscreen() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let d = Display { hz: 144, work: r(-1920, -100, 0, 940), ..Display::preview(r(-1920, -100, 0, 980)) };
        assert!(covers(d.bounds, &d, false));
        assert!(covers(d.work, &d, true));
        assert!(!covers(d.work, &d, false));
        assert!(!covers(r(-1919, -100, 0, 980), &d, true));
        assert!(covers(r(-1920, -100, 3840, 2160), &d, false));
        assert!(!covers(r(0, 0, 1920, 1080), &d, true));
    }

    #[test]
    fn only_leaving_the_session_ends_alignment() {
        let mut a = Activity { screen_off: true, ..Default::default() };
        assert!(a.resting() && !a.session_inactive());
        a.session(WTS_SESSION_LOCK);
        assert!(a.session_inactive());
        a.session(WTS_SESSION_UNLOCK);
        assert!(!a.session_inactive());
        a.suspended = true;
        assert!(a.session_inactive());
        for event in [WTS_REMOTE_DISCONNECT, WTS_CONSOLE_DISCONNECT] {
            let mut a = Activity::default();
            a.session(event);
            assert!(a.session_inactive());
        }
    }

    #[test]
    fn pause_reasons_are_independent() {
        let mut s = Settings::default();
        let mut a = Activity { battery: true, ..Default::default() };
        assert!(!a.paused(&s));
        s.pause_on_battery = true;
        assert!(a.paused(&s));
        assert!(!a.resting());
        a.session(WTS_SESSION_LOCK);
        a.battery = false;
        assert!(a.paused(&s) && a.resting());
        a.saver = true;
        a.session(WTS_SESSION_UNLOCK);
        assert!(a.paused(&s));
    }
}
