//! Finds the asset pack that was made from the user's firmware file.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use crosswave_assets::{Assets, FILE_NAME};

use crate::Result;

/// Names another pack, for development.
const OVERRIDE: &str = "CROSSWAVE_PACK";

fn read(path: &Path) -> Result<Assets> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Assets::from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))?)
}

/// The user's own choice comes first, then the pack that setup puts next to the program.
pub fn load() -> Result<Assets> {
    if let Some(path) = env::var_os(OVERRIDE) {
        return read(Path::new(&path));
    }
    let own = read(&own_pack()?);
    own.or_else(|first| {
        read(&env::current_exe()?.with_file_name(FILE_NAME)).map_err(|e| format!("{first}; {e}").into())
    })
}

/// Where the app keeps a pack that it made itself. The program's folder may be read-only.
fn own_pack() -> io::Result<PathBuf> {
    Ok(crate::config::folder()?.join(FILE_NAME))
}

/// Keeps a new pack for the next [`load`]. An interrupted save leaves the old one.
pub fn save(pack: &[u8]) -> io::Result<()> {
    let path = own_pack()?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = fs::write(&temporary, pack).and_then(|()| fs::rename(&temporary, &path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}
