//! One pass over the update for validation, then seek directly to the required package.
use crosswave_assets::{Assets, FILE_NAME};
use crosswave_scene::{Scene, pass::Language};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::Path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    Update(&'static str),
    Space,
    Access,
    Cancelled,
}

impl Issue {
    const WRONG: Self = Self::Update("This isn’t a PS3 update. Choose PS3UPDAT.PUP.");
    const DAMAGED: Self = Self::Update("The update file is damaged. Download a fresh copy from Sony.");
    const INCOMPATIBLE: Self = Self::Update("This update has different wave data. Try PS3 update 4.93.");

    pub fn message(self) -> &'static str {
        match self {
            Self::Update(message) => message,
            Self::Cancelled => "Cancelled.",
            Self::Access => "Access was denied. Copy the file to Downloads and try again.",
            Self::Space => "There isn’t enough free space. Free some storage or choose a local copy.",
        }
    }
}

impl From<io::Error> for Issue {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::Space,
            io::ErrorKind::NotFound => Self::Update("The file is missing. Choose PS3UPDAT.PUP again."),
            io::ErrorKind::PermissionDenied => Self::Access,
            _ => Self::Update("The file couldn’t be read. Check the drive and try again."),
        }
    }
}

type Result<T> = std::result::Result<T, Issue>;
pub type Report<'a> = &'a mut dyn FnMut(i32) -> Result<()>;

/// The UI and the worker serialize these operations. Once the worker has
/// begun the atomic rename, cancellation must not claim the old file won.
#[derive(Default)]
pub struct Progress(i32);

impl Progress {
    pub fn value(&self) -> i32 {
        self.0
    }

    pub fn cancel(&mut self) {
        if self.0 < COMMIT {
            self.0 = -1;
        }
    }

    pub fn report(&mut self, value: i32) -> Result<()> {
        if self.0 < 0 {
            return Err(Issue::Cancelled);
        }
        self.0 = value;
        Ok(())
    }
}

const COMMIT: i32 = 99;

/// A pipe has no trustworthy length. Leave space for the pack, cap the copy
/// even on a large volume, and never allocate according to provider metadata.
pub fn copy_pipe(mut source: impl Read, mut dest: impl Write, free: u64, report: Report<'_>) -> Result<()> {
    let budget = free.checked_sub(20 << 20).ok_or(Issue::Space)?;
    let mut chunk = vec![0; 128 << 10];
    let mut copied = 0;
    loop {
        report(0)?;
        let n = source.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        copied += n as u64;
        if copied > 512 << 20 {
            return Err(Issue::WRONG);
        }
        if copied > budget {
            return Err(Issue::Space);
        }
        dest.write_all(&chunk[..n])?;
    }
}

/// The shared importer, with progress on the scale that the phone's screen shows.
pub fn build(input: &mut (impl Read + Seek), report: Report<'_>) -> Result<Vec<u8>> {
    report(1)?;
    crosswave_scene::import::build_from(input, &"the chosen file", Language::Glsl, &mut |share, _| {
        report(1 + (share * 97.0) as i32).is_ok()
    })
    .map_err(|problems| if problems.cancelled { Issue::Cancelled } else { Issue::Update(problems.message) })
}

pub fn load(path: &Path) -> Result<Scene> {
    Scene::new(&load_assets(path)?, Language::Glsl).map_err(|_| Issue::INCOMPATIBLE)
}

pub fn load_assets(path: &Path) -> Result<Assets> {
    const LIMIT: u64 = 17 << 20;
    let mut bytes = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(Issue::DAMAGED);
    }
    Assets::from_bytes(&bytes).map_err(|_| Issue::DAMAGED)
}

pub fn install(dir: &Path, input: &mut (impl Read + Seek), report: Report<'_>) -> Result<()> {
    let pack = build(input, report)?;
    let temp = dir.join("pack.tmp");
    let result = (|| {
        let mut file = File::create(&temp)?;
        file.write_all(&pack)?;
        file.sync_all()?;
        drop(file);
        report(COMMIT)?;
        fs::rename(&temp, dir.join(FILE_NAME))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn cancellation_only_wins_before_commit() {
        let mut pending = Progress::default();
        pending.report(COMMIT - 1).unwrap();
        pending.cancel();
        assert_eq!(pending.report(COMMIT), Err(Issue::Cancelled));
        let mut committing = Progress::default();
        committing.report(COMMIT).unwrap();
        committing.cancel();
        assert_eq!(committing.value(), COMMIT);
    }

    #[test]
    fn pipes_obey_budget_and_cancellation() {
        let input = vec![0u8; 300_000];
        let mut out = Vec::new();
        assert_eq!(copy_pipe(&input[..], &mut out, 21 << 20, &mut |_| Ok(())), Ok(()));
        assert_eq!(input, out);
        assert_eq!(copy_pipe(&input[..], io::sink(), 20 << 20, &mut |_| Ok(())), Err(Issue::Space));
        assert_eq!(copy_pipe(&input[..], io::sink(), 21 << 20, &mut |_| Err(Issue::Cancelled)), Err(Issue::Cancelled));
    }

    #[test]
    fn wrong_update_and_cancel_are_distinct() {
        let mut bad = Cursor::new(b"other document");
        assert_eq!(build(&mut bad, &mut |_| Ok(())), Err(Issue::WRONG));
        assert_eq!(build(&mut bad, &mut |_| Err(Issue::Cancelled)), Err(Issue::Cancelled));
    }

    #[test]
    fn user_update_builds_a_verified_scene_in_memory() {
        let Some(path) = std::env::var_os("CROSSWAVE_PUP") else {
            eprintln!("Set CROSSWAVE_PUP to test import");
            return;
        };
        let mut last = 0;
        let mut header = Vec::new();
        File::open(&path).unwrap().take(32).read_to_end(&mut header).unwrap();
        let cut_off = build(&mut Cursor::new(&header), &mut |_| Ok(())).unwrap_err();
        assert!(cut_off.message().contains("incomplete"), "{cut_off:?}");
        assert_eq!(
            build(&mut File::open(&path).unwrap(), &mut |n| if n < 3 { Ok(()) } else { Err(Issue::Cancelled) }).err(),
            Some(Issue::Cancelled)
        );
        let pack = build(&mut File::open(path).unwrap(), &mut |progress| {
            assert!(progress >= last);
            last = progress;
            Ok(())
        })
        .unwrap();
        assert!((90..COMMIT).contains(&last), "{last}");
        assert!(Assets::from_bytes(&pack).is_ok());
    }

    #[test]
    fn user_pack_matches_gles_uploads_through_resizes_and_context_loss() {
        use crosswave_core::{clock::LocalTime, settings::Settings};
        use crosswave_scene::pass::{Format, Output, Size, Source};
        let Some(path) = std::env::var_os("CROSSWAVE_PACK") else {
            eprintln!("Set CROSSWAVE_PACK to test the GLES pass list");
            return;
        };
        let mut scene = load(Path::new(&path)).unwrap();
        for t in scene.textures() {
            if let (Size::Fixed(mut w, mut h), Source::Fixed(mips)) = (t.size, &t.source) {
                for mip in mips {
                    assert_eq!(mip.len(), w as usize * h as usize * t.format.bytes_per_pixel());
                    (w, h) = ((w / 2).max(1), (h / 2).max(1));
                }
            }
        }
        for (w, h) in [(1080, 2400), (1840, 1800), (1920, 1080)] {
            let view = crate::viewport::Viewport::new(&Settings::default(), (w, h));
            scene.set_settings(&view.settings);
            scene.forget_textures();
            for _ in 0..5 {
                scene.advance(1.0 / 165.0, LocalTime::new(2027, 1, 1, 9.));
                let frame = view.frame(&mut scene);
                for upload in frame.uploads {
                    let t = &scene.textures()[upload.texture];
                    assert_eq!(t.format, Format::Rgba32F);
                    let (width, height) = view.texture_size(t.size);
                    assert!(upload.data.len().is_multiple_of(width as usize));
                    assert!(upload.data.len() <= (width * height) as usize);
                }
                assert!(matches!(frame.passes.last().unwrap().output, Output::Screen));
                for pass in frame.passes {
                    let p = &scene.programs()[pass.program];
                    assert!(p.vertex.starts_with("#version 300 es") && p.fragment.starts_with("#version 300 es"));
                    assert_eq!(p.textures.len(), pass.textures.len());
                    assert_eq!(p.blocks.iter().map(|b| b.len).sum::<usize>(), pass.uniforms.len());
                    if let Output::Texture(id) = pass.output {
                        assert!(!pass.textures.contains(&id))
                    }
                }
            }
        }
    }
}
