//! The folder that an export writes. It never touches one that somebody else has made.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
            FILE_SHARE_WRITE,
        },
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
    core::HSTRING,
};

const NAME: &str = "crosswave-export";
const MOST: u32 = 99;
const MARK: &str = r#"<meta name="generator" content="Crosswave export">"#;
const DOCUMENT: &str = "index.html";

struct Lock(HANDLE);

impl Lock {
    fn take(root: &Path) -> io::Result<Self> {
        // The engine exists even before the first export. Both 32- and 64-bit programs need the same short name.
        let key = fs::canonicalize(root)?
            .to_string_lossy()
            .to_lowercase()
            .bytes()
            .fold(0xcbf29ce484222325u64, |hash, b| (hash ^ u64::from(b)).wrapping_mul(0x100000001b3));
        let name = HSTRING::from(format!(r"Global\Crosswave.Export.{key:016x}"));
        // SAFETY: The name is terminated. On success this thread owns the mutex until Drop.
        unsafe {
            let handle = CreateMutexW(None, false, &name)?;
            let error = match WaitForSingleObject(handle, 150) {
                WAIT_OBJECT_0 | WAIT_ABANDONED => return Ok(Self(handle)),
                WAIT_TIMEOUT => io::ErrorKind::WouldBlock.into(),
                _ => io::Error::last_os_error(),
            };
            let _ = CloseHandle(handle);
            Err(error)
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: Created and acquired on this thread. The handle cannot be sent to another.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

fn missing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

fn linked(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

// Check the opened object itself. Without delete sharing it cannot be replaced by a junction under our feet.
fn hold(folder: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(folder)?;
    let meta = file.metadata()?;
    if !meta.is_dir() || linked(&meta) {
        return Err(io::Error::new(io::ErrorKind::NotADirectory, folder.display().to_string()));
    }
    Ok(file)
}

fn open(path: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(path);
    let Some(file) = missing(file)? else { return Ok(None) };
    let meta = file.metadata()?;
    if !meta.is_file() || linked(&meta) {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(Some(file))
}

fn read(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let Some(file) = open(path)? else { return Ok(None) };
    let mut bytes = Vec::new();
    if file.take(limit + 1).read_to_end(&mut bytes)? as u64 > limit {
        return Err(io::Error::other("The file is too large."));
    }
    Ok(Some(bytes))
}

#[derive(Debug, PartialEq)]
enum Owner {
    Ours,
    Workshop,
    Other,
}

fn owner(folder: &Path) -> io::Result<Owner> {
    let path = folder.join("project.json");
    let problem = |e: io::Error| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display()));
    if let Some(bytes) = read(&path, 4 << 20).map_err(problem)? {
        // A damaged letter in the description cannot hide an ASCII key. A different encoding could.
        if bytes.contains(&0) {
            return Err(problem(io::Error::other("The file contains a null character.")));
        }
        if workshop(&String::from_utf8_lossy(&bytes)) {
            return Ok(Owner::Workshop);
        }
    }
    let Some(page) = open(&folder.join(DOCUMENT))? else { return Ok(Owner::Other) };
    let mut head = Vec::new();
    page.take(4096).read_to_end(&mut head)?;
    if !String::from_utf8_lossy(&head).contains(MARK) {
        return Ok(Owner::Other);
    }
    Ok(Owner::Ours)
}

// A preset can itself be called "workshopid". Only keys identify a Workshop item.
fn workshop(json: &str) -> bool {
    // Check each possible start independently in case an earlier quote was damaged.
    json.match_indices('"').any(|(at, _)| {
        let Some((key, tail)) = json[at + 1..].split_once('"') else { return false };
        tail.trim_start().starts_with(':') && (key_is(key, "workshopid") || key_is(key, "workshopurl"))
    })
}

// JSON permits Unicode escapes even for ASCII letters.
fn key_is(mut key: &str, name: &str) -> bool {
    for expected in name.chars() {
        let letter = if let Some(escaped) = key.strip_prefix("\\u") {
            let Some((digits, tail)) = escaped.split_at_checked(4) else { return false };
            key = tail;
            u8::from_str_radix(digits, 16).ok().map(char::from)
        } else {
            let mut chars = key.chars();
            let letter = chars.next();
            key = chars.as_str();
            letter
        };
        if !letter.is_some_and(|letter| letter.eq_ignore_ascii_case(&expected)) {
            return false;
        }
    }
    key.is_empty()
}

/// Everything needed to keep a lookup valid through the last change.
pub struct Projects {
    path: PathBuf,
    held: Vec<File>,
    _lock: Lock,
}

#[derive(Clone, Default, Debug)]
pub struct Existing {
    pub wallpaper: Option<PathBuf>,
    /// A Workshop project that we must leave alone.
    pub workshop: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Cleanup {
    Skip,
    BestEffort,
    Required,
}

impl Cleanup {
    fn stages(self, folder: &Path, siblings: bool) -> io::Result<()> {
        if self != Self::Skip {
            let result = clean_stages(folder, siblings);
            if self == Self::Required {
                return result;
            }
        }
        Ok(())
    }
}

impl Projects {
    pub fn open(engine: &Path, create: bool) -> io::Result<Self> {
        let mut projects = Self { path: engine.to_owned(), held: Vec::new(), _lock: Lock::take(engine)? };
        for part in ["projects", "myprojects"] {
            projects.path.push(part);
            if create {
                create_folder(&projects.path)?;
            }
            let Some(file) = missing(hold(&projects.path))? else {
                if create {
                    return Err(io::ErrorKind::NotFound.into());
                }
                break;
            };
            projects.held.push(file);
        }
        Ok(projects)
    }

    fn names(&self) -> impl Iterator<Item = PathBuf> {
        (1..=MOST).map(|n| self.path.join(if n == 1 { NAME.to_owned() } else { format!("{NAME}-{n}") }))
    }

    pub fn existing(&self) -> io::Result<Existing> {
        self.scan(Cleanup::Skip)
    }

    pub fn scan(&self, clean: Cleanup) -> io::Result<Existing> {
        let mut found = Existing::default();
        if self.held.len() == 2 {
            clean.stages(&self.path, true)?;
            for folder in self.names() {
                let Some(meta) = missing(folder.symlink_metadata())? else { continue };
                if !meta.is_dir() || linked(&meta) {
                    continue;
                }
                let held = hold(&folder)?;
                match owner(&folder)? {
                    Owner::Ours => {
                        found.wallpaper = Some(folder);
                        break;
                    }
                    Owner::Workshop => {
                        found.workshop.get_or_insert(folder);
                    }
                    Owner::Other if clean != Cleanup::Skip && abandoned(&folder)? => {
                        clean.stages(&folder, false)?;
                        drop(held);
                        let _ = fs::remove_dir(folder);
                    }
                    Owner::Other => {}
                }
            }
        }
        Ok(found)
    }

    pub fn prepare(&self) -> io::Result<(PathBuf, bool)> {
        if let Some(folder) = self.scan(Cleanup::BestEffort)?.wallpaper {
            return Ok((folder, false));
        }
        for folder in self.names() {
            if missing(folder.symlink_metadata())?.is_none() {
                return Ok((folder, true));
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    pub fn data(&self) -> io::Result<Option<(Vec<String>, String)>> {
        let Some(folder) = self.existing()?.wallpaper else { return Ok(None) };
        let _held = hold(&folder)?;
        let Some(bytes) = read(&folder.join("data.js"), super::LARGEST)? else { return Ok(None) };
        Ok(Some((super::places(&folder)?, String::from_utf8(bytes).map_err(io::Error::other)?)))
    }
}

fn create_folder(folder: &Path) -> io::Result<bool> {
    match fs::create_dir(folder) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// The build command has one fixed destination. A nonempty folder needs the same proof of ownership.
pub fn dist(root: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<PathBuf> {
    let _lock = Lock::take(root)?;
    let dist = root.join("dist");
    create_folder(&dist)?;
    let _held = hold(&dist)?;
    let folder = dist.join("wallpaper-engine");
    create_folder(&folder)?;
    write(&folder)?;
    Ok(folder)
}

fn check(folder: &Path) -> io::Result<File> {
    let held = hold(folder)?;
    match owner(folder)? {
        Owner::Ours => {
            // A reader can keep an old backup open. It must not block the next attempt by this process.
            let _ = clean_stages(folder, false);
        }
        Owner::Workshop => return Err(io::ErrorKind::AlreadyExists.into()),
        Owner::Other => {
            if abandoned(folder)? {
                clean_stages(folder, false)?;
            }
            if fs::read_dir(folder)?.next().transpose()?.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "This folder already contains another project.",
                ));
            }
        }
    }
    Ok(held)
}

pub fn write(folder: &Path, new: bool, files: &[(&str, &[u8])]) -> io::Result<()> {
    let _held = (!new).then(|| check(folder)).transpose()?;
    // Publish a first export as a whole. Otherwise a crash could leave an empty project that we cannot claim.
    let parent = if new { folder.parent().ok_or(io::ErrorKind::InvalidInput)? } else { folder };
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let stage = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let stage = parent.join(format!(".crosswave-{}-{n}.tmp", std::process::id()));
        if create_folder(&stage)? {
            break stage;
        }
    };
    let result = replace(folder, &stage, files, new);
    if !new || result.is_err() {
        let _ = fs::remove_dir(stage);
    }
    result
}

fn stage(entry: &fs::DirEntry) -> io::Result<bool> {
    let name = entry.file_name();
    let Some(id) = name.to_str().and_then(|s| s.strip_prefix(".crosswave-")?.strip_suffix(".tmp")) else {
        return Ok(false);
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(id) && !id.split_once('-').is_some_and(|(pid, n)| digits(pid) && digits(n)) {
        return Ok(false);
    }
    let meta = entry.metadata()?;
    Ok(meta.is_dir() && !linked(&meta))
}

// Only an interrupted first export can leave just the staging folder. An empty folder is not proof.
fn abandoned(folder: &Path) -> io::Result<bool> {
    let mut any = false;
    for entry in fs::read_dir(folder)? {
        if !stage(&entry?)? {
            return Ok(false);
        }
        any = true;
    }
    Ok(any)
}

fn clean_stages(folder: &Path, siblings: bool) -> io::Result<()> {
    let mut result = Ok(());
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if !stage(&entry)? {
            continue;
        }
        result = result.and(clean_stage(&entry.path(), siblings));
    }
    result
}

fn page_last() -> impl Iterator<Item = &'static str> {
    super::FILES.into_iter().filter(|name| *name != DOCUMENT).chain([DOCUMENT])
}

fn clean_stage(path: &Path, sibling: bool) -> io::Result<()> {
    let held = hold(path)?;
    // First exports share a parent with other people's projects. The page is always written first.
    let owner = owner(path)?;
    if owner == Owner::Ours || !sibling && owner == Owner::Other {
        for name in page_last() {
            let file = path.join(name);
            for file in [file.with_added_extension("old"), file] {
                if let Some(meta) = missing(file.symlink_metadata())?
                    && meta.is_file()
                    && !linked(&meta)
                {
                    missing(fs::remove_file(file))?;
                }
            }
        }
    }
    drop(held);
    let _ = fs::remove_dir(path);
    Ok(())
}

fn backup(path: &Path, old: &Path) -> io::Result<()> {
    if !path.ends_with(DOCUMENT) {
        return fs::rename(path, old);
    }
    // Keep the ownership mark in place even if the process ends before the next rename.
    let mut page = open(path)?.ok_or(io::ErrorKind::NotFound)?;
    let mut copy = File::create_new(old)?;
    if let Err(error) = io::copy(&mut page, &mut copy) {
        drop(copy);
        let _ = fs::remove_file(old);
        return Err(error);
    }
    Ok(())
}

fn replace(folder: &Path, stage: &Path, files: &[(&str, &[u8])], new: bool) -> io::Result<()> {
    let held = hold(stage)?;
    struct Change {
        path: PathBuf,
        temp: PathBuf,
        old: Option<PathBuf>,
        published: bool,
    }
    let mut changes = Vec::with_capacity(files.len());
    let result = (|| {
        for (name, data) in files {
            let temp = stage.join(name);
            let mut file = File::create_new(&temp)?;
            changes.push(Change { path: folder.join(name), temp, old: None, published: false });
            file.write_all(data)?;
            file.sync_all()?;
        }
        if new {
            return Ok(());
        }
        for change in &mut changes {
            if let Some(meta) = missing(change.path.symlink_metadata())? {
                if !meta.is_file() || linked(&meta) || meta.permissions().readonly() {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                let old = change.temp.with_added_extension("old");
                backup(&change.path, &old)?;
                change.old = Some(old);
            }
            fs::rename(&change.temp, &change.path).map_err(|e| match e.kind() {
                // Only the page is still in its place. Windows calls it denied access if another program has it open.
                io::ErrorKind::PermissionDenied if change.old.is_some() => {
                    io::Error::new(io::ErrorKind::ResourceBusy, e)
                }
                _ => e,
            })?;
            change.published = true;
        }
        Ok(())
    })();
    if new && result.is_ok() {
        drop(held);
        return fs::rename(stage, folder).inspect_err(|_| {
            let _ = clean_stage(stage, true);
        });
    }
    // Attempt every restore even if one fails. Any backup we cannot put back stays in the staging folder.
    let mut rollback = Ok(());
    for change in changes {
        if !change.published {
            let _ = fs::remove_file(change.temp);
        }
        if let Some(old) = change.old {
            if result.is_ok() || !change.published && change.path.ends_with(DOCUMENT) {
                let _ = fs::remove_file(old);
            } else {
                rollback = rollback.and(fs::rename(old, change.path));
            }
        } else if result.is_err() && change.published {
            rollback = rollback.and(fs::remove_file(change.path));
        }
    }
    rollback.and(result)
}

/// The page goes last, so that after a failure the folder still counts as ours.
pub fn remove(folder: &Path) -> io::Result<()> {
    let held = hold(folder)?;
    if owner(folder)? != Owner::Ours {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    clean_stages(folder, false)?;
    for name in page_last() {
        missing(fs::remove_file(folder.join(name)))?;
    }
    drop(held);
    let _ = fs::remove_dir(folder);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::steam::tests::Folder;
    use std::process::{Command, Stdio};
    use windows::Win32::Foundation::ERROR_PRIVILEGE_NOT_HELD;

    const PAGE: (&str, &[u8]) = (DOCUMENT, MARK.as_bytes());

    fn write(folder: &Path, files: &[(&str, &[u8])]) -> io::Result<()> {
        super::write(folder, !folder.exists(), files)
    }

    /// Junctions need no special rights, unlike symbolic links.
    pub(crate) fn junction(link: &Path, target: &Path) {
        let made = Command::new("cmd").args(["/c", "mklink", "/j"]).args([link, target]).stdout(Stdio::null()).status();
        assert!(made.unwrap().success());
    }

    #[test]
    fn folders_of_others_are_left_alone() {
        let folder = Folder::new("others");
        let engine = folder.engine("Library");
        let locked = Projects::open(&engine, true).unwrap();
        let projects = locked.path.clone();
        // A wallpaper of the user's own with our name, and an empty folder.
        fs::create_dir_all(projects.join(NAME)).unwrap();
        fs::write(projects.join(NAME).join(DOCUMENT), "<html>mine").unwrap();
        fs::create_dir(projects.join(format!("{NAME}-2"))).unwrap();
        fs::create_dir(projects.join("crosswave")).unwrap();
        let (third, new) = locked.prepare().unwrap();
        assert_eq!((&third, new), (&projects.join(format!("{NAME}-3")), true));
        write(&third, &[PAGE, ("data.js", b"1")]).unwrap();
        // From now on, this is the one.
        assert_eq!(locked.prepare().unwrap(), (third.clone(), false));
        write(&third, &[("data.js", b"22")]).unwrap();
        assert_eq!(fs::read(third.join("data.js")).unwrap(), b"22");
        assert_eq!(fs::read_dir(&third).unwrap().count(), 2);

        // Files of the user keep the folder.
        fs::write(third.join("notes.txt"), "").unwrap();
        remove(&third).unwrap();
        assert_eq!(fs::read_dir(&third).unwrap().count(), 1);
        assert!(locked.existing().unwrap().wallpaper.is_none() && remove(&third).is_err());
        assert!(remove(&projects.join(NAME)).is_err());
        assert_eq!(fs::read(projects.join(NAME).join(DOCUMENT)).unwrap(), b"<html>mine");
    }

    #[test]
    fn links_are_never_followed() {
        let folder = Folder::new("links");
        let engine = folder.engine("Library");
        let locked = Projects::open(&engine, true).unwrap();
        let (projects, outside) = (locked.path.clone(), folder.0.join("outside"));
        for path in [&projects, &outside] {
            fs::create_dir_all(path).unwrap();
        }
        write(&outside, &[PAGE, ("data.js", b"theirs")]).unwrap();
        // It looks like an export, but it is somewhere else.
        let link = projects.join(NAME);
        junction(&link, &outside);
        assert!(locked.existing().unwrap().wallpaper.is_none());
        assert!(write(&link, &[("data.js", b"ours")]).is_err());
        assert!(remove(&link).is_err());
        let (own, _) = locked.prepare().unwrap();
        assert_ne!(own, link);
        // Nor does a folder inside that leads out take a file's place.
        write(&own, &[PAGE]).unwrap();
        junction(&own.join("data.js"), &outside);
        assert!(locked.data().is_err());
        assert!(write(&own, &[PAGE, ("data.js", b"ours")]).is_err());
        assert_eq!(fs::read(outside.join("data.js")).unwrap(), b"theirs");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 2);
        assert!(!fs::read_dir(&own).unwrap().any(|file| file.unwrap().file_name().to_string_lossy().ends_with("tmp")));

        let data = own.join("data.js");
        fs::remove_dir(&data).unwrap();
        match std::os::windows::fs::symlink_file(outside.join("data.js"), &data) {
            Ok(()) => assert!(locked.data().is_err()),
            Err(e) if e.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD.0 as i32) => {
                eprintln!("skipped file link: {e}");
            }
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn a_failure_changes_nothing() {
        let folder = Folder::new("failure");
        write(&folder.0, &[PAGE, ("data.js", b"old")]).unwrap();
        // The name of the second file cannot exist.
        assert!(write(&folder.0, &[("data.js", b"new"), ("a<b.js", b"new")]).is_err());
        assert_eq!(fs::read(folder.0.join("data.js")).unwrap(), b"old");
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 2);
    }

    #[test]
    fn a_blocked_last_destination_rolls_back_every_file() {
        let folder = Folder::new("rollback");
        let files =
            super::super::FILES.map(|name| (name, if name == DOCUMENT { MARK.as_bytes() } else { name.as_bytes() }));
        write(&folder.0, &files).unwrap();
        let last = folder.0.join(files.last().unwrap().0);
        let _blocked = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(last).unwrap();
        assert!(write(&folder.0, &files.map(|(name, _)| (name, b"replacement".as_slice()))).is_err());
        for (name, old) in files {
            assert_eq!(fs::read(folder.0.join(name)).unwrap(), old, "{name}");
        }
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), files.len());
    }

    #[test]
    fn only_workshop_keys_identify_a_workshop_project() {
        assert!(workshop(r#"{ "workshop\u0069d" : 0 }"#));
        assert!(!workshop(r#"{ "\u0061": "workshopid", "name": "\"workshopurl\": this is text" }"#));
        assert!(!workshop(r#"{ "workshopid_extra" : 0 }"#));
    }

    #[test]
    fn the_page_still_identifies_the_wallpaper_between_backup_and_publish() {
        let folder = Folder::new("interrupted");
        let engine = folder.engine("Library");
        let locked = Projects::open(&engine, true).unwrap();
        let (own, _) = locked.prepare().unwrap();
        write(&own, &[PAGE]).unwrap();
        let stage = own.join(".crosswave-42.tmp");
        fs::create_dir(&stage).unwrap();
        let old = stage.join("index.html.old");
        backup(&own.join(DOCUMENT), &old).unwrap();
        assert_eq!(fs::read(old).unwrap(), PAGE.1);
        assert_eq!(locked.existing().unwrap().wallpaper.as_ref(), Some(&own));
    }

    #[test]
    fn a_blocked_page_leaves_no_backup_or_partial_update() {
        let folder = Folder::new("busy-page");
        write(&folder.0, &[PAGE]).unwrap();
        let page = folder.0.join(DOCUMENT);
        let _reader = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(&page).unwrap();
        let error = write(&folder.0, &[("data.js", b"new"), (DOCUMENT, b"new")]).unwrap_err();
        // Its permissions are fine. The message must ask to close Wallpaper Engine.
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
        assert_eq!(fs::read(page).unwrap(), PAGE.1);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn a_stale_stage_cannot_block_an_update() {
        let folder = Folder::new("stale");
        write(&folder.0, &[PAGE]).unwrap();
        let stage = folder.0.join(format!(".crosswave-{}.tmp", std::process::id()));
        fs::create_dir(&stage).unwrap();
        let data = stage.join("data.js");
        fs::write(&data, b"old").unwrap();
        let blocked = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(&data).unwrap();
        for _ in 0..2 {
            write(&folder.0, &[PAGE, ("data.js", b"new")]).unwrap();
        }
        drop(blocked);
        write(&folder.0, &[PAGE]).unwrap();
        assert!(!stage.exists());
    }

    #[test]
    fn removal_cleans_only_our_files_in_real_stages() {
        let folder = Folder::new("clean");
        let own = folder.0.join("own");
        fs::create_dir(&own).unwrap();
        write(&own, &[PAGE]).unwrap();
        let stage = own.join(".crosswave-23-2.tmp");
        let other = own.join(".crosswave-23-note.tmp");
        for dir in [&stage, &other] {
            fs::create_dir(dir).unwrap();
            for name in ["data.js", "data.js.old", "notes"] {
                fs::write(dir.join(name), "keep").unwrap();
            }
        }
        let link = own.join(".crosswave-11.tmp");
        junction(&link, &other);
        remove(&own).unwrap();
        assert_eq!(fs::read_dir(&stage).unwrap().count(), 1);
        assert!(stage.join("notes").is_file() && link.is_dir());
        assert_eq!(fs::read_dir(other).unwrap().count(), 3);
    }

    #[test]
    fn an_interrupted_first_export_keeps_its_name() {
        let folder = Folder::new("first");
        let engine = folder.engine("Library");
        let locked = Projects::open(&engine, true).unwrap();
        let (own, _) = locked.prepare().unwrap();
        assert!(!own.exists());
        let stage = own.join(".crosswave-123.tmp");
        fs::create_dir_all(&stage).unwrap();
        fs::write(stage.join("data.js"), "old").unwrap();
        assert_eq!(locked.prepare().unwrap().0, own);
        write(&own, &[PAGE]).unwrap();
        assert!(!stage.exists());
    }

    #[test]
    fn cleanup_leaves_workshop_projects_and_other_pages_alone() {
        let folder = Folder::new("protected");
        let engine = folder.engine("Library");
        let own = Projects::open(&engine, true).unwrap().prepare().unwrap().0;
        let stage = own.join(".crosswave-42.tmp");
        fs::create_dir_all(&stage).unwrap();
        let data = stage.join("data.js");
        fs::write(&data, "other").unwrap();
        for (page, project) in [(MARK, r#"{"workshopid":1}"#), ("mine", "{}")] {
            fs::write(own.join(DOCUMENT), page).unwrap();
            fs::write(own.join("project.json"), project).unwrap();
            assert!(crate::remove(&engine, Some(&own)).is_err());
            assert!(write(&own, &[PAGE]).is_err());
            assert_eq!(fs::read_to_string(&data).unwrap(), "other");
        }
    }

    #[test]
    fn first_export_stages_next_to_other_projects_need_the_mark() {
        let folder = Folder::new("sibling");
        let engine = folder.engine("Library");
        let locked = Projects::open(&engine, true).unwrap();
        let own = locked.path.join(".crosswave-100-1.tmp");
        let foreign = locked.path.join(".crosswave-101-2.tmp");
        let workshop = locked.path.join(".crosswave-102-3.tmp");
        for (stage, page, project) in
            [(&own, MARK, "{}"), (&foreign, "mine", "{}"), (&workshop, MARK, r#"{"workshopid":1}"#)]
        {
            fs::create_dir(stage).unwrap();
            fs::write(stage.join(DOCUMENT), page).unwrap();
            fs::write(stage.join("project.json"), project).unwrap();
            fs::write(stage.join("data.js"), "wave").unwrap();
        }
        drop(locked);
        crate::remove(&engine, None).unwrap();
        assert!(!own.exists());
        for stage in [foreign, workshop] {
            assert_eq!(fs::read_to_string(stage.join("data.js")).unwrap(), "wave");
        }
    }

    #[test]
    fn an_open_empty_directory_does_not_undo_removal() {
        let folder = Folder::new("in-use");
        write(&folder.0, &[PAGE, ("data.js", b"old")]).unwrap();
        let _held = hold(&folder.0).unwrap();
        remove(&folder.0).unwrap();
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }

    #[test]
    fn a_bad_byte_in_project_text_does_not_hide_ownership_or_workshop_keys() {
        let folder = Folder::new("bad-byte");
        let project = folder.0.join("project.json");
        let damaged = b"{\"title\":\"Cross\xffave\"}";
        write(&folder.0, &[PAGE, ("project.json", damaged)]).unwrap();
        write(&folder.0, &[PAGE]).unwrap();
        for item in [
            b"{\"title\":\"X\xff\", \"workshop\\u0069d\":42}".as_slice(),
            b"{\"title\":\"X\xff, \"workshopid\":42}",
            b"{\"WorkshopURL\":\"\xff\"}",
            b"\xff\xfe{\0\"\0w\0o\0r\0k\0s\0h\0o\0p\0i\0d\0\"\0:\0 1\0}\0",
        ] {
            fs::write(&project, item).unwrap();
            assert!(write(&folder.0, &[PAGE]).is_err() && remove(&folder.0).is_err());
            assert_eq!(fs::read(&project).unwrap(), item);
        }
        fs::write(&project, damaged).unwrap();
        remove(&folder.0).unwrap();
        assert!(!folder.0.exists());
    }

    #[test]
    fn neither_parent_may_redirect_a_change() {
        let folder = Folder::new("parents");
        let outside = folder.0.join("outside");
        for (i, part) in ["projects", r"projects\myprojects"].into_iter().enumerate() {
            let engine = folder.0.join(i.to_string());
            let link = engine.join(part);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            let target = outside.join(part);
            fs::create_dir_all(&target).unwrap();
            let own = outside.join(r"projects\myprojects").join(NAME);
            fs::create_dir_all(&own).unwrap();
            write(&own, &[PAGE, ("data.js", b"keep")]).unwrap();
            junction(&link, &target);
            assert!(Projects::open(&engine, true).is_err());
            assert!(crate::existing(&engine).is_err());
            assert!(crate::pack(&engine).is_err());
            assert!(crate::remove(&engine, Some(&engine.join(r"projects\myprojects").join(NAME))).is_err());
            assert_eq!(fs::read(own.join("data.js")).unwrap(), b"keep");
        }
    }

    #[test]
    fn an_unreadable_project_is_an_error() {
        let folder = Folder::new("unreadable");
        let engine = folder.engine("Library");
        let own = Projects::open(&engine, true).unwrap().prepare().unwrap().0;
        write(&own, &[PAGE, ("project.json", b"{}")]).unwrap();
        for name in [DOCUMENT, "project.json"] {
            let _blocked = OpenOptions::new().read(true).share_mode(0).open(own.join(name)).unwrap();
            let problem = crate::existing(&engine).unwrap_err();
            if name == "project.json" {
                assert!(problem.message.contains(name) && problem.details.contains(name), "{problem:?}");
            }
            assert!(Projects::open(&engine, true).unwrap().prepare().is_err());
            assert!(crate::remove(&engine, Some(&own)).is_err());
        }
    }

    #[test]
    fn two_processes_cannot_choose_the_same_project() {
        const CHILD: &str = "CROSSWAVE_TEST_LOCK_ROOT";
        if let Some(root) = std::env::var_os(CHILD) {
            let error = crate::existing(Path::new(&root)).unwrap_err();
            assert!(error.message.contains("Another copy"));
            return;
        }
        let folder = Folder::new("locked");
        let engine = folder.engine("Library");
        let locked = Projects::open(&engine, true).unwrap();
        let other = folder.engine("Other");
        assert!(crate::existing(&other).is_ok());
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "folder::tests::two_processes_cannot_choose_the_same_project"])
            .env(CHILD, &engine)
            .status()
            .unwrap();
        assert!(result.success());
        let own = locked.prepare().unwrap().0;
        write(&own, &[PAGE]).unwrap();
        drop(locked);
        assert_eq!(Projects::open(&engine, true).unwrap().prepare().unwrap(), (own, false));
    }
}
