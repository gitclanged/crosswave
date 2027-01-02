//! Borrow a document descriptor for the duration of convert(). Java closes it.
use crosswave_gles::import::{self, Issue, Report};
use std::{
    ffi::c_void,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn read(fd: i32, data: *mut c_void, n: usize) -> isize;
    fn lseek64(fd: i32, offset: i64, whence: i32) -> i64;
    fn poll(fds: *mut PollFd, nfds: u32, timeout: i32) -> i32;
}

struct Document(i32);
impl Read for Document {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // SAFETY: Java keeps the descriptor alive. Only the mutable slice is writable.
        let n = unsafe { read(self.0, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as usize) }
    }
}
impl Seek for Document {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let (whence, offset) = match from {
            SeekFrom::Start(n) => (0, i64::try_from(n).map_err(|_| io::ErrorKind::InvalidInput)?),
            SeekFrom::Current(n) => (1, n),
            SeekFrom::End(n) => (2, n),
        };
        // SAFETY: The borrowed descriptor remains open throughout this call.
        let n = unsafe { lseek64(self.0, offset, whence) };
        if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as u64) }
    }
}

struct Pipe(Document);
impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut p = PollFd { fd: self.0.0, events: 1, revents: 0 };
        loop {
            if super::cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            // SAFETY: One live pollfd. Timeout bounds cancellation latency on a stalled pipe.
            let n = unsafe { poll(&mut p, 1, 100) };
            if n > 0 {
                return self.0.read(buf);
            }
            if n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                return Err(io::Error::last_os_error());
            }
        }
    }
}

pub(super) fn convert(fd: i32, dir: &Path, cache: &Path, free: u64, report: Report<'_>) -> Result<(), Issue> {
    if fd < 0 {
        // poll() ignores such a descriptor, so that the pipe below would wait forever.
        return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
    }
    let mut doc = Document(fd);
    if doc.seek(SeekFrom::End(0)).is_ok() {
        return import::install(dir, &mut doc, report);
    }
    let path = cache.join("crosswave.tmp");
    let mut temp = File::options().read(true).write(true).create(true).truncate(true).open(&path)?;
    // Unlink immediately so even process death cannot leave a firmware copy behind.
    fs::remove_file(path)?;
    import::copy_pipe(Pipe(doc), &mut temp, free, report)?;
    import::install(dir, &mut temp, report)
}
