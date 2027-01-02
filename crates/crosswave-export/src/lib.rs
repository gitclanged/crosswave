//! Puts the wave into Wallpaper Engine, as a wallpaper that only works in the folder where it was made.
//!
//! The app, the setup program for people without it and `cargo xtask` all use this. See
//! `docs/adr/0012-personal-copies-for-wallpaper-engine.md` for what it does against uploads, and how little that is.
#![cfg(windows)]

mod folder;
mod icon;
mod page;
mod preview;
mod project;
mod steam;

pub use folder::Existing;
pub use page::Page;
pub use steam::{engine_at, engines};

use crosswave_assets::{Assets, lock};
use crosswave_core::{
    displays,
    presets::{MAX_BYTES, Presets},
    settings::Settings,
};
use std::{
    fmt::Display,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::HSTRING,
};

/// What people have to know before they start.
pub const NOTE: &str = "Wallpaper Engine gives wallpapers less detailed sound, so the wave follows music a little less \
                        closely than in the Crosswave app. One picture across displays isn’t available.";
pub const PERSONAL: &str =
    "The wallpaper only works in its original folder. It contains data from your PS3 update file. Do not upload it.";
/// What to do after an export when [`can_show`] says no.
pub const FIND: &str = "Open Wallpaper Engine and choose Crosswave under Installed.";

/// What comes before the locked pack in `data.js`.
const PACK: &str = ", pack: '";
/// In bytes. An ordinary `data.js` has about one megabyte.
const LARGEST: u64 = 64 << 20;

const FILES: [&str; 5] = ["index.html", "crosswave.js", "data.js", "preview.png", "project.json"];

/// Why it did not work, in words for the person who tried.
#[derive(Debug)]
pub struct Problem {
    pub message: &'static str,
    pub details: String,
}

impl Problem {
    fn new(message: &'static str, details: impl ToString) -> Self {
        Self { message, details: details.to_string() }
    }

    fn io(folder: &Path, error: &io::Error) -> Self {
        let message = match error.kind() {
            io::ErrorKind::WouldBlock => "Another copy of Crosswave is using this folder. Wait a moment and try again.",
            io::ErrorKind::InvalidData => {
                "Crosswave couldn’t check project.json for a Steam Workshop ID or link. Check the file and try again."
            }
            io::ErrorKind::NotADirectory => "A link or file is in the way. Choose a regular Wallpaper Engine folder.",
            io::ErrorKind::PermissionDenied => {
                "Windows denied access to Wallpaper Engine’s folder. Check its permissions or choose another one."
            }
            io::ErrorKind::StorageFull => "The drive of Wallpaper Engine is full. Free some space and try again.",
            _ => "Wallpaper Engine’s folder couldn’t be changed. Close Wallpaper Engine and try again.",
        };
        Self::new(message, format!("{}: {error}", folder.display()))
    }

    pub fn workshop(folder: &Path) -> Self {
        Self::new("This wallpaper has a Steam Workshop ID or link. Crosswave left it in place.", folder.display())
    }

    /// The pack cannot be read.
    pub fn pack(error: &dyn Display) -> Self {
        Self::new(
            "The wave data is missing or damaged. Choose your PS3 update file again, then try again.",
            error.to_string(),
        )
    }

    /// There is no result of [`engines`].
    pub fn missing() -> Self {
        Self::new("Wallpaper Engine wasn’t found on this PC. Install it with Steam, or choose its folder.", "")
    }

    /// There is no result of [`engine_at`].
    pub fn elsewhere(chosen: &Path) -> Self {
        let message =
            "Wallpaper Engine isn’t in this folder. Choose the folder “wallpaper_engine” in your Steam library.";
        Self::new(message, chosen.display())
    }
}

/// The rest of a quoted string after its opening quote. Both JSON and Steam's list use backslash escapes.
fn quoted(text: &str) -> Option<(&str, &str)> {
    let mut chars = text.chars();
    loop {
        match chars.next()? {
            '\\' => {
                chars.next()?;
            }
            '"' => {
                let tail = chars.as_str();
                return Some((&text[..text.len() - tail.len() - 1], tail));
            }
            _ => {}
        }
    }
}

fn projects(engine: &Path) -> PathBuf {
    engine.join("projects").join("myprojects")
}

/// Neither program should silently substitute defaults for a file that Windows cannot read.
pub fn read_settings(path: &Path) -> Result<Settings, Problem> {
    let message = "Crosswave couldn’t read settings.ini. Check the file and try again.";
    match fs::read_to_string(path) {
        Ok(text) if text.contains('\0') => Err(Problem::new(message, path.display())),
        Ok(text) => Ok(displays::from_text(&text).0),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(Problem::new(message, format!("{}: {e}", path.display()))),
    }
}

pub fn read_presets(path: &Path) -> Result<(Presets, Vec<String>), Problem> {
    let problem = |e| {
        Problem::new(
            "Crosswave couldn’t read presets.ini. Check the file and try again.",
            format!("{}: {e}", path.display()),
        )
    };
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(problem(e)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(problem)?;
    if bytes.len() > MAX_BYTES {
        return Err(Problem::new(crosswave_core::presets::LIMIT, path.display()));
    }
    let text = std::str::from_utf8(&bytes)
        .ok()
        .filter(|text| !text.contains('\0'))
        .ok_or_else(|| problem(io::Error::from(io::ErrorKind::InvalidData)))?;
    Presets::check_file(text).map_err(|message| Problem::new(message, path.display()))?;
    Ok(Presets::from_text(text))
}

/// The wallpaper that an earlier export has made.
pub fn existing(engine: &Path) -> Result<Existing, Problem> {
    folder::Projects::open(engine, false)
        .and_then(|projects| projects.existing())
        .map_err(|e| Problem::io(&projects(engine), &e))
}

/// Makes the wallpaper, or updates it. The look becomes the default of its settings there. Returns its folder.
pub fn export(
    page: &Page,
    engine: &Path,
    pack: &[u8],
    settings: &Settings,
    presets: &Presets,
) -> Result<PathBuf, Problem> {
    Assets::from_bytes(pack).map_err(|e| Problem::pack(&e))?;
    let projects = projects(engine);
    let problem = |e: &io::Error| Problem::io(&projects, e);
    let locked = folder::Projects::open(engine, true).map_err(|e| problem(&e))?;
    let (folder, new) = locked.prepare().map_err(|e| problem(&e))?;
    write(page, &folder, new, pack, settings, presets).map(|()| folder).map_err(|e| problem(&e))
}

/// Builds a local copy in dist/wallpaper-engine without looking for Steam.
pub fn write_dist(
    page: &Page,
    root: &Path,
    pack: &[u8],
    settings: &Settings,
    presets: &Presets,
) -> Result<PathBuf, Problem> {
    folder::dist(root, |folder| write(page, folder, false, pack, settings, presets))
        .map_err(|e| Problem::io(&root.join("dist/wallpaper-engine"), &e))
}

fn places(folder: &Path) -> io::Result<Vec<String>> {
    // Wallpaper Engine may know the folder by another name than its real one.
    // The last component is always our own name and may not exist yet.
    let parent = fs::canonicalize(folder.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let real = parent.join(folder.file_name().ok_or(io::ErrorKind::InvalidInput)?);
    let mut places = [std::path::absolute(folder)?, real]
        .iter()
        .map(|path| lock::folder(&path.to_string_lossy()))
        .collect::<Vec<_>>();
    places.dedup();
    Ok(places)
}

fn write(page: &Page, folder: &Path, new: bool, pack: &[u8], settings: &Settings, presets: &Presets) -> io::Result<()> {
    let data = format!(
        "const CROSSWAVE = {{ module: '{}'{PACK}{}', presets: {} }};\n",
        base64(&page.module),
        base64(&lock::lock(pack, &places(folder)?, &dice()?)),
        project::quote(&presets.saved().to_text()),
    );
    let (preview, project) = (preview::png(), project::generate(settings, presets));
    let contents: [&[u8]; 5] = [&page.document, &page.script, data.as_bytes(), &preview, project.as_bytes()];
    folder::write(folder, new, &FILES.into_iter().zip(contents).collect::<Vec<_>>())
}

/// The wave data of a wallpaper, so that an update needs no update file from Sony.
pub fn pack(engine: &Path) -> Result<Option<Vec<u8>>, Problem> {
    let data = folder::Projects::open(engine, false)
        .and_then(|projects| projects.data())
        .map_err(|e| Problem::io(&projects(engine), &e))?;
    let Some((places, data)) = data else { return Ok(None) };
    Ok(data
        .split_once(PACK)
        .and_then(|(_, text)| decode(text.split_once('\'')?.0))
        .and_then(|locked| places.iter().find_map(|place| lock::unlock(&locked, place)))
        .filter(|pack| Assets::from_bytes(pack).is_ok()))
}

/// Check the exact folder shown at confirmation again under the lock.
pub fn remove(engine: &Path, expected: Option<&Path>) -> Result<(), Problem> {
    let problem = |e: io::Error| Problem::io(&projects(engine), &e);
    let locked = folder::Projects::open(engine, false).map_err(problem)?;
    let found = locked.scan(folder::Cleanup::Required).map_err(problem)?;
    if let Some(workshop) = &found.workshop
        && (found.wallpaper.is_none() || expected == Some(workshop))
    {
        return Err(Problem::workshop(workshop));
    }
    if found.wallpaper.as_deref() != expected {
        if found.wallpaper.is_none()
            && let Some(path) = expected
            && path.symlink_metadata().is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        {
            return Ok(());
        }
        return Err(Problem::new(
            "The wallpaper folder changed. Check the folder before removing it.",
            projects(engine).display(),
        ));
    }
    let Some(folder) = found.wallpaper else { return Ok(()) };
    folder::remove(&folder).map_err(|e| Problem::io(&folder, &e))
}

/// Whether [`show`] can work. Wallpaper Engine loses all but the plain letters of a path that it is started with.
///
/// Windows often has a second, plain name for such a folder. But with that name the page would not know its place.
pub fn can_show(wallpaper: &Path) -> bool {
    wallpaper.as_os_str().is_ascii()
}

/// Has Wallpaper Engine show the wallpaper, and starts it if necessary. Returns whether that worked.
pub fn show(engine: &Path, wallpaper: &Path) -> bool {
    let Some(program) = steam::program(engine) else { return false };
    // No path has quotes in it.
    let what = format!("-control openWallpaper -file \"{}\"", wallpaper.join("project.json").display());
    let (program, what, engine) = (HSTRING::from(program.as_path()), HSTRING::from(what), HSTRING::from(engine));
    // SAFETY: The strings live through the call. The standard library could do the same, but takes 30 KB for it.
    unsafe { ShellExecuteW(None, None, &program, &what, &engine, SW_SHOWNORMAL).0 as isize > 32 }
}

fn dice() -> io::Result<lock::Dice> {
    let mut dice = lock::Dice { salt: Default::default(), key: Default::default() };
    for buffer in [&mut dice.salt[..], &mut dice.key] {
        // SAFETY: Only fills the buffer.
        unsafe { BCryptGenRandom(None, buffer, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
    }
    Ok(dice)
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let bits = chunk.iter().fold(0, |bits, byte| bits << 8 | u32::from(*byte)) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            let digit = if i <= chunk.len() { DIGITS[(bits >> (18 - 6 * i)) as usize & 63] } else { b'=' };
            out.push(digit.into());
        }
    }
    out
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in text.trim_end_matches('=').as_bytes().chunks(4) {
        let mut bits = 0;
        for &digit in chunk {
            bits = bits << 6 | DIGITS.iter().position(|d| *d == digit)? as u32;
        }
        let bytes = (bits << (6 * (4 - chunk.len()))).to_be_bytes();
        out.extend(&bytes[1..chunk.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_paths_are_opened_directly() {
        assert!(can_show(Path::new(r"C:\Program Files (x86)\100% #1\crosswave-export")));
        for name in ["Büro", "a – b", "波"] {
            assert!(!can_show(&Path::new(r"D:\Steam").join(name).join("crosswave-export")), "{name}");
        }
    }
    use crate::steam::tests::Folder;

    fn page() -> Page {
        // The real page, without the module, which plain builds do not have.
        Page {
            document: include_bytes!("../../../wallpaper-engine/index.html").to_vec(),
            script: include_bytes!("../../../wallpaper-engine/crosswave.js").to_vec(),
            module: b"\0asm\x01\0\0\0\x01".to_vec(),
        }
    }

    fn files(folder: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|file| file.unwrap())
            .map(|file| (file.file_name().into_string().unwrap(), fs::read(file.path()).unwrap()))
            .collect();
        files.sort();
        files
    }

    /// What the page finds in `data.js`.
    fn sealed(folder: &Path) -> Vec<u8> {
        let data = fs::read_to_string(folder.join("data.js")).unwrap();
        decode(data.split_once(PACK).unwrap().1.split_once('\'').unwrap().0).unwrap()
    }

    #[test]
    fn the_wallpaper_opens_in_its_folder_and_shows_nothing_of_the_pack() {
        let folder = Folder::new("Büro (x86) – pack");
        let pack: Vec<u8> = (0..30_000_u32).map(|i| (i.wrapping_mul(i) >> 5) as u8).collect();
        let mut presets = Presets::default();
        presets.save("</script>", &Settings::default());
        write(&page(), &folder.0, false, &pack, &Settings::default(), &presets).unwrap();
        let files = files(&folder.0);
        assert!(files.iter().map(|(name, _)| name.as_str()).eq([
            "crosswave.js",
            "data.js",
            "index.html",
            "preview.png",
            "project.json"
        ]));

        let address =
            format!("file:///{}/index.html", folder.0.display().to_string().replace('\\', "/").replace(' ', "%20"));
        let locked = sealed(&folder.0);
        assert_eq!(lock::unlock(&locked, &lock::folder_of_page(&address)), Some(pack.clone()));
        assert_eq!(lock::unlock(&locked, &lock::folder_of_page(&address.replace("pack", "copy"))), None);

        // No piece of the pack is in any file, as it is, in base64 or in hexadecimal digits.
        let plain = |data: &[u8]| {
            let mut everything: Vec<Vec<u8>> = files.iter().map(|(_, content)| content.clone()).collect();
            everything.push(locked.clone());
            everything.iter().any(|content| content.windows(data.len()).any(|window| window == data))
        };
        for piece in pack.as_chunks::<12>().0.iter().step_by(50) {
            let hex: String = piece.iter().map(|byte| format!("{byte:02x}")).collect();
            assert!(!plain(piece) && !plain(base64(piece).as_bytes()) && !plain(hex.as_bytes()));
        }
        // This test would find it.
        assert!(plain(&page().script[..50]) && plain(base64(&page().module).as_bytes()));
    }

    #[test]
    fn no_file_names_the_folder_or_the_user() {
        let folder = Folder::new("somebody");
        let home = folder.0.join(r"Users\Jane.Roe\Steam");
        fs::create_dir_all(&home).unwrap();
        write(&page(), &home, false, b"pack", &Settings::default(), &Presets::default()).unwrap();
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "jane.roe".to_owned());
        for (name, content) in files(&home) {
            let text = String::from_utf8_lossy(&content).to_lowercase();
            for private in ["jane.roe", "somebody", "\\users", "/users", &user.to_lowercase()] {
                assert!(!text.contains(private), "{name}: {private}");
            }
        }
    }

    #[test]
    fn a_second_export_updates_only_our_project() {
        let folder = Folder::new("again");
        let engine = folder.engine("Library");
        let projects = projects(&engine);
        // Even with our marker, this is the owner's own project.
        let other = projects.join("crosswave");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("index.html"), page().document).unwrap();
        fs::write(other.join("project.json"), "{ \"workshopid\": \"1\" }").unwrap();
        let original = files(&other);
        assert!(existing(&engine).unwrap().workshop.is_none());
        assert!(remove(&engine, Some(&other)).is_err());
        let place = folder::Projects::open(&engine, true).unwrap().prepare().unwrap().0;
        let look = Settings { wave_speed: 1.5, ..Settings::default() };
        write(&page(), &place, true, b"pack", &look, &Presets::default()).unwrap();
        assert_eq!(existing(&engine).unwrap().wallpaper.as_ref(), Some(&place));
        let first = sealed(&place);
        fs::write(place.join("notes.txt"), "mine").unwrap();
        write(&page(), &place, false, b"pack", &Settings::default(), &Presets::default()).unwrap();
        assert!(!fs::read_to_string(place.join("project.json")).unwrap().contains("1.5"));
        assert_ne!(sealed(&place), first, "each export has its own salt");
        remove(&engine, Some(&place)).unwrap();
        assert!(files(&place).iter().map(|(name, _)| name.as_str()).eq(["notes.txt"]));
        assert_eq!(files(&other), original);
        assert!(existing(&engine).unwrap().wallpaper.is_none() && remove(&engine, None).is_ok());
    }

    #[test]
    fn workshop_projects_are_never_replaced_or_removed() {
        let folder = Folder::new("workshop");
        let engine = folder.engine("Library");
        let place = folder::Projects::open(&engine, true).unwrap().prepare().unwrap().0;
        let write =
            |path: &Path| write(&page(), path, !path.exists(), b"pack", &Settings::default(), &Presets::default());
        write(&place).unwrap();
        for key in ["workshopid", "workshopurl", "WorkshopID", r"workshop\u0069d"] {
            fs::write(place.join("project.json"), format!(r#"{{ "{key}" : "2" }}"#)).unwrap();
            let before = files(&place);
            assert!(remove(&engine, Some(&place)).unwrap_err().message.contains("Workshop"));
            assert!(write(&place).is_err());
            assert_eq!(files(&place), before);
        }
        let next = folder::Projects::open(&engine, true).unwrap().prepare().unwrap().0;
        assert_eq!(next, projects(&engine).join("crosswave-export-2"));
        write(&next).unwrap();
        assert!(remove(&engine, Some(&place)).is_err());
        assert!(next.join("index.html").exists());
        remove(&engine, Some(&next)).unwrap();
    }

    #[test]
    fn a_linked_library_can_reuse_data_exported_by_real_name() {
        let Some(path) = std::env::var_os("CROSSWAVE_PACK") else { return eprintln!("skipped: needs CROSSWAVE_PACK") };
        let bytes = fs::read(path).unwrap();
        let root = Folder::new("linked");
        let real = root.engine("Real");
        let link = root.0.join("Link");
        folder::tests::junction(&link, &real);
        export(&page(), &real, &bytes, &Settings::default(), &Presets::default()).unwrap();
        assert!(pack(&link).unwrap().as_ref() == Some(&bytes));
    }

    #[test]
    fn a_chosen_engine_uses_the_address_known_to_steam() {
        let root = Folder::new("alias");
        let real = root.engine("Real");
        let link = root.0.join("Link");
        folder::tests::junction(&link, &real);
        let known = [root.engine("Unrelated"), link.clone()];
        let chosen = engine_at(&real, &known).unwrap();
        let folder = folder::Projects::open(&chosen, true).unwrap().prepare().unwrap().0;
        write(&page(), &folder, true, b"pack", &Settings::default(), &Presets::default()).unwrap();
        let data = sealed(&folder);
        for engine in [real, known[1].clone()] {
            let path = projects(&engine).join("crosswave-export");
            let url = format!("file:///{}/index.html", path.display().to_string().replace('\\', "/"));
            assert!(lock::unlock(&data, &lock::folder_of_page(&url)).is_some(), "{url}");
        }
    }

    #[test]
    fn a_local_build_needs_an_empty_folder_or_our_own() {
        let root = Folder::new("dist");
        let folder = root.0.join("dist/wallpaper-engine");
        fs::create_dir_all(&folder).unwrap();
        let local = || write_dist(&page(), &root.0, b"pack", &Settings::default(), &Presets::default());
        fs::write(folder.join("index.html"), "mine").unwrap();
        assert!(local().is_err());
        assert_eq!(fs::read(folder.join("index.html")).unwrap(), b"mine");
        fs::remove_file(folder.join("index.html")).unwrap();
        let stage = folder.join(".crosswave-123.tmp");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("data.js"), "old").unwrap();
        assert_eq!(local().unwrap(), folder);
        assert!(!stage.exists());
        local().unwrap();
        fs::write(folder.join("project.json"), r#"{"workshopurl":"x"}"#).unwrap();
        assert!(local().is_err());
    }

    #[test]
    fn problems_are_explained() {
        let folder = Folder::new("problems");
        let engine = folder.engine("Library");
        let damaged = export(&page(), &engine, b"no pack", &Settings::default(), &Presets::default()).unwrap_err();
        assert!(damaged.message.contains("wave data"), "{damaged:?}");
        assert!(!projects(&engine).exists());
        // A file stands where the folder for wallpapers should be.
        fs::write(projects(&engine), "").unwrap();
        assert!(existing(&engine).is_err());
        assert!(remove(&engine, None).is_err());
    }

    #[test]
    fn base64_matches_the_standard() {
        // Test vectors from RFC 4648.
        for (text, want) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] {
            assert_eq!(base64(text.as_bytes()), want);
            assert_eq!(decode(want).unwrap(), text.as_bytes());
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
        assert!(decode("Zg-_").is_none());
    }
}
