//! End-to-end tests on containers built here. They need no firmware file.

mod common;

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::ops::ControlFlow;

use common::{Flavour, Random, package, qrcc, qrcf, tar, tar_entry, update};
use crosswave_firmware::extract::{
    self, ExtractError, Extracted, LINES_PACKAGE, LINES_QRC, Options, Problem, Progress, Stage,
};
use crosswave_firmware::pup::{Pup, PupError};
use crosswave_firmware::qrc::{Archive, QrcError};
use crosswave_firmware::stream::{StreamError, Window};
use crosswave_firmware::tar::{TarError, TarReader};

const GO: ControlFlow<()> = ControlFlow::Continue(());
const QUICK: Options = Options { check_whole_update: false, try_first: None };

fn run(file: &[u8], options: Options) -> Result<Extracted, ExtractError> {
    extract::system_file(&mut Cursor::new(file), LINES_QRC, options, &mut |_| GO)
}

fn sample_archive() -> Vec<u8> {
    qrcc(&qrcf(&[("LINE1.mnu", b"#MNU_1.0\nSTATE:int:1\n"), ("empty", b""), ("lib/a.fpo", &[7; 16])]))
}

/// An update with three packages, the last of which holds the archive.
fn sample_update() -> Vec<u8> {
    let noise = Random(99).bytes(150_000);
    let first = package(&tar(&[("dev_flash/vsh/etc/noise.bin", &noise)]));
    let second = package(&tar(&[("dev_flash/other", b"text")]));
    let third = package(&tar(&[
        ("dev_flash/vsh/resource/qgl/canyon.qrc", &noise),
        (LINES_QRC, &sample_archive()),
        ("dev_flash/after", &noise),
    ]));
    let files = tar(&[
        ("UNRELATED.pkg", b"ignored"),
        ("dev_flash_000.tar.aa.2026", &first),
        ("dev_flash_001.tar.aa.2026", &second),
        ("dev_flash_013.tar.aa.2026", &third),
    ]);
    update(&[(0x100, b"4.93\n"), (0x101, b"licence"), (0x300, &files)])
}

#[test]
fn extracts_from_a_whole_update() {
    let file = sample_update();
    for check_whole_update in [true, false] {
        for try_first in [None, Some(LINES_PACKAGE), Some("absent")] {
            let found = run(&file, Options { check_whole_update, try_first }).unwrap();
            assert_eq!(found.version, "4.93");
            assert_eq!(found.package, "dev_flash_013.tar.aa.2026");
            assert_eq!(found.bytes, sample_archive());
        }
    }
    let found = extract::lines_qrc(&mut Cursor::new(&file), &mut |_| GO).unwrap();
    let archive = Archive::parse(&found.bytes).unwrap();
    assert_eq!(archive.len(), 3);
}

#[test]
fn reports_progress_and_cancels_anywhere() {
    let file = sample_update();
    let mut seen: Vec<Progress> = Vec::new();
    extract::lines_qrc(&mut Cursor::new(&file), &mut |p| {
        seen.push(p);
        GO
    })
    .unwrap();
    assert!(seen.windows(2).all(|w| w[0].fraction <= w[1].fraction));
    assert_eq!(seen.first().unwrap().stage, Stage::Checking);
    assert_eq!(seen.last().unwrap().stage, Stage::Done);
    assert_eq!(seen.last().unwrap().fraction, 1.0);

    for stop in 0..seen.len() {
        let mut calls = 0;
        let result = extract::lines_qrc(&mut Cursor::new(&file), &mut |_| {
            calls += 1;
            if calls > stop { ControlFlow::Break(()) } else { GO }
        });
        assert_eq!(result.unwrap_err().problem(), Problem::Cancelled);
        assert_eq!(calls, stop + 1, "called again after cancelling");
    }
}

#[test]
fn classifies_bad_files() {
    let file = sample_update();
    let open = |data: &[u8]| Pup::open(&mut Cursor::new(data));
    let problem = |data: &[u8]| run(data, Options::default()).unwrap_err().problem();

    assert!(matches!(open(b""), Err(PupError::NotAPup)));
    assert!(matches!(open(b"<!DOCTYPE html>"), Err(PupError::NotAPup)));
    assert_eq!(problem(b"PK\x03\x04 some other large file"), Problem::NotAPup);
    for len in [8, 47, 48, 200, file.len() / 2, file.len() - 1] {
        assert_eq!(problem(&file[..len]), Problem::Truncated, "{len}");
    }
    match open(&file[..file.len() - 1]) {
        Err(PupError::Truncated { expected, actual }) => {
            assert_eq!((expected, actual + 1), (file.len() as u64, file.len() as u64));
        }
        other => panic!("{other:?}"),
    }
    // Trailing bytes do no harm.
    let mut longer = file.clone();
    longer.extend([0; 100]);
    assert_eq!(open(&longer).unwrap().version, "4.93");

    let flipped = |at: usize| {
        let mut bad = file.clone();
        bad[at] ^= 1;
        bad
    };
    assert_eq!(problem(&flipped(60)), Problem::Damaged);
    assert_eq!(problem(&flipped(file.len() - 2000)), Problem::Damaged);

    let none = update(&[(0x100, b"4.93\n"), (0x300, &tar(&[("dev_flash_0.tar.aa", &package(&tar(&[("a", b"b")])))]))]);
    assert_eq!(problem(&none), Problem::Unsupported);
    assert_eq!(problem(&update(&[(0x100, b"4.93\n")])), Problem::Damaged);
}

#[test]
fn quick_mode_still_checks_the_package_it_uses() {
    let file = sample_update();
    // The last part of the third package comes after the archive, so only the section digest can
    // notice a change there.
    let end = file.len() - 1024 - 512;
    let mut bad = file.clone();
    bad[end - 20_000] ^= 1;
    assert_eq!(run(&bad, QUICK).unwrap_err().problem(), Problem::Damaged);
}

#[test]
fn io_errors_are_not_mistaken_for_damage() {
    struct Failing(Cursor<Vec<u8>>, u64);
    impl Read for Failing {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0.position() >= self.1 {
                return Err(io::Error::other("bad sector"));
            }
            // Short reads are legal and must be handled.
            let n = buf.len().min(777);
            self.0.read(&mut buf[..n])
        }
    }
    impl Seek for Failing {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.0.seek(to)
        }
    }
    let file = sample_update();
    let mut good = Failing(Cursor::new(file.clone()), u64::MAX);
    assert!(extract::lines_qrc(&mut good, &mut |_| GO).is_ok());
    let mut bad = Failing(Cursor::new(file.clone()), file.len() as u64 / 2);
    let error = extract::lines_qrc(&mut bad, &mut |_| GO).unwrap_err();
    assert_eq!(error.problem(), Problem::Io);
}

#[test]
fn truncations_and_flips_never_panic() {
    let file = sample_update();
    let good = sample_archive();
    let mut random = Random(0xfeed_beef);
    for step in 0..150 {
        let len = random.below(file.len());
        assert!(run(&file[..len], QUICK).is_err(), "{len}");

        // Flips the quick path cannot see, in packages it passes over or in other members, leave
        // the result intact. Everything else must be an error.
        let mut bad = file.clone();
        let at = if step % 2 == 0 { random.below(900) } else { random.below(file.len()) };
        bad[at] ^= 1 << random.below(8);
        assert!(run(&bad, Options::default()).map_or(true, |f| f.bytes == good));
        if let Ok(found) = run(&bad, QUICK) {
            assert_eq!(found.bytes, good, "flip at {at} changed the output");
        }
    }
}

/// Like the previous test, but re-signs the update so that damage reaches the inner layers.
#[test]
fn hostile_inner_layers_never_panic() {
    let inner = tar(&[("dev_flash/a", b"xyz"), (LINES_QRC, &sample_archive())]);
    let sealed = package(&inner);
    let mut random = Random(0xabc_def1);
    for _ in 0..3000 {
        let mut package = sealed.clone();
        for _ in 0..=random.below(3) {
            let at = random.below(package.len());
            package[at] = random.next() as u8;
        }
        package.truncate(package.len() - random.below(3) * random.below(package.len() / 2));
        let mut files = tar(&[("dev_flash_0.tar.aa", &package)]);
        if random.below(3) == 0 {
            let at = random.below(512);
            files[at] = random.next() as u8;
        }
        if let Ok(found) = run(&update(&[(0x100, b"1.00"), (0x300, &files)]), QUICK) {
            assert_eq!(found.bytes, sample_archive());
        }
    }
    for _ in 0..3000 {
        let mut inner = inner.clone();
        let at = random.below(inner.len());
        inner[at] = random.next() as u8;
        inner.truncate(inner.len() - random.below(2) * random.below(inner.len()));
        let files = tar(&[("dev_flash_0.tar.aa", &package(&inner))]);
        let _ = run(&update(&[(0x100, b"1.00"), (0x300, &files)]), QUICK);
    }
}

#[test]
fn tar_flavours_and_special_entries() {
    let mut data = Vec::new();
    let long = format!("dev_flash/{}/file", "x".repeat(150));
    tar_entry(&mut data, Flavour::Posix, b'5', "dev_flash/vsh", b"");
    tar_entry(&mut data, Flavour::Posix, b'0', "dev_flash/vsh/a", b"posix");
    tar_entry(&mut data, Flavour::Gnu, b'L', "././@LongLink", long.as_bytes());
    tar_entry(&mut data, Flavour::Gnu, 0, "cut off", &[5; 600]);
    data.extend([0; 1024]);

    let mut reader = Cursor::new(&data);
    let mut archive = TarReader::new(Window::new(&mut reader, 0, data.len() as u64));
    let directory = archive.next_entry().unwrap().unwrap();
    assert!(!directory.is_file);
    let posix = archive.next_entry().unwrap().unwrap();
    assert_eq!((posix.path.as_str(), posix.is_file), ("dev_flash/vsh/a", true));
    assert_eq!(archive.read_content(5).unwrap(), b"posix");
    let gnu = archive.next_entry().unwrap().unwrap();
    assert_eq!((gnu.path, gnu.size), (long, 600));
    assert_eq!(data[gnu.offset as usize..][..600], [5; 600]);
    assert!(matches!(archive.read_content(599), Err(TarError::TooLarge { size: 600, .. })));
    assert_eq!(archive.next_entry().unwrap(), None);
}

#[test]
fn tar_sizes_beyond_the_data_are_errors() {
    let mut data = tar(&[("a", b"abc")]);
    data[124..136].copy_from_slice(b"77777777777\0");
    data[148..156].fill(b' ');
    let sum: u32 = data[..512].iter().map(|&b| u32::from(b)).sum();
    data[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut reader = Cursor::new(&data);
    let mut archive = TarReader::new(Window::new(&mut reader, 0, data.len() as u64));
    archive.next_entry().unwrap();
    assert!(matches!(archive.read_content(u64::MAX), Err(TarError::Stream(StreamError::Ended))));
    assert!(archive.next_entry().is_err());
}

#[test]
fn archive_sizes_are_exact() {
    let files: [(&str, &[u8]); 4] = [("a/b.mnu", b"12345"), ("empty", b""), ("full", &[3; 16]), ("last", &[9; 17])];
    let image = qrcf(&files);
    for data in [image.clone(), qrcc(&image)] {
        let archive = Archive::parse(&data).unwrap();
        assert_eq!(archive.iter().collect::<Vec<_>>(), files);
        assert_eq!(archive.get("full"), Some(&[3; 16][..]));
        assert_eq!(archive.get("absent"), None);
    }
    assert!(Archive::parse(&qrcf(&[])).unwrap().is_empty());
}

#[test]
fn hostile_archives_never_panic() {
    assert_eq!(Archive::parse(b"QRC").unwrap_err(), QrcError::NotAnArchive);
    assert_eq!(Archive::parse(b"QRCC").unwrap_err(), QrcError::Corrupt);
    let mut bomb = sample_archive();
    bomb[4..8].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(Archive::parse(&bomb).unwrap_err(), QrcError::TooLarge);
    bomb[4..8].copy_from_slice(&0x0300_0000u32.to_be_bytes());
    assert_eq!(Archive::parse(&bomb).unwrap_err(), QrcError::Corrupt);

    let image = qrcf(&[("one", b"11"), ("two", b"2222"), ("three", b"")]);
    for len in 0..image.len() {
        let _ = Archive::parse(&image[..len]);
        assert!(Archive::parse(&qrcc(&image)[..len.min(40)]).is_err());
    }
    let mut random = Random(0x5eed);
    for _ in 0..20_000 {
        let mut bad = image.clone();
        for _ in 0..=random.below(4) {
            let at = random.below(bad.len());
            bad[at] = [0, 0xff, random.next() as u8][random.below(3)];
        }
        if let Ok(archive) = Archive::parse(&bad) {
            assert!(archive.iter().map(|(n, d)| n.len() + d.len()).sum::<usize>() < 4096);
        }
    }
}

#[test]
fn files_cannot_share_content_or_waste_time() {
    let content = [1; 64];
    let mut image = qrcf(&[("one.mnu", &content), ("two.mnu", &content)]);
    // The second file's record is the last one before the names. Its offset now points at the first file's content.
    let (tree, size) = (64, 28 + 28 + 2 * 60);
    let offset = tree + size - 60 + 28 + 8;
    assert_eq!(image[offset..offset + 4], 64u32.to_be_bytes());
    image[offset..offset + 4].fill(0);
    image[offset + 7] = 65;
    assert!(Archive::parse(&image).is_err());

    // Half a million nodes whose kind is a text without an end.
    let (nodes, strings) = (500_000, 8 << 20);
    let mut image = vec![0; 64 + nodes * 28 + strings];
    image[..4].copy_from_slice(b"QRCF");
    image[64 + nodes * 28..].fill(b'f');
    for (field, start, length) in [(8, 64, nodes * 28), (16, 64, 0), (24, 64 + nodes * 28, strings), (48, 64, 0)] {
        image[field..field + 4].copy_from_slice(&(start as u32).to_be_bytes());
        image[field + 4..field + 8].copy_from_slice(&(length as u32).to_be_bytes());
    }
    let start = std::time::Instant::now();
    assert!(Archive::parse(&image).unwrap().is_empty());
    assert!(start.elapsed().as_secs() < 5);
}
