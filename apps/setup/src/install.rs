//! The wizard and silent mode run the same plan. A false progress reply cancels it.
use crate::{Failure, Result, cleanup, cli::Options, firmware, payload, registry, shell};
use crosswave_assets::FILE_NAME;
use crosswave_scene::import;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process,
};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, FOLDERID_LocalAppData, FOLDERID_Programs};

#[cfg(test)]
mod tests;

pub type Report<'a> = dyn FnMut(u8, &'static str) -> bool + 'a;

#[derive(Clone)]
pub struct Plan {
    pub options: Options,
    pub dir: PathBuf,
    pub prefix: String,
    pub shortcut: PathBuf,
    pub settings: PathBuf,
    pub keep: bool,
    pub startup: bool,
}

/// Windows paths ignore letter case, and the same folder can arrive in several spellings. Only Windows knows that `CROSSW~1` is
/// the short name of another, and only while it exists.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
        || fs::canonicalize(a).is_ok_and(|a| fs::canonicalize(b).is_ok_and(|b| a == b))
}

/// An existing installation is always updated or removed where it is, so that there is never a second copy.
fn place(chosen: Option<&Path>, registered: Option<PathBuf>, default: PathBuf, uninstall: bool) -> Result<PathBuf> {
    let mut dir = match (chosen, &registered) {
        (Some(dir), _) => std::path::absolute(dir)?,
        (None, Some(dir)) => dir.clone(),
        (None, None) => default,
    };
    let Some(name) = dir.file_name().map(std::ffi::OsStr::to_owned) else {
        return Err(Failure::new(2, "Choose a folder inside the drive.", dir.display()));
    };
    // The uninstaller gets its directory from its own path, without a trailing separator.
    dir.set_file_name(name);
    match registered {
        Some(old) if !uninstall && !same_path(&old, &dir) => Err(Failure::new(
            2,
            "Crosswave is already installed in another folder. Uninstall it there first.",
            old.display(),
        )),
        _ => Ok(dir),
    }
}

impl Plan {
    pub fn new(mut options: Options, exe: &Path) -> Result<Self> {
        let local = shell::folder(&FOLDERID_LocalAppData)?;
        let prefix = r"Software\Microsoft\Windows\CurrentVersion".to_owned();
        let registered = registry::location(&prefix).filter(|dir| dir.join("crosswave.exe").is_file());
        // An update keeps what the user has chosen since.
        let startup = options.startup.unwrap_or_else(|| registered.is_none() || registry::startup(&prefix));
        let dir = place(options.dir.as_deref(), registered, local.join(r"Programs\Crosswave"), options.uninstall)?;
        let settings = local.join("Crosswave");
        let known = firmware::installed(&dir).or_else(|| firmware::installed(&settings));
        let keep = !options.uninstall && options.pup.is_none() && known.is_some();
        if !options.uninstall && options.pup.is_none() {
            options.pup = import::suggest(&[exe.parent(), shell::folder(&FOLDERID_Downloads).ok().as_deref()]);
        }
        Ok(Self {
            options,
            dir,
            keep,
            startup,
            settings,
            shortcut: shell::folder(&FOLDERID_Programs)?.join("Crosswave.lnk"),
            prefix,
        })
    }

    /// The size of the wave data that is already on this PC. The portable app keeps its own with the settings.
    pub fn known(&self) -> Option<u64> {
        firmware::installed(&self.dir).or_else(|| firmware::installed(&self.settings))
    }

    pub fn app(&self) -> PathBuf {
        self.dir.join("crosswave.exe")
    }
    pub fn uninstaller(&self) -> PathBuf {
        self.dir.join("uninstall.exe")
    }

    /// Refuses a folder that holds files of another program under the names that setup uses.
    fn check_folder(&self) -> Result<()> {
        let taken = [self.app(), self.dir.join(FILE_NAME), self.uninstaller()].into_iter().find(|file| file.exists());
        let Some(file) = taken else { return Ok(()) };
        let ours = registry::location(&self.prefix).is_some_and(|dir| same_path(&dir, &self.dir))
            || firmware::installed(&self.dir).is_some()
            || env::current_exe().is_ok_and(|exe| same_path(&exe, &self.uninstaller()));
        if ours {
            return Ok(());
        }
        let message = if self.options.uninstall {
            "Crosswave is not installed in this folder."
        } else {
            "This folder holds another program’s files. Choose another folder."
        };
        Err(Failure::new(2, message, file.display()))
    }

    /// Starts Crosswave again if setup had to close it but could not finish. By now the old files are back.
    fn reopen_after_failure<T>(&self, closed: bool, result: Result<T>) -> Result<T> {
        if closed && result.is_err() {
            let _ = shell::command(&self.app()).current_dir(&self.dir).spawn();
        }
        result
    }

    pub fn run(&self, report: &mut Report) -> Result<()> {
        if self.options.uninstall {
            return self.remove(report);
        }
        let app = payload::unpack()?;
        let pack = if self.keep {
            None
        } else {
            let pup = self.options.pup.as_ref().ok_or_else(|| {
                Failure::new(
                    4,
                    "Choose your PS3 update file. In quiet mode use --pup PATH.",
                    "No PS3UPDAT.PUP selected.",
                )
            })?;
            Some(firmware::build(pup, report)?)
        };
        let setup = fs::read(env::current_exe()?)?;
        self.install(&app, pack.as_deref(), &setup, report)
    }

    fn install(&self, app: &[u8], pack: Option<&[u8]>, setup: &[u8], report: &mut Report) -> Result<()> {
        let pack_size = match pack {
            Some(data) => data.len() as u64,
            None => self.known().ok_or_else(|| {
                Failure::new(
                    4,
                    "The installed wave data is missing or damaged. Choose PS3UPDAT.PUP again.",
                    self.dir.display(),
                )
            })?,
        };
        self.check_folder()?;
        step(report, 86, "Preparing files")?;
        let mut closed = false;
        let new_dir = !self.dir.try_exists()?;
        fs::create_dir_all(&self.dir)?;
        let result = (|| {
            let mut files = vec![Change::new(self.app())?, Change::new(self.uninstaller())?];
            files[0].write(app)?;
            files[1].write(setup)?;
            if let Some(data) = pack {
                let wave = Change::new(self.dir.join(FILE_NAME))?;
                wave.write(data)?;
                files.push(wave);
                // The app prefers the data that the person once chose in it, so that has to change as well.
                let own = self.settings.join(FILE_NAME);
                if own.try_exists()? {
                    let own = Change::new(own)?;
                    own.write(data)?;
                    files.push(own);
                }
            }
            closed = shell::stop(&self.app(), report)?;
            step(report, 92, "Installing Crosswave")?;
            for file in &mut files {
                file.replace(true)?;
            }
            let mut link = Change::new(self.shortcut.clone())?;
            shell::shortcut(&link.temp(), &self.app())?;
            link.replace(true)?;
            files.push(link);
            step(report, 96, "Updating Windows settings")?;
            let changes = registry::Changes::apply(self, app.len() as u64 + setup.len() as u64 + pack_size)?;
            step(report, 99, "Finishing installation")?;
            if self.options.launch {
                shell::command(&self.app()).current_dir(&self.dir).spawn()?;
            }
            changes.commit();
            for file in files {
                file.commit();
            }
            Ok(())
        })();
        if new_dir && result.is_err() {
            let _ = fs::remove_dir(&self.dir);
        }
        self.reopen_after_failure(closed, result)
    }

    fn remove(&self, report: &mut Report) -> Result<()> {
        self.check_folder()?;
        step(report, 5, "Preparing to remove Crosswave")?;
        let closed = shell::stop(&self.app(), report)?;
        let result = self.remove_files(report);
        self.reopen_after_failure(closed, result)
    }

    fn remove_files(&self, report: &mut Report) -> Result<()> {
        let mut paths = vec![self.app(), self.dir.join(FILE_NAME)];
        if self.shortcut.try_exists()? && shell::points_to(&self.shortcut, &self.app())? {
            paths.push(self.shortcut.clone());
        }
        // What was made from the user's firmware never stays behind.
        paths.extend([FILE_NAME, "shaders.bin", "crosswave.log"].map(|name| self.settings.join(name)));
        if self.options.remove_settings {
            paths.extend(["settings.ini", "presets.ini"].map(|name| self.settings.join(name)));
        }
        paths.push(self.uninstaller());
        let running_self = self.uninstaller().is_file()
            && fs::canonicalize(self.uninstaller())? == fs::canonicalize(env::current_exe()?)?;
        let mut files = vec![];
        for path in paths {
            step(report, 91, "Removing Crosswave files")?;
            if path.try_exists()? {
                let mut file = Change::new(path)?;
                file.replace(false)?;
                files.push(file);
            }
        }
        let changes = registry::Changes::apply(self, 0)?;
        step(report, 99, "Finishing removal")?;
        if running_self
            && let Some(file) = files.last_mut()
            && file.path == self.uninstaller()
        {
            cleanup::launch(&self.dir, &file.old())?;
            file.deferred = true;
        }
        changes.commit();
        for file in files {
            file.commit();
        }
        // Both fail harmlessly when something else is left inside.
        let _ = fs::remove_dir(&self.settings);
        let _ = fs::remove_dir(&self.dir);
        Ok(())
    }
}

fn step(report: &mut Report, percent: u8, label: &'static str) -> Result<()> {
    if report(percent, label) { Ok(()) } else { Err(Failure::cancelled()) }
}

pub fn staging(path: &Path, pid: u32) -> PathBuf {
    path.with_extension(format!("{}.cw-{pid}", path.extension().unwrap_or_default().to_string_lossy()))
}

// Each staging directory is private to one filename and process, on the destination volume.
// Drop restores previous files on any error, including late shortcut or registry failures.
struct Change {
    path: PathBuf,
    stage: PathBuf,
    saved: bool,
    published: bool,
    deferred: bool,
}

impl Change {
    fn new(path: PathBuf) -> io::Result<Self> {
        let stage = staging(&path, process::id());
        fs::create_dir(&stage)?;
        Ok(Self { path, stage, saved: false, published: false, deferred: false })
    }
    fn temp(&self) -> PathBuf {
        self.stage.join(self.path.file_name().unwrap_or_default())
    }
    fn old(&self) -> PathBuf {
        self.stage.join("old")
    }
    fn write(&self, data: &[u8]) -> io::Result<()> {
        let mut f = fs::File::create_new(self.temp())?;
        f.write_all(data)?;
        f.sync_all()
    }
    fn replace(&mut self, install: bool) -> io::Result<()> {
        if self.path.try_exists()? {
            let meta = self.path.symlink_metadata()?;
            if !meta.is_file() || meta.permissions().readonly() {
                let kind = if meta.is_dir() { io::ErrorKind::IsADirectory } else { io::ErrorKind::PermissionDenied };
                return Err(io::Error::new(kind, format!("Cannot replace {}", self.path.display())));
            }
            fs::rename(&self.path, self.old())?;
            self.saved = true;
        }
        if install {
            fs::rename(self.temp(), &self.path)?;
            self.published = true;
        }
        Ok(())
    }
    fn commit(mut self) {
        self.saved = false;
        self.published = false;
        if !self.deferred {
            let _ = fs::remove_file(self.old());
        }
    }
}
impl Drop for Change {
    fn drop(&mut self) {
        if self.published {
            let _ = fs::remove_file(&self.path);
        }
        if self.saved {
            let _ = fs::rename(self.old(), &self.path);
        }
        let _ = fs::remove_file(self.temp());
        let _ = fs::remove_dir(&self.stage);
    }
}
