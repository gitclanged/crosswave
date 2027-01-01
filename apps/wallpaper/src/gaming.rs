//! Finds out whether a game is open, so that the wallpaper can get out of its way.
//!
//! Nothing here reads or changes the memory of a game. Programs that guard against cheating dislike that, so it only asks
//! Windows for the paths of programs that have a window.
use crosswave_core::settings::Settings;
use std::{
    collections::HashMap,
    os::windows::ffi::OsStringExt,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Registry::*, Threading::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{BOOL, PCWSTR, PWSTR, w},
};

/// Games close one window and open another when they start or change the resolution.
const LINGER: Duration = Duration::from_secs(3);

/// Where the shops keep their games, in lower case.
const LIBRARIES: [&str; 9] = [
    r"\steamapps\common\",
    r"\xboxgames\",
    r"\epic games\",
    r"\gog galaxy\games\",
    r"\gog games\",
    r"\riot games\",
    r"\ea games\",
    r"\ubisoft game launcher\games\",
    r"\rockstar games\",
];
/// What else is there: the shops themselves, and tools that stay open all day.
const TOOLS: [&str; 22] = [
    r"\epic games\launcher\",
    r"\epic games\ue_",
    r"\epic games\twinmotion",
    r"\epic games\epic online services\",
    r"\riot games\riot client\",
    r"\rockstar games\launcher\",
    r"\rockstar games\social club\",
    r"\common\wallpaper_engine\",
    r"\common\steamvr\",
    r"\common\obs studio\",
    r"\common\lossless scaling\",
    r"\common\borderless gaming\",
    r"\common\displayfusion\",
    r"\common\soundpad\",
    r"\common\blender\",
    r"\common\krita\",
    r"\common\aseprite\",
    r"\common\godot engine\",
    r"\common\sharex\",
    r"\common\virtual desktop",
    r"\common\fpsvr\",
    r"\common\vtube studio\",
];

/// A window that keeps the wallpaper away.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Open {
    window: HWND,
    process: u32,
    why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    /// It is a game, whatever its window looks like.
    Game,
    /// It has a display to itself, as older games do and some film players. Until it gives that up. A minimised game has not.
    Alone,
    /// It fills a display at the moment.
    Fills,
}

#[derive(Default)]
pub struct Gaming {
    known: Known,
    /// Whether the programs that have windows are games. Each has to be looked at once.
    programs: HashMap<u32, bool>,
    open: Option<Open>,
    closed: Option<Instant>,
    /// The user wants to see the wallpaper although these programs are open. With their paths, because Windows can give the
    /// number of a program that has ended to another one.
    ignored: Vec<(Open, Option<String>)>,
}

impl Gaming {
    /// Whether the wallpaper should be away now.
    pub fn check(&mut self, settings: &Settings, now: Instant) -> bool {
        if !settings.suspends() {
            *self = Self::default();
            return false;
        }
        let still = self
            .open
            .as_ref()
            .is_some_and(|open| (open.why != Why::Fills || settings.suspends_for_all()) && lives(open));
        let found = if still { self.open } else { self.find(settings.suspends_for_all()) };
        self.decide(found, now)
    }

    fn decide(&mut self, found: Option<Open>, now: Instant) -> bool {
        if found.is_some() {
            (self.open, self.closed) = (found, None);
        } else if self.open.is_some() && now - *self.closed.get_or_insert(now) >= LINGER {
            (self.open, self.closed) = (None, None);
        }
        self.open.is_some()
    }

    /// Brings the wallpaper back until the present games have been closed. Some have a launcher that stays open as well.
    pub fn ignore(&mut self, settings: &Settings) {
        let mut next = self.open.take();
        while let Some(open) = next {
            self.ignored.push((open, path(open.process)));
            next = self.find(settings.suspends_for_all());
        }
        self.closed = None;
    }

    /// Whether the user has chosen to see the wallpaper with this program open.
    fn ignores(&self, process: u32) -> bool {
        self.ignored.iter().any(|(open, _)| open.process == process)
    }

    fn find(&mut self, all: bool) -> Option<Open> {
        if self.known.changed() {
            self.programs.clear();
        }
        let mut windows: Vec<(HWND, u32)> = Vec::new();
        // SAFETY: EnumWindows is synchronous, and the callback has the list to itself meanwhile.
        unsafe {
            let _ = EnumWindows(Some(list), LPARAM((&raw mut windows) as isize));
        }
        // A number can belong to another program later.
        self.programs.retain(|id, _| windows.iter().any(|(_, process)| process == id));
        // A game can be without a window for a while. A film is over when it leaves the full screen.
        self.ignored.retain(|(open, name)| match name {
            Some(_) if open.why != Why::Fills => path(open.process) == *name,
            _ => lives(open),
        });
        for &(window, process) in &windows {
            if self.ignores(process) {
                continue;
            }
            let known = &self.known;
            let game = *self.programs.entry(process).or_insert_with(|| path(process).is_some_and(|p| known.game(&p)));
            if game {
                return Some(Open { window, process, why: Why::Game });
            }
            if all && fills(window) {
                return Some(Open { window, process, why: Why::Fills });
            }
        }
        // Windows itself knows when a program has a display to itself, as older games do. It does not say which program. If
        // the user is just switching to another one, that one must not be taken for the game.
        // SAFETY: Both only query, and the foreground window may be missing.
        let window = unsafe { GetForegroundWindow() };
        if window.is_invalid() || !fills(window) {
            return None;
        }
        let process = process(window);
        // SAFETY: The same two questions again.
        let alone = unsafe {
            SHQueryUserNotificationState() == Ok(QUNS_RUNNING_D3D_FULL_SCREEN) && GetForegroundWindow() == window
        };
        (alone && process != std::process::id() && !self.ignores(process)).then_some(Open {
            window,
            process,
            why: Why::Alone,
        })
    }
}

fn process(window: HWND) -> u32 {
    let mut id = 0;
    // SAFETY: A query with one writable result. It stays 0 if the window is gone.
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    id
}

/// Whether the window is still open. A game that was only minimised is.
fn lives(open: &Open) -> bool {
    // SAFETY: Queries that fail for windows that are gone.
    process(open.window) == open.process
        && unsafe { IsWindowVisible(open.window) }.as_bool()
        && match open.why {
            Why::Game => true,
            // SAFETY: Another such query.
            Why::Alone => fills(open.window) || unsafe { IsIconic(open.window) }.as_bool(),
            Why::Fills => fills(open.window) && !cloaked(open.window),
        }
}

/// Whether Windows hides the window, for example because it is on another virtual desktop.
fn cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: A query with one writable result of the size that it says.
    unsafe {
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of_val(&cloaked) as u32);
    }
    cloaked != 0
}

/// Visible windows that could belong to a game, and their programs.
unsafe extern "system" fn list(window: HWND, param: LPARAM) -> BOOL {
    // SAFETY: EnumWindows passes a top-level window and the list of `find`. Each query writes to a local of its own size.
    unsafe {
        let windows = &mut *(param.0 as *mut Vec<(HWND, u32)>);
        let style = WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32);
        // Overlays and tools of all kinds lie over the desktop without being in its way.
        if !IsWindowVisible(window).as_bool()
            || [WS_EX_TRANSPARENT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW].iter().any(|s| style.contains(*s))
        {
            return BOOL(1);
        }
        let mut bounds = RECT::default();
        let sized = GetWindowRect(window, &mut bounds).is_ok()
            && bounds.right - bounds.left >= 320
            && bounds.bottom - bounds.top >= 200;
        if (sized || IsIconic(window).as_bool()) && !cloaked(window) {
            let id = process(window);
            if id != GetCurrentProcessId() {
                windows.push((window, id));
            }
        }
        BOOL(1)
    }
}

/// Whether the window has a whole display for itself. A maximised one leaves room for the taskbar, or would if it did not
/// hide by itself. Browsers stay maximised when a film fills the screen, but lose their frame.
fn fills(window: HWND) -> bool {
    let (mut bounds, mut name) = (RECT::default(), [0u16; 64]);
    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: Queries with fully sized, writable results.
    let (class, whole) = unsafe {
        let len = GetClassNameW(window, &mut name) as usize;
        let style = WINDOW_STYLE(GetWindowLongW(window, GWL_STYLE) as u32);
        let framed = style.contains(WS_THICKFRAME) || style.contains(WS_CAPTION);
        let whole = !(IsZoomed(window).as_bool() && framed)
            && !IsIconic(window).as_bool()
            && GetWindowRect(window, &mut bounds).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut monitor).as_bool();
        (String::from_utf16_lossy(&name[..len]), whole)
    };
    let display = monitor.rcMonitor;
    whole
        && bounds.left <= display.left
        && bounds.top <= display.top
        && bounds.right >= display.right
        && bounds.bottom >= display.bottom
        && !matches!(class.as_str(), "Progman" | "WorkerW")
}

fn path(process: u32) -> Option<String> {
    let (mut text, mut len) = ([0u16; 1024], 1024);
    // SAFETY: The weakest right that allows this question. The handle is closed right after it, and `len` holds the size of
    // the buffer before the call and that of the text after it.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let done = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut len);
        let _ = CloseHandle(handle);
        done.ok()?;
    }
    Some(lower(&text[..len as usize]))
}

fn lower(text: &[u16]) -> String {
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    std::ffi::OsString::from_wide(&text[..end]).to_string_lossy().to_lowercase()
}

/// Whether the path is that of a game from one of the shops. In lower case.
fn in_library(path: &str) -> bool {
    LIBRARIES.iter().any(|part| path.contains(part)) && !TOOLS.iter().any(|part| path.contains(part))
}

/// The programs that Windows has recognised as games, for its Game Mode. The user can add others with Win+G.
const STORE: PCWSTR = w!(r"System\GameConfigStore\Children");

/// Windows does not promise that this list stays where it is. Without it, only the shops' games count.
#[derive(Default)]
struct Known {
    paths: Vec<String>,
    watch: Option<Watch>,
    read: bool,
}

impl Known {
    fn game(&self, path: &str) -> bool {
        in_library(path) || self.paths.iter().any(|known| known == path)
    }

    /// Reads the list again if it is not up to date. A game can be added to it while it runs.
    fn changed(&mut self) -> bool {
        let watch = match self.watch.take() {
            Some(watch) if self.read && !watch.fired() => {
                self.watch = Some(watch);
                return false;
            }
            // Windows makes the list when it meets the first game.
            watch => watch.or_else(Watch::new),
        };
        if self.read && watch.is_none() {
            return false;
        }
        // Ask for news before reading, so that nothing gets lost in between.
        self.watch = watch.filter(Watch::arm);
        self.read = true;
        self.paths = self.watch.as_ref().map(|watch| games(watch.key)).unwrap_or_default();
        true
    }
}

/// An open registry key, and an event that tells when something in it has changed.
struct Watch {
    key: HKEY,
    event: HANDLE,
}

impl Watch {
    fn new() -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: A constant path and a writable result. Both handles belong to the new value, which closes them.
        unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, STORE, None, KEY_READ, &mut key).ok().ok()?;
            match CreateEventW(None, false, false, None) {
                Ok(event) => Some(Self { key, event }),
                Err(_) => {
                    let _ = RegCloseKey(key);
                    None
                }
            }
        }
    }

    fn arm(&self) -> bool {
        // SAFETY: Both handles are live. The thread that asks is the one that draws, and it lives as long as the program.
        unsafe {
            RegNotifyChangeKeyValue(
                self.key,
                true,
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                Some(self.event),
                true,
            )
        }
        .is_ok()
    }

    fn fired(&self) -> bool {
        // SAFETY: A live event, and no waiting.
        unsafe { WaitForSingleObject(self.event, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: Each was opened once. Closing the key also ends the notification.
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.event);
        }
    }
}

fn games(key: HKEY) -> Vec<String> {
    let mut paths = Vec::new();
    for i in 0.. {
        let (mut name, mut len) = ([0u16; 256], 256);
        let (mut text, mut size) = ([0u16; 1024], 2048);
        // SAFETY: Each buffer comes with its size, in characters or bytes as the call wants it. The name ends with a zero.
        unsafe {
            if RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            let (name, value) = (PCWSTR(name.as_ptr()), w!("MatchedExeFullPath"));
            let text = text.as_mut_ptr().cast();
            if RegGetValueW(key, name, value, RRF_RT_REG_SZ, None, Some(text), Some(&mut size)).is_err() {
                continue;
            }
        }
        paths.push(lower(&text));
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_of_the_shops_count_but_not_their_tools() {
        for game in [
            r"d:\steamlibrary\steamapps\common\half-life 2\hl2.exe",
            r"c:\xboxgames\forza horizon 5\content\forzahorizon5.exe",
            r"c:\program files\epic games\fortnite\fortnitegame\binaries\win64\game.exe",
            r"c:\riot games\valorant\live\valorant.exe",
        ] {
            assert!(in_library(game), "{game}");
        }
        for tool in [
            r"c:\program files (x86)\steam\steam.exe",
            r"c:\program files (x86)\steam\steamapps\common\wallpaper_engine\wallpaper64.exe",
            r"c:\program files (x86)\epic games\launcher\portal\binaries\win64\epicgameslauncher.exe",
            r"c:\riot games\riot client\riotclientservices.exe",
            r"c:\program files\epic games\ue_5.4\engine\binaries\win64\unrealeditor.exe",
            r"c:\windows\explorer.exe",
        ] {
            assert!(!in_library(tool), "{tool}");
        }
        let known = Known { paths: vec![r"c:\emulators\one.exe".into()], ..Known::default() };
        assert!(known.game(r"c:\emulators\one.exe") && !known.game(r"c:\emulators\two.exe"));
    }

    #[test]
    fn the_wallpaper_stays_away_while_a_game_changes_its_window() {
        let (mut gaming, start) = (Gaming::default(), Instant::now());
        let after = |seconds: f32| start + Duration::from_secs_f32(seconds);
        let window = |n: usize| Some(Open { window: HWND(n as _), process: 7, why: Why::Game });
        assert!(!gaming.decide(None, start));
        assert!(gaming.decide(window(1), after(1.)));
        assert!(gaming.decide(None, after(2.)) && gaming.decide(None, after(4.)));
        assert!(gaming.decide(window(2), after(4.5)));
        // The time counts from the moment when the last window closed.
        assert!(gaming.decide(None, after(6.)) && gaming.decide(None, after(8.)));
        assert!(!gaming.decide(None, after(9.)));
    }

    #[test]
    fn the_user_can_have_the_wallpaper_back() {
        let (mut gaming, now) = (Gaming::default(), Instant::now());
        assert!(gaming.decide(Some(Open { window: HWND(1 as _), process: 7, why: Why::Game }), now));
        gaming.open = Some(Open { process: std::process::id(), ..gaming.open.unwrap() });
        gaming.ignore(&Settings::default());
        assert!(gaming.ignores(std::process::id()) && !gaming.decide(None, now));
        // Even while it has no window.
        gaming.find(false);
        assert!(gaming.ignores(std::process::id()));
    }

    #[test]
    fn all_open_games_can_be_ignored_at_once() {
        let mut gaming = Gaming::default();
        gaming.find(false);
        // Any programs with windows on this PC will do. Each of them is a game now.
        gaming.programs.values_mut().for_each(|game| *game = true);
        let games: Vec<u32> = gaming.programs.keys().copied().collect();
        gaming.open = gaming.find(false);
        gaming.ignore(&Settings::default());
        assert!(gaming.find(false).is_none());
        let here = |id: &u32| path(*id).is_none() || gaming.ignores(*id);
        assert!(games.iter().all(here));
    }

    #[test]
    fn looking_around_on_this_pc_works() {
        let mut gaming = Gaming::default();
        gaming.find(true);
        assert!(gaming.known.read && !gaming.known.changed());
        assert!(path(std::process::id()).unwrap().ends_with(".exe"));
    }
}
