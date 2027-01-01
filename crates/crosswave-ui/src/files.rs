//! The system's own dialog for choosing a file, and its browser.
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
        UI::{
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

/// Lets the person choose one file. `None` means that they changed their mind.
pub fn choose_file(owner: HWND, title: &str, kind: &str, pattern: &str) -> Result<Option<PathBuf>> {
    let (title, kind, pattern) = (HSTRING::from(title), HSTRING::from(kind), HSTRING::from(pattern));
    // SAFETY: All strings outlive the modal dialog. The path is copied before its memory is released.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST)?;
        dialog.SetTitle(&title)?;
        dialog.SetFileTypes(&[
            COMDLG_FILTERSPEC { pszName: PCWSTR(kind.as_ptr()), pszSpec: PCWSTR(pattern.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
        ])?;
        match dialog.Show(Some(owner)) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            other => other?,
        }
        let raw = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(Some(path.into()))
    }
}

/// Opens a web page or a file with the program that is meant for it. Returns whether that worked.
pub fn open(target: &str) -> bool {
    // SAFETY: The terminated string lives through the call.
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL).0 as isize > 32 }
}
