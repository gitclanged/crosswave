use crate::{
    Failure, Result,
    install::{Report, same_path},
};
use std::{
    ffi::OsString,
    fs, io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Console::*, Threading::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{GUID, HSTRING, Interface, PWSTR, w},
};

pub struct Com;
impl Com {
    pub fn init() -> windows::core::Result<Self> {
        // SAFETY: Each calling thread owns its apartment until its local guard drops.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: Balances a successful initialization on this thread.
        unsafe { CoUninitialize() }
    }
}

// Only called with owned, task-allocated shell paths.
fn take_path(raw: PWSTR) -> PathBuf {
    // SAFETY: Both shell APIs below produce a terminated string owned by the task allocator.
    unsafe {
        let path = OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        path.into()
    }
}
pub fn folder(id: &GUID) -> windows::core::Result<PathBuf> {
    // SAFETY: The GUID is borrowed only for this call.
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map(take_path) }
}

pub fn shortcut(path: &Path, app: &Path) -> io::Result<()> {
    let _com = Com::init()?;
    // SAFETY: In-process shell link on an initialized thread. Paths live through each call.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(app))?;
        link.SetWorkingDirectory(&HSTRING::from(app.parent().unwrap_or(app)))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(path), true)?;
    }
    Ok(())
}

pub fn points_to(link_path: &Path, app: &Path) -> io::Result<bool> {
    let _com = Com::init()?;
    let mut target = [0u16; 260];
    // SAFETY: Read only the stored target. Do not resolve, search for or execute the link.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?.Load(&HSTRING::from(link_path), STGM_READ)?;
        link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
    }
    let len = target.iter().position(|c| *c == 0).unwrap_or(target.len());
    // A link gives back the long form of a path that was given with short names.
    Ok(same_path(OsString::from_wide(&target[..len]).as_ref(), app))
}

/// A program that gets none of setup's own inputs and outputs. Otherwise a script that reads the output of setup would
/// wait until the wallpaper closes.
pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

/// Keeps the handles for input and output from reaching every program that setup starts.
pub fn keep_outputs() {
    for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: Only changes a flag of this process's own handles. A missing handle fails harmlessly.
        unsafe {
            if let Ok(handle) = GetStdHandle(id) {
                let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
}

/// Closes the installed app if it runs, and says whether it did.
///
/// This cannot be cancelled halfway, because the caller must know whether to start the app again.
pub fn stop(app: &Path, report: &mut Report) -> Result<bool> {
    if !app.is_file() {
        return Ok(false);
    }
    let failure =
        |detail: String| Failure::new(5, "Crosswave couldn’t close. Exit it from the taskbar and try again.", detail);
    // SAFETY: The controller owns the IPC endpoint. Query its process with only image and wait rights.
    let handle = unsafe {
        let Ok(window) = FindWindowW(w!("Crosswave.Controller.v1"), None) else { return Ok(false) };
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid)
            .map_err(|e| failure(e.to_string()))?
    };
    let result = (|| {
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        // SAFETY: The process handle stays open throughout. The length is in UTF-16 units.
        unsafe { QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len) }
            .map_err(|e| failure(e.to_string()))?;
        let image = OsString::from_wide(&path[..len as usize]);
        if fs::canonicalize(image)? != fs::canonicalize(app)? {
            return Ok(false);
        }
        let mut child = command(app).arg("--exit").spawn().map_err(|e| failure(e.to_string()))?;
        let start = Instant::now();
        loop {
            report(90, "Closing Crosswave");
            // SAFETY: Wait on the same live handle, never a possibly recycled process ID.
            if unsafe { WaitForSingleObject(handle, 40) } == WAIT_OBJECT_0 && child.try_wait()?.is_some() {
                return Ok(true);
            }
            if start.elapsed() > Duration::from_secs(10) {
                return Err(failure("Timed out waiting for --exit.".into()));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    })();
    // SAFETY: The single owned handle is no longer in use.
    unsafe {
        let _ = CloseHandle(handle);
    }
    result
}
