//! Puts the sound back together from what Android's `Visualizer` gives: snapshots of the newest samples, in 8 bits.
//!
//! Two snapshots that follow each other quickly have a part in common. Both got it from the same memory, so it is equal to
//! the last bit and tells exactly where the second one goes on. The result has no gaps, unlike the 20 snapshots a second
//! that Android sends by itself, and the analyser can treat it like any other sound.
use crosswave_core::{
    music::{Analyser, Levels},
    settings::Settings,
};
use crosswave_scene::Scene;

/// The largest snapshot that Android offers.
pub const SNAPSHOT: usize = 1024;
/// How much of the sound stays known, so that a snapshot which begins a little earlier than the last one is recognised too.
const PAST: usize = 2 * SNAPSHOT;
/// Fewer equal samples than this can be a coincidence.
const COMMON: usize = 48;
/// Seconds after which a snapshot is the start of something new.
const APART: f32 = 0.25;
/// A third of a second at 48 kHz, which is more than the analyser keeps.
const RING: usize = 16384;
/// Seconds of silence to pass on. After that the analyser hears nothing at all, and the picture comes to rest as it does
/// on a PC whose sound device sleeps.
const RESTS: f32 = 0.5;
/// Seconds that the memory of the highest sample takes to fade.
const FORGETS: f32 = 60.0;
/// The gain leaves this much room for the next peak.
const ROOM: f32 = 0.95;
/// Android's zero, and the step from there to full scale.
const ZERO: u8 = 128;
const FULL: f32 = 128.0;

#[derive(Default)]
struct Stitcher {
    rate: u32,
    /// The latest samples, oldest first.
    past: Vec<u8>,
    then: u64,
}

impl Stitcher {
    /// How many samples at the end of a snapshot are new. `now`: when it was taken, in nanoseconds.
    fn join(&mut self, snapshot: &[u8], rate: u32, now: u64) -> usize {
        let passed = now.saturating_sub(self.then) as f32 * 1e-9;
        self.then = now;
        let new = if self.rate != rate || self.past.is_empty() || passed > APART {
            self.rate = rate;
            self.past.clear();
            snapshot.len()
        } else {
            let passed = (passed * rate as f32) as usize;
            // Without a common part the clock has to do. What is missing between both stays missing: to fill the gap with
            // silence or with repeated sound gave the analyser more wrong beats than to leave it out.
            self.ahead(snapshot, passed).unwrap_or(passed.min(snapshot.len()))
        };
        self.past.extend_from_slice(&snapshot[snapshot.len() - new..]);
        self.past.drain(..self.past.len().saturating_sub(PAST));
        new
    }

    /// By how many samples a snapshot goes beyond what is known. In a steady tone several places fit. The one that agrees best
    /// with the clock is right, or at least sounds the same.
    fn ahead(&self, snapshot: &[u8], passed: usize) -> Option<usize> {
        let (size, known) = (snapshot.len(), self.past.len());
        // Places are counted by the end of the snapshot, from the oldest known sample.
        let last = (known + size).checked_sub(COMMON).filter(|&last| last >= size)?;
        let fits = |&end: &usize| {
            let first = end - size;
            let common = size.min(known - first);
            snapshot[..common] == self.past[first..first + common]
        };
        let likely = (known + passed).clamp(size, last);
        let (mut before, mut after) = ((size..=likely).rev(), likely + 1..=last);
        let mut places = std::iter::from_fn(|| match [before.next(), after.next()] {
            [None, None] => None,
            pair => Some(pair),
        });
        let end = places.find_map(|pair| pair.into_iter().flatten().find(fits))?;
        Some(end.saturating_sub(known))
    }
}

/// The sound of this process. One listener writes it, and each picture reads it at its own pace.
pub struct Sound {
    stitcher: Stitcher,
    ring: Box<[f32]>,
    written: u64,
    /// When the last snapshot came, in nanoseconds. The app only asks for them while some other app plays.
    asked: u64,
    /// For how long there has been silence.
    silent: f32,
    /// The highest sample lately, and the factor by which the phone's volume has changed it.
    peak: f32,
    volume: f32,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            stitcher: Stitcher::default(),
            ring: vec![0.0; RING].into(),
            written: 0,
            asked: 0,
            silent: RESTS,
            peak: 1.0,
            volume: 1.0,
        }
    }
}

/// How far a picture has listened.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    rate: u32,
    read: u64,
}

impl Sound {
    /// Takes a snapshot of unsigned samples around 128. `now`: when it was taken, in nanoseconds. `volume`: the factor by
    /// which the phone's volume is supposed to have changed them.
    pub fn hear(&mut self, snapshot: &[u8], rate: u32, now: u64, volume: f32) {
        if snapshot.len() > SNAPSHOT || !(8_000..=768_000).contains(&rate) {
            return;
        }
        self.asked = now;
        let new = self.stitcher.join(snapshot, rate, now);
        let new = &snapshot[snapshot.len() - new..];
        let seconds = new.len() as f32 / rate as f32;
        let highest = new.iter().map(|&sample| sample.abs_diff(ZERO)).max().unwrap_or(0);
        self.silent = if highest == 0 { self.silent + seconds } else { 0.0 };
        if self.silent >= RESTS {
            self.silent = RESTS;
            return;
        }
        let gain = self.gain(f32::from(highest) / FULL, seconds, volume) / FULL;
        for &sample in new {
            self.ring[(self.written % RING as u64) as usize] = (f32::from(sample) - f32::from(ZERO)) * gain;
            self.written += 1;
        }
    }

    /// Undoes the phone's volume, or quiet playback would look like quiet music. Many Bluetooth devices set their volume
    /// themselves, and then the samples are as loud as ever. The peaks tell.
    fn gain(&mut self, highest: f32, seconds: f32, volume: f32) -> f32 {
        let volume = if volume.is_finite() { volume.clamp(0.001, 1.0) } else { 1.0 };
        self.peak = highest.max(self.peak * (volume / self.volume) * (-seconds / FORGETS).exp());
        self.volume = volume;
        (1.0 / volume).min(ROOM / self.peak)
    }

    /// Copies what is new to a picture. Its analyser can then take its time without holding up the listener.
    fn take(&self, place: &mut Place, samples: &mut Vec<f32>) {
        samples.clear();
        let rate = self.stitcher.rate;
        if place.rate != rate {
            // A picture that has just appeared, or a new sound device. What was heard before belongs to the past.
            *place = Place { rate, read: self.written };
        }
        let oldest = self.written.saturating_sub(RING as u64);
        samples.extend((place.read.max(oldest)..self.written).map(|i| self.ring[(i % RING as u64) as usize]));
        place.read = self.written;
    }
}

/// What one picture makes of the sound.
#[derive(Default)]
pub struct Ear {
    listens: bool,
    place: Place,
    samples: Vec<f32>,
    analyser: Option<Box<Analyser>>,
    last: Levels,
    /// When the sound was last asked for, and for how long it has not been since.
    asked: u64,
    alone: f32,
}

impl Ear {
    /// Whether this picture has any use for the sound.
    pub fn listens(&self) -> bool {
        self.listens
    }

    /// Called on every change of the settings or the power. Battery saver lets the wave go on, but nobody listens.
    pub fn choose(&mut self, settings: &Settings, saver: bool, scene: &mut Scene) {
        let listens = settings.music_enabled && settings.music_strength > 0.0 && !saver;
        if self.listens && !listens {
            self.close(scene);
        }
        if listens && !self.listens {
            // Another picture may have listened in the meantime.
            self.place = Place::default();
        }
        if !settings.music_enabled {
            self.analyser = None;
        }
        self.listens = listens;
    }

    /// The picture disappears or stands still. Its wave finds back to its usual form when it moves again.
    pub fn close(&mut self, scene: &mut Scene) {
        self.listens = false;
        self.last = Levels::default();
        if let Some(analyser) = &mut self.analyser {
            analyser.pause();
        }
        scene.set_music(Levels::default());
        // Nobody asks the player any more.
        scene.set_playing(false);
    }

    pub fn hear(&mut self, sound: &Sound) {
        sound.take(&mut self.place, &mut self.samples);
        if self.asked != sound.asked {
            (self.asked, self.alone) = (sound.asked, 0.0);
        }
    }

    /// Tells the scene what was heard. Call it once per image, before the scene moves on by the same time.
    pub fn follow(&mut self, seconds: f32, settings: &Settings, scene: &mut Scene) {
        if seconds <= 0.0 {
            return;
        }
        self.alone += seconds;
        scene.set_playing(self.asked > 0 && self.alone < 1.0);
        if self.samples.is_empty() && self.last == Levels::default() && scene.is_calm() {
            // Nothing plays, and the last song has left nothing behind. This is also all that happens without permission.
            return;
        }
        let analyser = self.analyser.get_or_insert_default();
        // The analyser adds up the energy of two speakers, so this one sound has to come from both.
        let both = self.samples.iter().flat_map(|&sample| [sample; 2]);
        analyser.samples(both, self.place.rate, 2);
        self.samples.clear();
        self.last = analyser.follow(seconds, settings);
        scene.set_sound(self.last, analyser);
    }
}

#[cfg(test)]
mod tests;
