use crate::{Failure, Result};
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            SystemInformation::*,
            Threading::GetCurrentProcess,
        },
    },
    core::{BOOL, s, w},
};

const X64: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/X64"));
const ARM64: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ARM64"));

fn machine() -> IMAGE_FILE_MACHINE {
    type Query = unsafe extern "system" fn(HANDLE, *mut IMAGE_FILE_MACHINE, *mut IMAGE_FILE_MACHINE) -> BOOL;
    // SAFETY: Resolve the documented kernel32 signature at runtime for older Windows 10.
    // Both output values live across the call. GetNativeSystemInfo fills the processor union.
    unsafe {
        if let Ok(kernel) = GetModuleHandleW(w!("kernel32.dll"))
            && let Some(proc) = GetProcAddress(kernel, s!("IsWow64Process2"))
        {
            let query: Query = std::mem::transmute(proc);
            let mut native = IMAGE_FILE_MACHINE_UNKNOWN;
            let mut process = IMAGE_FILE_MACHINE_UNKNOWN;
            if query(GetCurrentProcess(), &mut process, &mut native).as_bool() && native != IMAGE_FILE_MACHINE_UNKNOWN {
                return native;
            }
        }
        let mut info = SYSTEM_INFO::default();
        GetNativeSystemInfo(&mut info);
        match info.Anonymous.Anonymous.wProcessorArchitecture {
            PROCESSOR_ARCHITECTURE_AMD64 => IMAGE_FILE_MACHINE_AMD64,
            PROCESSOR_ARCHITECTURE_ARM64 => IMAGE_FILE_MACHINE_ARM64,
            _ => IMAGE_FILE_MACHINE_UNKNOWN,
        }
    }
}

pub fn selected() -> Result<&'static [u8]> {
    if X64.is_empty() || ARM64.is_empty() {
        return Err(Failure::new(
            3,
            "This development build has no complete set of app files. Download the release installer.",
            "Build with both CROSSWAVE_APP_X64 and CROSSWAVE_APP_ARM64.",
        ));
    }
    match machine() {
        IMAGE_FILE_MACHINE_AMD64 => Ok(X64),
        IMAGE_FILE_MACHINE_ARM64 => Ok(ARM64),
        other => Err(Failure::new(
            3,
            "Crosswave needs 64-bit Windows on an x64 or Arm64 PC.",
            format!("Machine {:#x}", other.0),
        )),
    }
}

pub fn unpack() -> Result<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(selected()?, 64 << 20)
        .map_err(|_| Failure::new(3, "Setup is damaged. Download a fresh copy.", "Could not unpack crosswave.exe."))
}
