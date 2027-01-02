use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub const HELP: &str = r"Crosswave setup

crosswave-<version>-windows-setup.exe [options]
uninstall.exe [options]

--uninstall    Remove Crosswave (automatic for uninstall.exe)
--quiet        Run without windows or prompts
--pup PATH     Choose PS3UPDAT.PUP. Omit to reuse valid installed data
               or look beside setup and in Downloads.
--dir PATH     Choose the install or uninstall folder.
               Default is %LOCALAPPDATA%\Programs\Crosswave.
               uninstall.exe defaults to its own folder.
               An update stays in its present folder.
--startup      Start Crosswave with Windows
--no-startup   Do not start Crosswave with Windows
               Without either, an update changes nothing and a new
               installation starts with Windows.
--no-launch    Do not open Crosswave after installing
--remove-settings    Also remove the settings and presets during uninstall
--help         Show this message

Exit codes
0   Success
1   Canceled
2   Invalid arguments
3   Unsupported PC or missing application files
4   Missing or unusable PS3 update or wave data
5   Crosswave did not close
6   Windows, file, shortcut or registry error";

#[derive(Debug, Clone)]
pub struct Options {
    pub uninstall: bool,
    pub quiet: bool,
    pub dir: Option<PathBuf>,
    pub pup: Option<PathBuf>,
    pub startup: Option<bool>,
    pub launch: bool,
    pub remove_settings: bool,
}

impl Options {
    pub fn parse(exe: &Path, args: impl IntoIterator<Item = OsString>) -> Result<Option<Self>, String> {
        let uninstall = exe.file_name().is_some_and(|s| s.eq_ignore_ascii_case("uninstall.exe"));
        let mut opts =
            Self { uninstall, quiet: false, dir: None, pup: None, startup: None, launch: true, remove_settings: false };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let flag = arg.to_string_lossy();
            let mut path = || {
                args.next()
                    .filter(|s| !s.is_empty() && !s.to_string_lossy().starts_with("--"))
                    .map(PathBuf::from)
                    .ok_or_else(|| format!("Choose a path after {flag}."))
            };
            match flag.as_ref() {
                "--help" | "-h" | "/?" => return Ok(None),
                "--quiet" => opts.quiet = true,
                "--uninstall" => opts.uninstall = true,
                "--startup" => opts.startup = Some(true),
                "--no-startup" => opts.startup = Some(false),
                "--no-launch" => opts.launch = false,
                "--remove-settings" => opts.remove_settings = true,
                "--pup" if opts.pup.is_none() => opts.pup = Some(path()?),
                "--dir" if opts.dir.is_none() => opts.dir = Some(path()?),
                _ => return Err(format!("Unknown or repeated option {flag}. Run setup with --help.")),
            }
        }
        if opts.uninstall && opts.pup.is_some() || !opts.uninstall && opts.remove_settings {
            return Err("Use --pup only for installation and --remove-settings only for removal.".into());
        }
        if uninstall && opts.dir.is_none() {
            opts.dir = exe.parent().map(Path::to_owned);
        }
        Ok(Some(opts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_lines() {
        let read = |exe: &str, args: &str| Options::parse(Path::new(exe), args.split_whitespace().map(OsString::from));
        let cfg = read("setup.exe", "--quiet --pup a --dir b --no-startup --no-launch").unwrap().unwrap();
        assert!(cfg.quiet && !cfg.uninstall && !cfg.launch && cfg.startup == Some(false));
        assert_eq!(cfg.pup.unwrap(), Path::new("a"));
        assert_eq!(cfg.dir.unwrap(), Path::new("b"));
        let cfg = read(r"C:\custom path\UNINSTALL.EXE", "--remove-settings").unwrap().unwrap();
        assert!(cfg.uninstall && cfg.remove_settings);
        assert_eq!(cfg.dir.unwrap(), Path::new(r"C:\custom path"));
        assert!(read("setup", "--help").unwrap().is_none());
        for bad in
            ["--dir", "--pup --quiet", "--dir a --dir b", "--remove-settings", "--uninstall --pup a", "--unknown"]
        {
            assert!(read("setup", bad).is_err());
        }
    }
}
