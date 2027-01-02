//! Finds Wallpaper Engine, wherever Steam has put it.

use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, WIN32_ERROR},
        System::Registry::*,
    },
    core::{PCWSTR, w},
};

const ENGINE: &str = r"steamapps\common\wallpaper_engine";
const PROGRAMS: [&str; 2] = ["wallpaper64.exe", "wallpaper32.exe"];
/// Steam's list of libraries has a few kilobytes.
const LONGEST: u64 = 4 << 20;

/// What the registry says.
#[derive(Default)]
struct Hints {
    /// The program of Wallpaper Engine that ran last.
    engine: Option<PathBuf>,
    steam: Vec<PathBuf>,
}

fn text(root: HKEY, key: PCWSTR, name: PCWSTR, flags: REG_ROUTINE_FLAGS) -> Option<PathBuf> {
    let mut units = [0_u16; 1024];
    let mut size = size_of_val(&units) as u32;
    // SAFETY: The names are constants, and the size is that of the buffer.
    let status = unsafe {
        RegGetValueW(root, key, name, RRF_RT_REG_SZ | flags, None, Some(units.as_mut_ptr().cast()), Some(&mut size))
    };
    registry_path(status, &units, size)
}

fn registry_path(status: WIN32_ERROR, units: &[u16], size: u32) -> Option<PathBuf> {
    if status != ERROR_SUCCESS || !size.is_multiple_of(2) {
        return None;
    }
    let text = String::from_utf16(units.get(..size as usize / 2)?).ok()?;
    let path = PathBuf::from(text.trim_end_matches('\0'));
    path.is_absolute().then_some(path)
}

impl Hints {
    fn read() -> Self {
        let none = REG_ROUTINE_FLAGS(0);
        let program = text(HKEY_CURRENT_USER, w!(r"Software\WallpaperEngine"), w!("installPath"), none);
        let steam = [
            text(HKEY_CURRENT_USER, w!(r"Software\Valve\Steam"), w!("SteamPath"), none),
            text(HKEY_LOCAL_MACHINE, w!(r"SOFTWARE\Valve\Steam"), w!("InstallPath"), RRF_SUBKEY_WOW6432KEY),
            std::env::var_os("ProgramFiles(x86)").map(|folder| PathBuf::from(folder).join("Steam")),
        ];
        Self {
            engine: program.and_then(|program| program.parent().map(Path::to_owned)),
            steam: steam.into_iter().flatten().collect(),
        }
    }

    fn engines(&self) -> Vec<PathBuf> {
        let libraries = unique(self.steam.iter().cloned()).flat_map(|steam| {
            let lists = ["steamapps", "config"].map(|folder| steam.join(folder).join("libraryfolders.vdf"));
            [steam].into_iter().chain(lists.into_iter().flat_map(|list| libraries(&read(&list))))
        });
        let places = self.engine.iter().cloned().chain(libraries.map(|library| library.join(ENGINE)));
        unique(places).filter(|place| is_engine(place)).collect()
    }
}

// Registry and both lists often repeat even the libraries that no longer have Wallpaper Engine.
fn unique(paths: impl Iterator<Item = PathBuf>) -> impl Iterator<Item = PathBuf> {
    let mut seen = std::collections::HashSet::<PathBuf>::new();
    let mut folders = std::collections::HashSet::new();
    paths.filter(move |path| {
        let key = path.to_string_lossy().replace('/', r"\").trim_end_matches('\\').to_lowercase();
        seen.insert(key.into())
            && match fs::canonicalize(path) {
                Ok(folder) => folders.insert(folder),
                Err(_) => true,
            }
    })
}

fn read(path: &Path) -> String {
    let mut bytes = Vec::new();
    if let Ok(file) = File::open(path) {
        let _ = file.take(LONGEST).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The folders in `libraryfolders.vdf`. Steam has written `"path" "D:\\Games"` since 2021 and `"1" "D:\\Games"` before.
fn libraries(list: &str) -> Vec<PathBuf> {
    let number = |key: &str| !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit());
    let mut found = Vec::new();
    let mut rest = list.trim_start_matches('\u{feff}');
    let (mut depth, mut wrapper, mut library) = (0usize, false, false);
    let mut key = None;
    while !rest.is_empty() {
        rest = rest.trim_start();
        if let Some(comment) = rest.strip_prefix("//") {
            rest = comment.split_once('\n').map_or("", |(_, tail)| tail);
        } else if let Some(comment) = rest.strip_prefix("/*") {
            rest = comment.split_once("*/").map_or("", |(_, tail)| tail);
        } else if let Some(tail) = rest.strip_prefix('{') {
            let name: &str = key.take().unwrap_or_default();
            if depth == 0 && name.eq_ignore_ascii_case("libraryfolders") {
                wrapper = true;
            } else if depth == usize::from(wrapper) {
                library = number(name);
            }
            depth += 1;
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix('}') {
            key = None;
            depth = depth.saturating_sub(1);
            if depth <= usize::from(wrapper) {
                library = false;
            }
            if depth == 0 {
                wrapper = false;
            }
            rest = tail;
        } else {
            let word;
            if let Some(quoted) = rest.strip_prefix('"') {
                let Some(pair) = super::quoted(quoted) else { return found };
                (word, rest) = pair;
            } else {
                let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | '"')).unwrap_or(rest.len());
                (word, rest) = rest.split_at(end);
            }
            if let Some(name) = key.take() {
                let level = usize::from(wrapper);
                if (depth == level && number(name))
                    || (depth == level + 1 && library && name.eq_ignore_ascii_case("path"))
                {
                    let path = PathBuf::from(word.replace(r"\\", r"\").replace("\\\"", "\""));
                    if path.is_absolute() {
                        found.push(path);
                    }
                }
            } else {
                key = Some(word);
            }
        }
    }
    found
}

/// Steam leaves folders with the user's files behind when it removes a program, so the program itself has to be there.
fn is_engine(folder: &Path) -> bool {
    program(folder).is_some()
}

/// The program of Wallpaper Engine in its folder.
pub fn program(engine: &Path) -> Option<PathBuf> {
    PROGRAMS.map(|name| engine.join(name)).into_iter().find(|program| program.is_file())
}

/// All folders of Wallpaper Engine on this PC. The one that ran last comes first.
pub fn engines() -> Vec<PathBuf> {
    Hints::read().engines()
}

/// The folder of Wallpaper Engine that somebody means who has chosen `folder`, which may also be a Steam library or the
/// folder for wallpapers. Pass the list from [engines] to keep Wallpaper Engine's spelling.
pub fn engine_at(folder: &Path, known: &[PathBuf]) -> Option<PathBuf> {
    let folder = std::path::absolute(folder).ok()?;
    let above = folder.ancestors().take(3).map(Path::to_owned);
    let below = [ENGINE, r"common\wallpaper_engine", "wallpaper_engine"].map(|part| folder.join(part));
    let chosen = above.chain(below).find(|place| is_engine(place))?;
    // The page may use the name of a junction in Steam's list, even after Browse returned its target.
    if let Ok(real) = fs::canonicalize(&chosen)
        && let Some(engine) = known.iter().find(|path| fs::canonicalize(path).is_ok_and(|p| p == real))
    {
        return Some(engine.clone());
    }
    Some(chosen)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An empty folder that disappears again.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let path = Path::new(env!("OUT_DIR")).join(format!("{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// Something that looks like Wallpaper Engine.
        pub fn engine(&self, library: &str) -> PathBuf {
            let engine = self.0.join(library).join(ENGINE);
            fs::create_dir_all(engine.join("projects")).unwrap();
            fs::write(engine.join(PROGRAMS[1]), "").unwrap();
            engine
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn escaped(path: &Path) -> String {
        path.display().to_string().replace('\\', r"\\")
    }

    #[test]
    fn every_library_of_steam_is_searched() {
        let folder = Folder::new("steam");
        let steam = folder.0.join("Steam (x86)");
        let (main, second) = (folder.engine("Steam (x86)"), folder.engine("Zweite Bücherei"));
        // Steam's folder in capital letters is one more spelling of the first library.
        let list = format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"label\"\t\t\"a \\\"b\\\"\"\n\t\t\"apps\"\n\t\t{{\n\
             \t\t\t\"431960\"\t\t\"1234\"\n\t\t}}\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"2\" {{ \"path\" \
             \"Q:\\\\gone\" }}\n}}\n",
            escaped(&steam).to_uppercase(),
            escaped(&folder.0.join("Zweite Bücherei")),
        );
        fs::write(steam.join("steamapps").join("libraryfolders.vdf"), list).unwrap();
        let hints = Hints { engine: None, steam: vec![folder.0.join("none"), steam.clone()] };
        assert_eq!(hints.engines(), [main.clone(), second.clone()]);
        // What ran last is the one in use.
        let hints = Hints { engine: Some(second.clone()), steam: vec![steam] };
        assert_eq!(hints.engines(), [second, main]);
    }

    #[test]
    fn old_odd_and_missing_lists_do_no_harm() {
        let old = "\"LibraryFolders\"\n{\n\"TimeNextStatsReport\" \"1600000000\"\n\"1\" \"D:\\\\Games\\\\Steam\"\n}";
        assert_eq!(libraries(old), [PathBuf::from(r"D:\Games\Steam")]);
        for odd in ["", "\"", "\"path\"", "\"path\" \"", "\"path\" \"relative\\\\x\"", "\"1\" \"\"", "\"path\\", "}}}{"]
        {
            assert!(libraries(odd).is_empty(), "{odd}");
        }
        // The order of keys and a quoted path as the value of something else.
        assert_eq!(libraries(r#""0" { "PATH" "\\\\nas\\games" "label" "C:\\no" }"#), [PathBuf::from(r"\\nas\games")]);

        let folder = Folder::new("odd-steam");
        // Steam has removed the program and left the user's wallpapers.
        fs::create_dir_all(folder.0.join(ENGINE).join(r"projects\myprojects\mine")).unwrap();
        fs::create_dir_all(folder.0.join(r"steamapps\libraryfolders.vdf")).unwrap();
        let hints = Hints { engine: Some(folder.0.join(ENGINE)), steam: vec![folder.0.clone()] };
        assert!(hints.engines().is_empty());
    }

    #[test]
    fn only_library_entries_count() {
        let list = r#"
            "libraryfolders" {
                // "0" "C:\\comment" {
                "path" "C:\\top"
                "0" { "label" "path" "1" "C:\\wrong"
                      "apps" { "123" "C:\\app" "path" "C:\\nested" }
                      "path" /* "1" "C:\\hidden" */ "D:\\Games" }
                "label" { "path" "C:\\label" }
                "metadata" "2" "next" "C:\\no"
                1 "E:\\Old"
            }
        "#;
        assert_eq!(libraries(list), [PathBuf::from(r"D:\Games"), PathBuf::from(r"E:\Old")]);
        assert!(libraries(r#""path" "C:\\outside""#).is_empty());
        let paths = [r"D:\Games", "d:/games", r"E:\other", r"d:\GAMES"].map(PathBuf::from);
        assert_eq!(unique(paths.into_iter()).count(), 2);
    }

    #[test]
    fn long_registry_values_are_ignored() {
        use windows::Win32::Foundation::ERROR_MORE_DATA;
        let units: Vec<u16> = "D:\\Steam\0".encode_utf16().collect();
        assert_eq!(registry_path(ERROR_MORE_DATA, &units, 6000), None);
        assert_eq!(registry_path(ERROR_SUCCESS, &units, 6000), None);
        assert_eq!(registry_path(ERROR_SUCCESS, &units, 18), Some(PathBuf::from(r"D:\Steam")));
    }

    #[test]
    fn a_chosen_folder_may_be_near_the_right_one() {
        let folder = Folder::new("chosen");
        let engine = folder.engine("Library");
        let mine = engine.join(r"projects\myprojects");
        fs::create_dir_all(mine.join("one")).unwrap();
        let library = folder.0.join("Library");
        for near in [&engine, &library, &library.join("steamapps"), &library.join(r"steamapps\common"), &mine] {
            assert_eq!(engine_at(near, &[]).as_ref(), Some(&engine), "{}", near.display());
        }
        assert_eq!(engine_at(&folder.0, &[]), None);
        assert_eq!(engine_at(Path::new(r"C:\"), &[]), None);
    }
}
