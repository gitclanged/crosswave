use crate::{Failure, Result, install::Report};
use crosswave_assets::{Assets, FILE_NAME};
use crosswave_scene::import::{self, Problems};
use std::{fs::File, io::Read, path::Path};

impl From<Problems> for Failure {
    fn from(problem: Problems) -> Self {
        if problem.cancelled { Self::cancelled() } else { Self::new(4, problem.message, problem.details) }
    }
}

pub fn installed(dir: &Path) -> Option<u64> {
    let mut data = Vec::new();
    // Bound input as well as the inflater's output, even if the file grows during the read.
    const LIMIT: u64 = 17 << 20;
    let file = File::open(dir.join(FILE_NAME)).ok()?;
    if file.take(LIMIT + 1).read_to_end(&mut data).ok()? as u64 > LIMIT {
        return None;
    }
    Assets::from_bytes(&data).ok()?;
    Some(data.len() as u64)
}

pub fn build(path: &Path, report: &mut Report) -> Result<Vec<u8>> {
    Ok(import::build(path, &mut |share, label| report((share * 84.) as u8, label))?)
}
