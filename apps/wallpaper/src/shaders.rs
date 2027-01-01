//! Compiles the scene's HLSL with the compiler that ships with Windows, and keeps the result for the next start.
//!
//! The shaders derive from the user's firmware, so they cannot be compiled when Crosswave is built.

use std::{ffi::c_void, fs, path::Path, ptr::null};

use crosswave_scene::pass::Program;
use windows::{
    Win32::{
        Foundation::FreeLibrary,
        Graphics::Direct3D::ID3DBlob,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{HRESULT, PCSTR, s, w},
};

use crate::Result;

const FILE_NAME: &str = "shaders.bin";
const MAGIC: &[u8; 8] = b"CWSHDR\x01\n";
const OPTIMIZATION_LEVEL3: u32 = 1 << 15;

/// Bytecode of one program.
#[derive(Debug, PartialEq)]
pub struct Bytecode {
    pub vertex: Vec<u8>,
    pub fragment: Vec<u8>,
}

/// Loads the bytecode of `programs` from `folder`, or compiles and stores it.
pub fn load(programs: &[Program], folder: &Path) -> Result<Vec<Bytecode>> {
    let path = folder.join(FILE_NAME);
    let key = hash(programs.iter().flat_map(|p| [p.vertex.as_bytes(), p.fragment.as_bytes()]));
    if let Some(cached) = fs::read(&path).ok().and_then(|file| decode(&file, key, programs.len())) {
        return Ok(cached);
    }
    let started = std::time::Instant::now();
    let compiled = compile_all(programs)?;
    crate::log!("compiled {} programs in {:?}", compiled.len(), started.elapsed());
    // Without the file the next start is slower, nothing else.
    if let Err(e) = fs::write(&path, encode(&compiled, key)) {
        crate::log!("{}: {e}", path.display());
    }
    Ok(compiled)
}

fn encode(programs: &[Bytecode], key: u64) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend(key.to_le_bytes());
    for blob in programs.iter().flat_map(|p| [&p.vertex, &p.fragment]) {
        out.extend((blob.len() as u32).to_le_bytes());
        out.extend(blob);
    }
    out
}

fn decode(file: &[u8], key: u64, count: usize) -> Option<Vec<Bytecode>> {
    let mut rest = file.strip_prefix(MAGIC)?.strip_prefix(&key.to_le_bytes())?;
    let mut blob = || {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let (blob, tail) = tail.split_at_checked(u32::from_le_bytes(*len) as usize)?;
        rest = tail;
        Some(blob.to_vec())
    };
    let programs =
        (0..count).map(|_| Some(Bytecode { vertex: blob()?, fragment: blob()? })).collect::<Option<Vec<_>>>()?;
    rest.is_empty().then_some(programs)
}

/// FNV-1a. It only has to notice that the sources changed.
fn hash<'a>(parts: impl Iterator<Item = &'a [u8]>) -> u64 {
    parts.flatten().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

type D3dCompile = unsafe extern "system" fn(
    source: *const c_void,
    length: usize,
    name: PCSTR,
    defines: *const c_void,
    include: *const c_void,
    entry: PCSTR,
    target: PCSTR,
    flags: u32,
    effect_flags: u32,
    code: *mut Option<ID3DBlob>,
    messages: *mut Option<ID3DBlob>,
) -> HRESULT;

fn compile_all(programs: &[Program]) -> Result<Vec<Bytecode>> {
    // SAFETY: The system's own copy of the compiler, with the signature that its header documents. Every blob is copied
    // and released before the library is.
    unsafe {
        let library = LoadLibraryExW(w!("d3dcompiler_47.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let compiled = GetProcAddress(library, s!("D3DCompile"))
            .ok_or_else(|| "D3DCompile is missing from d3dcompiler_47.dll".into())
            .and_then(|f| {
                let compile = std::mem::transmute::<unsafe extern "system" fn() -> isize, D3dCompile>(f);
                let stage = |p: &Program, source: &str, target| {
                    compile_one(compile, source, target).map_err(|e| format!("shader {}: {e}", p.name))
                };
                // The compiler may run on several threads at once. The first start waits for the slowest program only.
                std::thread::scope(|scope| {
                    let stage = &stage;
                    let work: Vec<_> = programs
                        .iter()
                        .map(|p| {
                            let vertex = scope.spawn(move || stage(p, &p.vertex, s!("vs_5_0")));
                            (vertex, scope.spawn(move || stage(p, &p.fragment, s!("ps_5_0"))))
                        })
                        .collect();
                    let done = |thread: std::thread::ScopedJoinHandle<'_, std::result::Result<Vec<u8>, String>>| {
                        thread.join().unwrap_or_else(|_| Err("the shader compiler stopped".into()))
                    };
                    let compiled = work
                        .into_iter()
                        .map(|(vertex, fragment)| Ok(Bytecode { vertex: done(vertex)?, fragment: done(fragment)? }));
                    compiled.collect()
                })
            });
        FreeLibrary(library)?;
        compiled
    }
}

/// # Safety
///
/// `compile` must be the system's `D3DCompile`.
unsafe fn compile_one(compile: D3dCompile, source: &str, target: PCSTR) -> Result<Vec<u8>> {
    let (mut code, mut messages) = (None, None);
    // SAFETY: The source is valid for its length, and both outputs are live.
    let status = unsafe {
        compile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            null(),
            null(),
            s!("main"),
            target,
            OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            &mut messages,
        )
    };
    // SAFETY: A blob owns as many bytes as it reports.
    let bytes = |blob: &ID3DBlob| unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec()
    };
    match code {
        Some(code) if status.is_ok() => Ok(bytes(&code)),
        _ => Err(match &messages {
            Some(text) => String::from_utf8_lossy(&bytes(text)).trim_end_matches(['\0', '\n']).into(),
            None => status.message().into(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_notices_damage_and_other_sources() {
        let programs = vec![Bytecode { vertex: vec![1, 2, 3], fragment: vec![4] }];
        let file = encode(&programs, 7);
        assert_eq!(decode(&file, 7, 1).as_ref(), Some(&programs));
        assert_eq!(decode(&file, 8, 1), None);
        assert_eq!(decode(&file, 7, 2), None);
        for len in 0..file.len() {
            assert_eq!(decode(&file[..len], 7, 1), None);
        }
        assert_ne!(hash([b"a".as_slice()].into_iter()), hash([b"b".as_slice()].into_iter()));
    }
}
