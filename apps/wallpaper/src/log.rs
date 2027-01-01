use std::{
    fs::{File, OpenOptions},
    io::{self, Seek, SeekFrom, Write},
    path::Path,
    sync::{Mutex, OnceLock},
    time::Instant,
};

static LOG: OnceLock<(Instant, Mutex<File>)> = OnceLock::new();

pub fn init(dir: &Path) -> io::Result<()> {
    let file = OpenOptions::new().create(true).write(true).truncate(false).open(dir.join("crosswave.log"))?;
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
        let _ = writeln!(file, "{:10.3} {args}", start.elapsed().as_secs_f64());
    }
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(format_args!($($arg)*)) }
}
