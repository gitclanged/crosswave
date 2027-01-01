//! Measurements for `--stats`. Without it, each mark costs one comparison.
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::FILETIME,
    System::{ProcessStatus::*, Threading::*},
};

pub struct Stats {
    start: Instant,
    cpu: u64,
    pub frames: u32,
}

/// What the drawing thread does between two images.
#[derive(Clone, Copy, Debug)]
#[repr(usize)]
pub enum Part {
    /// For a display to take the next image.
    Waiting,
    Messages,
    Files,
    Power,
    Displays,
    Windows,
    Sound,
    Motion,
    Picture,
    Present,
}

const PARTS: [Part; 10] = [
    Part::Waiting,
    Part::Messages,
    Part::Files,
    Part::Power,
    Part::Displays,
    Part::Windows,
    Part::Sound,
    Part::Motion,
    Part::Picture,
    Part::Present,
];

type Times = [Duration; PARTS.len()];

#[derive(Clone, Default)]
struct Track {
    last: Option<(Instant, Times)>,
    images: u32,
    late: u32,
    longest: (Duration, Times),
    /// The sum over all late images.
    blame: Times,
    /// Refreshes and images according to Windows: at the last report and now.
    seen: [Option<(u32, u32)>; 2],
}

struct Meter {
    last: Instant,
    spent: Times,
    tracks: Vec<Track>,
}

thread_local! {
    static METER: RefCell<Option<Meter>> = const { RefCell::new(None) };
}

/// Books the time since the last mark.
pub fn mark(part: Part) {
    METER.with_borrow_mut(|meter| {
        if let Some(meter) = meter {
            let now = Instant::now();
            meter.spent[part as usize] += now - meter.last;
            meter.last = now;
        }
    });
}

/// Notes that the display with this number got an image. `seen` asks Windows what it has shown.
pub fn shown(display: usize, hz: u32, seen: impl FnOnce() -> Option<(u32, u32)>) {
    mark(Part::Present);
    METER.with_borrow_mut(|meter| {
        let Some(meter) = meter else { return };
        if meter.tracks.len() <= display {
            meter.tracks.resize_with(display + 1, Track::default);
        }
        let track = &mut meter.tracks[display];
        track.images += 1;
        track.seen[1] = seen();
        let Some((last, before)) = track.last.replace((meter.last, meter.spent)) else { return };
        let gap = meter.last - last;
        let parts = std::array::from_fn(|i| meter.spent[i] - before[i]);
        if gap.as_secs_f64() * f64::from(hz) > 1.6 {
            track.late += 1;
            track.blame.iter_mut().zip(parts).for_each(|(sum, part)| *sum += part);
        }
        if gap > track.longest.0 {
            track.longest = (gap, parts);
        }
    });
}

fn report_displays() {
    let list = |times: &Times| {
        let mut parts: Vec<_> = PARTS.iter().zip(times).filter(|(_, time)| time.as_micros() >= 50).collect();
        parts.sort_by_key(|(_, time)| std::cmp::Reverse(**time));
        let text: Vec<_> = parts.iter().map(|(p, time)| format!("{p:?} {:.2}", time.as_secs_f64() * 1e3)).collect();
        text.join(", ")
    };
    METER.with_borrow_mut(|meter| {
        for (i, track) in meter.iter_mut().flat_map(|m| m.tracks.iter_mut().enumerate()) {
            if track.images > 0 {
                if let [Some((refresh, image)), Some((refreshes, images))] = track.seen {
                    let (refreshes, images) = (refreshes.wrapping_sub(refresh), images.wrapping_sub(image));
                    crate::log!("display {i}: {images} images shown in {refreshes} refreshes");
                }
                crate::log!(
                    "display {i}: {} images, {} late [{}], longest {:.2} ms [{}]",
                    track.images,
                    track.late,
                    list(&track.blame),
                    track.longest.0.as_secs_f64() * 1e3,
                    list(&track.longest.1)
                );
            }
            *track = Track { last: track.last, seen: [track.seen[1], None], ..Track::default() };
        }
    });
}

fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

fn cpu() -> windows::core::Result<u64> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: Current-process pseudo-handle and four distinct output slots.
    unsafe {
        GetProcessTimes(GetCurrentProcess(), &mut start, &mut end, &mut kernel, &mut user)?;
    }
    Ok(ticks(kernel) + ticks(user))
}

impl Stats {
    pub fn new() -> windows::core::Result<Self> {
        METER.set(Some(Meter { last: Instant::now(), spent: Times::default(), tracks: Vec::new() }));
        Ok(Self { start: Instant::now(), cpu: cpu()?, frames: 0 })
    }

    pub fn report(&mut self) -> windows::core::Result<()> {
        let elapsed = self.start.elapsed().as_secs_f64();
        let total = cpu()?;
        let ms = total.saturating_sub(self.cpu) as f64 / 10000.;
        let mut memory =
            PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        // SAFETY: EX extends PROCESS_MEMORY_COUNTERS, cb specifies full size.
        unsafe {
            GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut memory).cast(), memory.cb)?;
        }
        let frames = f64::from(self.frames);
        let per_frame = if self.frames == 0 { 0. } else { ms / frames };
        crate::log!(
            "{:.2} fps, {:.3} ms CPU/frame, {:.2} ms CPU, {:.2} MiB private",
            frames / elapsed,
            per_frame,
            ms,
            memory.PrivateUsage as f64 / 1048576.
        );
        report_displays();
        self.start = Instant::now();
        self.cpu = total;
        self.frames = 0;
        Ok(())
    }
}
