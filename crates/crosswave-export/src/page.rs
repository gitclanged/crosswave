//! The page of the wallpaper, which the programs carry in a compressed form. `cargo xtask` puts it together.

use crate::Problem;
use windows::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_DATA},
        Storage::Compression::*,
    },
    core::{Error, Result},
};

static EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/page"));

/// What is the same for everyone. None of it comes from Sony.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// `index.html`
    pub document: Vec<u8>,
    /// `crosswave.js`
    pub script: Vec<u8>,
    /// The scene as WebAssembly.
    pub module: Vec<u8>,
}

impl Page {
    /// The page in this program. A plain `cargo build` leaves it out.
    pub fn embedded() -> std::result::Result<Self, Problem> {
        Self::unpack(EMBEDDED).ok_or_else(|| {
            let message = "This development build cannot make the wallpaper. Use a released version.";
            Problem::new(message, "Build it with `cargo xtask dist`.")
        })
    }

    /// For the programs to carry.
    pub fn pack(&self) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        for part in [&self.document, &self.script, &self.module] {
            all.extend((part.len() as u32).to_le_bytes());
            all.extend(part);
        }
        squeeze(&all)
    }

    fn unpack(packed: &[u8]) -> Option<Self> {
        if packed.is_empty() {
            return None;
        }
        let all = expand(packed).ok()?;
        let mut rest = all.as_slice();
        let mut take = || {
            let (length, tail) = rest.split_first_chunk::<4>()?;
            let (part, tail) = tail.split_at_checked(u32::from_le_bytes(*length) as usize)?;
            rest = tail;
            Some(part.to_vec())
        };
        Some(Self { document: take()?, script: take()?, module: take()? })
    }
}

/// Calls something that first says how much room it needs, and then uses it.
fn fill(mut call: impl FnMut(Option<*mut core::ffi::c_void>, usize, &mut usize) -> Result<()>) -> Result<Vec<u8>> {
    let mut size = 0;
    match call(None, 0, &mut size) {
        Err(e) if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
        Err(e) => return Err(e),
        Ok(()) => return Err(Error::from_hresult(ERROR_INVALID_DATA.to_hresult())),
    }
    let mut out = vec![0; size];
    call(Some(out.as_mut_ptr().cast()), out.len(), &mut size)?;
    out.truncate(size);
    Ok(out)
}

/// Windows has had LZMS since version 8. It is better than zlib at programs, and costs us next to nothing.
fn squeeze(data: &[u8]) -> Result<Vec<u8>> {
    let mut handle = COMPRESSOR_HANDLE::default();
    // SAFETY: The handle is ours until it is closed here. Each size describes the buffer next to it.
    unsafe {
        CreateCompressor(COMPRESS_ALGORITHM_LZMS, None, &mut handle)?;
        let out = fill(|room, size, used| Compress(handle, Some(data.as_ptr().cast()), data.len(), room, size, used));
        CloseCompressor(handle)?;
        out
    }
}

fn expand(data: &[u8]) -> Result<Vec<u8>> {
    let mut handle = DECOMPRESSOR_HANDLE::default();
    // SAFETY: As above.
    unsafe {
        CreateDecompressor(COMPRESS_ALGORITHM_LZMS, None, &mut handle)?;
        let out =
            fill(|room, size, used| Decompress(handle, Some(data.as_ptr().cast()), data.len(), room, size, Some(used)));
        CloseDecompressor(handle)?;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_survives_the_program_that_carries_it() {
        let page = Page { document: b"<html>".repeat(99), script: Vec::new(), module: (0..=255).collect() };
        let packed = page.pack().unwrap();
        assert!(packed.len() < 500, "{}", packed.len());
        assert_eq!(Page::unpack(&packed), Some(page));
        assert_eq!(Page::unpack(&packed[..packed.len() - 9]), None);
        assert_eq!(Page::unpack(b"not compressed"), None);
        assert_eq!(Page::unpack(b""), None);
    }

    #[test]
    fn a_page_in_this_program_names_no_folder_of_the_pc_that_built_it() {
        let page = match Page::embedded() {
            Ok(page) => page,
            Err(problem) => {
                assert!(EMBEDDED.is_empty() && problem.message.contains("development build"));
                return eprintln!("skipped: built without CROSSWAVE_PAGE");
            }
        };
        assert!(page.module.starts_with(b"\0asm"));
        for part in [&page.document, &page.script, &page.module] {
            let text = String::from_utf8_lossy(part).to_lowercase().replace('\\', "/");
            for private in ["/users/", "/home/", ".cargo/registry", env!("CARGO_MANIFEST_DIR")] {
                assert!(!text.contains(&private.to_lowercase().replace('\\', "/")), "{private}");
            }
        }
    }
}
