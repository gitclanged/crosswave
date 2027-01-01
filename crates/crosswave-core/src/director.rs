//! Chooses the visualizer's settings to suit the music, when they are on "Auto".
//!
//! A show is a row of acts. The mood of the music, from calm to wild, decides which of them fit. A new one starts on a
//! beat, best of all when the bass comes back after a pause, and its strengths then follow the mood.

use crate::looks::*;
use crate::music::Levels;
use crate::settings::Settings;

/// Seconds that an act stays at least, usually, and at most.
const STAYS: [f32; 3] = [9.0, 22.0, 32.0];
/// Seconds without a beat, and without bass, that make the next beat with bass a good moment for something new.
const PAUSE: f32 = 1.5;
const BASSLESS: f32 = 4.0;
struct Act {
    /// The moods that it suits, from 0 to 1.
    mood: [f32; 2],
    look: Look,
    /// Degrees that the background's colours move.
    hue: f32,
}

const fn act(
    mood: [f32; 2],
    parts: [usize; 3],
    hears: [usize; 2],
    [ribbons, hue]: [f32; 2],
    strengths: [f32; STRENGTHS],
) -> Act {
    Act { mood, look: look(parts, hears, [1.0, ribbons], strengths), hue }
}

const ACTS: [Act; 10] = [
    act(
        [0.0, 0.45],
        [VOICES, AURORA, BACKGROUND],
        [ALL, MIDDLE],
        [1.0, 0.0],
        [1.3, 0.5, 0.6, 0.5, 0.7, 0.8, 0.6, 1.3, 0.6, 0.75],
    ),
    act(
        [0.45, 1.0],
        [WAVEFORM, SPIN, DRIFT],
        [ALL, BASS],
        [2.0, 14.0],
        [1.2, 1.0, 0.9, 1.6, 1.1, 1.5, 1.4, 0.8, 1.1, 0.4],
    ),
    act(
        [0.3, 0.8],
        [SPECTRUM, RISING, BACKGROUND],
        [ALL, HIGH],
        [2.0, -10.0],
        [1.0, 0.9, 1.3, 1.3, 1.2, 0.8, 0.9, 1.0, 1.1, 0.45],
    ),
    act(
        [0.0, 0.5],
        [WAVEFORM, RISING, DRIFT],
        [MIDDLE, HIGH],
        [2.0, -12.0],
        [1.5, 0.5, 0.9, 0.6, 1.0, 0.6, 0.5, 1.4, 0.6, 0.7],
    ),
    act(
        [0.35, 1.0],
        [WAVEFORM, WINGS, BACKGROUND],
        [ALL, BASS],
        [3.0, 8.0],
        [1.1, 1.0, 0.7, 1.4, 1.4, 1.1, 1.0, 0.8, 1.0, 0.45],
    ),
    act(
        [0.55, 1.0],
        [VOICES, SPIN, VIOLET],
        [ALL, HIGH],
        [3.0, -18.0],
        [1.1, 1.2, 1.4, 2.0, 1.0, 1.8, 1.6, 0.6, 1.3, 0.35],
    ),
    act(
        [0.2, 0.7],
        [VOICES, BLOOM, DRIFT],
        [ALL, BASS],
        [2.0, 10.0],
        [1.2, 0.8, 1.0, 1.0, 1.6, 1.0, 0.7, 1.0, 0.9, 0.5],
    ),
    act(
        [0.5, 1.0],
        [SPECTRUM, BLOOM, DRIFT],
        [BASS, HIGH],
        [4.0, 20.0],
        [1.2, 1.2, 1.2, 2.0, 0.9, 1.6, 1.3, 0.7, 1.3, 0.35],
    ),
    act(
        [0.0, 0.4],
        [WAVEFORM, AURORA, ICE],
        [ALL, ALL],
        [3.0, 6.0],
        [1.4, 0.5, 1.1, 0.5, 1.2, 1.0, 0.5, 1.3, 0.6, 0.75],
    ),
    act(
        [0.6, 1.0],
        [WAVEFORM, BLOOM, EMBERS],
        [BASS, HIGH],
        [4.0, -8.0],
        [1.3, 1.3, 0.8, 2.2, 1.6, 2.0, 1.8, 0.6, 1.4, 0.3],
    ),
];

#[derive(Clone, Debug)]
pub(crate) struct Director {
    /// Loudness from 0 to 1.
    loud: f32,
    /// From 0 for calm to 1 for wild.
    mood: f32,
    /// Beats per second lately.
    beats: f32,
    /// Seconds since the last beat, since the last one with bass and since the last sound, and in this act.
    waiting: f32,
    bassless: f32,
    silent: f32,
    since: f32,
    act: usize,
    strengths: [f32; STRENGTHS],
    hue: f32,
}

impl Default for Director {
    fn default() -> Self {
        Self {
            loud: 0.0,
            mood: 0.3,
            beats: 0.0,
            waiting: 0.0,
            bassless: 0.0,
            silent: 0.0,
            since: 0.0,
            act: 0,
            strengths: ACTS[0].look.strengths,
            hue: 0.0,
        }
    }
}

impl Director {
    /// The loudness, from 0 to 1.
    pub fn hear(&mut self, loud: f32) {
        self.loud = loud;
    }

    pub fn advance(&mut self, seconds: f32, levels: &Levels) {
        let pace = |takes: f32| 1.0 - (-seconds / takes).exp();
        if *levels == Levels::default() {
            self.silent += seconds;
            self.rest(seconds);
            return;
        }
        if self.silent > 3.0 {
            // Another song, or another part of it.
            self.since = self.since.max(STAYS[1]);
        }
        self.silent = 0.0;
        self.since += seconds;
        let starts = levels.hit > 0.0;
        self.beats -= self.beats * pace(4.0);
        let mut drop = false;
        self.bassless += seconds;
        self.waiting += seconds;
        if starts {
            self.beats += 1.0 / 4.0;
            if levels.beat_high < 0.5 {
                // Claps between two slow kicks do not make a pause of them.
                drop = self.waiting > PAUSE || self.bassless > BASSLESS;
                self.bassless = 0.0;
            }
            self.waiting = 0.0;
        }
        let busy = (self.beats / 2.0).min(1.0);
        let wild = 0.55 * busy + 0.25 * levels.level + 0.35 * levels.treble;
        let wild = (wild * (0.5 + 0.5 * self.loud)).min(1.0);
        self.mood += (wild - self.mood) * pace(2.5);
        let [low, high] = ACTS[self.act].mood;
        let fits = (low - 0.1..=high + 0.1).contains(&self.mood);
        let [least, usually, most] = STAYS;
        if (self.since > least && starts && (drop || !fits || self.since > usually)) || self.since > most {
            self.next();
        }
        let act = &ACTS[self.act];
        // Strong parts are stronger than the act itself says, and calm ones weaker. The last number is no strength.
        let mut wanted = act.look.strengths.map(|strength| strength * (0.75 + 0.5 * self.mood));
        wanted[STRENGTHS - 1] = act.look.strengths[STRENGTHS - 1];
        for (now, wanted) in self.strengths.iter_mut().zip(wanted) {
            *now += (wanted - *now) * pace(1.2);
        }
        self.hue += (act.hue - self.hue) * pace(3.0);
    }

    /// Gives the user's own colours back.
    pub fn rest(&mut self, seconds: f32) {
        self.hue *= (-seconds / 0.9).exp();
        if self.hue.abs() < 0.05 {
            self.hue = 0.0;
        }
    }

    fn next(&mut self) {
        // Steps of three visit all ten acts, and neighbours have little in common.
        for step in 1..ACTS.len() {
            let candidate = (self.act + 3 * step) % ACTS.len();
            let [low, high] = ACTS[candidate].mood;
            if (low..=high).contains(&self.mood) {
                self.act = candidate;
                break;
            }
        }
        self.since = 0.0;
    }

    /// Replaces everything that the act decides.
    pub fn direct(&self, settings: &mut Settings) {
        Look { strengths: self.strengths, ..ACTS[self.act].look }.apply(settings);
    }

    /// The colours of the act. They are still on their way out when the user has chosen something else.
    pub fn tint(&self, settings: &mut Settings) {
        settings.hue_shift += self.hue * settings.music_strength.min(1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{DESCRIPTORS, Kind};

    /// Plays levels with this many beats per second. Returns the acts in their order.
    fn play(director: &mut Director, seconds: f32, beats: f32, level: f32) -> Vec<usize> {
        let mut acts = vec![director.act];
        let images = (seconds * 60.0) as usize;
        for i in 0..images {
            let since = if beats > 0.0 { (i as f32 / 60.0) % beats.recip() } else { 1.0 };
            let beat = (-since / 0.08).exp();
            let hit = if since < 1.0 / 60.0 { level } else { 0.0 };
            director.hear(1.0);
            director.advance(1.0 / 60.0, &Levels { level, treble: level, beat, hit, ..Levels::default() });
            if acts.last() != Some(&director.act) {
                acts.push(director.act);
            }
        }
        acts
    }

    #[test]
    fn acts_only_use_what_the_settings_offer() {
        for act in &ACTS {
            let mut settings = Settings::default();
            Look { strengths: act.look.strengths.map(|v| 1.25 * v), ..act.look }.apply(&mut settings);
            for d in DESCRIPTORS.iter().filter(|d| d.key.starts_with("music_")) {
                let value = settings.get(d.key).unwrap();
                if let Kind::Slider { min, max, .. } = d.kind {
                    assert!((min..=max).contains(&value.parse().unwrap()), "{}: {value}", d.key);
                }
            }
        }
    }

    #[test]
    fn every_mood_has_several_acts() {
        for mood in 0..=10 {
            let mood = mood as f32 / 10.0;
            let fit = ACTS.iter().filter(|act| (act.mood[0]..=act.mood[1]).contains(&mood)).count();
            assert!(fit >= 3, "{mood}: {fit}");
        }
    }

    #[test]
    fn the_show_changes_and_suits_the_mood() {
        let mut director = Director::default();
        let calm = play(&mut director, 120.0, 0.0, 0.25);
        assert!(director.mood < 0.35 && calm.len() > 3, "{} {calm:?}", director.mood);
        let wild = play(&mut director, 120.0, 2.1, 0.9);
        assert!(director.mood > 0.7 && wild.len() > 4, "{} {wild:?}", director.mood);
        assert!(wild[2..].iter().all(|act| ACTS[*act].mood[1] == 1.0), "{wild:?}");
        assert!(calm[1..].iter().all(|act| ACTS[*act].mood[0] < 0.35), "{calm:?}");
    }

    #[test]
    fn silence_gives_the_colours_back() {
        let mut director = Director::default();
        play(&mut director, 40.0, 2.0, 0.9);
        assert!(director.hue != 0.0);
        for _ in 0..360 {
            director.advance(1.0 / 60.0, &Levels::default());
        }
        assert_eq!(director.hue, 0.0);
    }
}
