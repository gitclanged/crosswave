//! Whether Crosswave starts when the person signs in.
use crate::Result;
use std::os::windows::ffi::OsStrExt;
use windows::{
    Win32::{Foundation::ERROR_SUCCESS, System::Registry::*},
    core::{PCWSTR, w},
};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("Crosswave");

pub fn enabled() -> bool {
    let mut len = 0;
    // SAFETY: Size-only HKCU query with constant names.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, Some(&mut len)) == ERROR_SUCCESS }
}

pub fn set(enabled: bool) -> Result<()> {
    if enabled {
        let path = std::env::current_exe()?;
        let text: Vec<u16> = [34].into_iter().chain(path.as_os_str().encode_wide()).chain([34, 0]).collect();
        // SAFETY: Byte count includes both quotes and UTF-16 terminator.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ.0,
                Some(text.as_ptr().cast()),
                (text.len() * 2) as u32,
            )
            .ok()?;
        }
    } else {
        // SAFETY: Remove only our named value from the user's Run key.
        unsafe {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME).ok()?;
        }
    }
    Ok(())
}
