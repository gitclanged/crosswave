use std::{
    fs::{File, OpenOptions},
    io::{self, Seek, SeekFrom, Write},
    path::Path,
    sync::{Mutex, OnceLock},
    time::Instant,
};

static LOG: OnceLock<(Instant, Mutex<File>)> = OnceLock::new();
/// People paste the log into public reports, and this folder carries the name of their account.
static HOME: OnceLock<String> = OnceLock::new();
const HIDDEN: &str = "%USERPROFILE%";

pub fn init(dir: &Path) -> io::Result<()> {
    let file = OpenOptions::new().create(true).write(true).truncate(false).open(dir.join("crosswave.log"))?;
    let _ = HOME.set(std::env::var("USERPROFILE").unwrap_or_default());
    let _ = LOG.set((Instant::now(), Mutex::new(file)));
    std::panic::set_hook(Box::new(|panic| crate::log!("panic: {panic}")));
    Ok(())
}

/// Only a live primary instance may reset the file on startup. A capture
/// or failing invocation might be logging alongside it.
pub fn truncate() -> io::Result<()> {
    if let Some((_, file)) = LOG.get()
        && let Ok(file) = file.lock()
    {
        file.set_len(0)?;
    }
    Ok(())
}

pub fn write(args: std::fmt::Arguments<'_>) {
    if let Some((start, file)) = LOG.get()
        && let Ok(mut file) = file.lock()
    {
        if file.seek(SeekFrom::End(0)).is_ok_and(|n| n >= 256 * 1024) {
            let _ = file.set_len(0);
            let _ = file.rewind();
        }
        let line = hide(&args.to_string(), HOME.get().map_or("", String::as_str));
        let _ = writeln!(file, "{:10.3} {line}", start.elapsed().as_secs_f64());
    }
}

/// Windows does not care about the case of a path, so the same folder can be spelled in several ways.
fn hide(line: &str, home: &str) -> String {
    let home = home.trim_end_matches('\\');
    let (mut shown, mut rest) = (String::with_capacity(line.len()), line);
    if !Path::new(home).is_absolute() {
        return line.to_owned();
    }
    while let Some(next) = rest.chars().next() {
        rest = if let Some(after) = without(rest, home) {
            shown.push_str(HIDDEN);
            after
        } else {
            shown.push(next);
            &rest[next.len_utf8()..]
        };
    }
    shown
}

/// What follows the folder `home` at the start of `text`. The folder `Anna` does not start with the folder `Ann`.
fn without<'a>(text: &'a str, home: &str) -> Option<&'a str> {
    let mut rest = text.chars();
    let same = home.chars().all(|c| rest.next().is_some_and(|other| c.to_lowercase().eq(other.to_lowercase())));
    let rest = rest.as_str();
    (same && !rest.starts_with(char::is_alphanumeric)).then_some(rest)
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(format_args!($($arg)*)) }
}

#[cfg(test)]
mod tests {
    use super::hide;

    #[test]
    fn the_account_name_stays_out_of_the_log() {
        let home = r"C:\Users\Ünal Ö";
        let line = r"C:\Users\Ünal Ö\AppData\wave.cwpack: missing; c:\users\ünal ö\Downloads\wave.cwpack: missing";
        let shown = r"%USERPROFILE%\AppData\wave.cwpack: missing; %USERPROFILE%\Downloads\wave.cwpack: missing";
        assert_eq!(hide(line, home), shown);
        assert_eq!(hide(line, r"C:\Users\Ünal Ö\"), shown);
        for no_folder in ["", "a", r"C:\"] {
            assert_eq!(hide(line, no_folder), line);
        }
        assert_eq!(hide(r"no C:\Users\Anna, C:\Users\Ann.", r"C:\Users\Ann"), r"no C:\Users\Anna, %USERPROFILE%.");
        assert_eq!(hide("shutting down", home), "shutting down");
    }
}
