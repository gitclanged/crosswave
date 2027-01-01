use std::{ffi::OsString, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(usize)]
pub enum Command {
    #[default]
    Show = 1,
    Settings,
    Pause,
    Resume,
    Exit,
    Reload,
    /// Opens the settings at the page about the program.
    About,
    /// There is new wave data.
    Assets,
}

impl Command {
    pub fn decode(value: usize) -> Option<Self> {
        [Self::Show, Self::Settings, Self::Pause, Self::Resume, Self::Exit, Self::Reload, Self::About, Self::Assets]
            .into_iter()
            .find(|c| *c as usize == value)
    }
}

pub type Size = (u32, u32);

#[derive(Debug, PartialEq)]
pub enum Mode {
    Live {
        window: Option<Size>,
        command: Command,
        stats: bool,
        /// A PS3 update file to make the wave data from.
        firmware: Option<PathBuf>,
    },
    Capture {
        path: PathBuf,
        size: Size,
        time: f64,
        /// Settings that differ from the saved ones, as key and value.
        changes: Vec<(String, String)>,
    },
}

fn size(value: OsString) -> Result<Size, String> {
    let (w, h) = value
        .to_str()
        .and_then(|s| s.split_once(['x', 'X']))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .filter(|&(w, h)| (1..=16384).contains(&w) && (1..=16384).contains(&h))
        .ok_or("expected WxH with dimensions in 1..=16384")?;
    Ok((w, h))
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Mode, String> {
    let mut args = args.into_iter();
    let (mut window, mut path, mut dimensions, mut time, mut command) = (None, None, None, None, None);
    let mut stats = false;
    let mut firmware = None;
    let mut changes = Vec::new();
    while let Some(arg) = args.next() {
        let key = arg.to_str().ok_or("invalid switch")?;
        let mut next = || args.next().ok_or_else(|| format!("missing value for {key}"));
        match key {
            "--stats" if !stats => stats = true,
            "--window" if window.is_none() => window = Some(size(next()?)?),
            "--size" if dimensions.is_none() => dimensions = Some(size(next()?)?),
            "--at" if time.is_none() => {
                let t = next()?
                    .to_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v >= 0.)
                    .ok_or("expected nonnegative seconds")?;
                time = Some(t);
            }
            "--set" => {
                let change = next()?;
                let (key, value) = change.to_str().and_then(|s| s.split_once('=')).ok_or("expected KEY=VALUE")?;
                changes.push((key.to_owned(), value.to_owned()));
            }
            "--pup" if firmware.is_none() => firmware = Some(PathBuf::from(next()?)),
            "--screenshot" if path.is_none() => path = Some(PathBuf::from(next()?)),
            _ => {
                let c = match key {
                    "--pause" => Command::Pause,
                    "--resume" => Command::Resume,
                    "--settings" => Command::Settings,
                    "--reload" => Command::Reload,
                    "--exit" => Command::Exit,
                    _ => return Err(format!("unknown or repeated switch {key}")),
                };
                if command.replace(c).is_some() {
                    return Err("multiple commands".into());
                }
            }
        }
    }
    match (path, dimensions, time) {
        (Some(path), Some(size), Some(time))
            if command.is_none() && !stats && window.is_none() && firmware.is_none() =>
        {
            Ok(Mode::Capture { path, size, time, changes })
        }
        (None, None, None) if changes.is_empty() => {
            Ok(Mode::Live { window, command: command.unwrap_or_default(), stats, firmware })
        }
        _ => Err("use --screenshot FILE --size WxH --at SECONDS [--set KEY=VALUE]... separately".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches() {
        let read = |s: &str| parse(s.split_whitespace().map(OsString::from));
        assert_eq!(
            read("--stats --window 640X480 --pause"),
            Ok(Mode::Live { window: Some((640, 480)), command: Command::Pause, stats: true, firmware: None })
        );
        assert!(matches!(
            read("--pup C:/a/PS3UPDAT.PUP"),
            Ok(Mode::Live { firmware: Some(path), command: Command::Show, .. }) if path.ends_with("PS3UPDAT.PUP")
        ));
        assert_eq!(
            read("--at 1.25 --set glare=0 --screenshot a.png --size 9x4"),
            Ok(Mode::Capture {
                time: 1.25,
                path: "a.png".into(),
                size: (9, 4),
                changes: vec![("glare".into(), "0".into())],
            })
        );
        for bad in [
            "--wat",
            "--pause --exit",
            "--window 0x1",
            "--window 99999x2",
            "--at",
            "--size 1x1",
            "--screenshot a --size 4x2 --at NaN",
            "--screenshot a --size 1x1 --at -1",
            "--stats --stats",
            "--pup",
            "--pup a --pup b",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
