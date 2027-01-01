//! A mapped uninstall.exe can be renamed, but cannot be deleted until the wizard exits.
use crate::shell;
use std::{
    env, fs,
    io::{self, Write},
    os::windows::process::CommandExt,
    path::Path,
    process,
    time::Duration,
};
use windows::Win32::{
    Foundation::CloseHandle,
    Storage::FileSystem::MoveFileW,
    System::{SystemInformation::GetSystemDirectoryW, Threading::*},
};
use windows::core::HSTRING;

fn helper_name(pid: u32) -> String {
    format!("crosswave-cleanup-{pid}.exe")
}

pub fn launch(dir: &Path, source: &Path) -> io::Result<()> {
    let temp = env::temp_dir();
    let pid = process::id();
    let exe = temp.join(helper_name(pid));
    let stage = exe.with_extension("tmp");
    let mut file = fs::File::create_new(&stage)?;
    let result = (|| {
        file.write_all(&fs::read(source)?)?;
        file.sync_all()?;
        drop(file);
        // SAFETY: Terminated paths on the same volume. MoveFile refuses to overwrite a stale helper.
        unsafe {
            MoveFileW(&HSTRING::from(stage.as_path()), &HSTRING::from(exe.as_path()))?;
        }
        if let Err(e) =
            shell::command(&exe).current_dir(&temp).arg("--finish-removal").arg(pid.to_string()).arg(dir).spawn()
        {
            let _ = fs::remove_file(&exe);
            return Err(e);
        }
        Ok(())
    })();
    let _ = fs::remove_file(stage);
    result
}

pub fn finish(pid: u32, dir: &Path) -> io::Result<()> {
    let exe = env::current_exe()?;
    let name = helper_name(pid);
    if exe != env::temp_dir().join(&name) {
        return Err(io::Error::other("Invalid cleanup location"));
    }
    // SAFETY: Only wait on the parent, which might already have exited.
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(handle, INFINITE);
            let _ = CloseHandle(handle);
        }
    }
    let stage = super::install::staging(&dir.join("uninstall.exe"), pid);
    let old = stage.join("old");
    for _ in 0..50 {
        if fs::remove_file(&old).is_ok() || !old.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let _ = fs::remove_dir(stage);
    let _ = fs::remove_dir(dir);

    // Use only a generated ASCII basename in the fixed command. No path or CLI text enters the shell.
    let mut system = [0u16; 512];
    // SAFETY: The API receives the full writable buffer and its length.
    let len = unsafe { GetSystemDirectoryW(Some(&mut system)) } as usize;
    if len == 0 || len >= system.len() {
        return Err(io::Error::last_os_error());
    }
    let cmd = std::path::PathBuf::from(String::from_utf16_lossy(&system[..len])).join("cmd.exe");
    shell::command(&cmd)
        .current_dir(env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW.0)
        .raw_arg(format!("/d /q /c for /L %i in (1,1,1000) do @if exist {name} (del {name} 2>nul) else exit"))
        .spawn()?;
    Ok(())
}
