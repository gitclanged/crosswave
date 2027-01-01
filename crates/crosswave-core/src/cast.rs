//! Decides what listens to which part of the music, where the user leaves that to "Auto".
//!
//! A part has much to say if it is there and keeps changing. The wave gets the one that leads the song, and the sparkles and
//! the colours get others, as long as these have something to say as well.

use crate::looks::{ALL, AUTO, BASS, HIGH};
use crate::music::Levels;
use crate::settings::Settings;

const PARTS: usize = 3;
const ROLES: usize = 3;

/// How well bass, middle and high notes suit the wave, the sparkles, and the colours and light. There is more going on in
/// the middle of most music, but when the bass is there, it leads.
const SUITS: [[f32; PARTS]; ROLES] = [[2.0, 1.0, 0.55], [0.8, 0.8, 1.3], [0.9, 1.2, 0.7]];
/// Seconds that a choice stays, unless its part falls silent or something more important takes it.
const STAYS: f32 = 8.0;
const SOON: f32 = 1.5;
/// A part falls silent with less than the first share of what the busiest one has to say, and is back with the second. Notes
/// come and go, so one limit alone would be crossed several times a second.
const LITTLE: [f32; 2] = [0.2, 0.4];

#[derive(Clone, Debug)]
pub(crate) struct Cast {
    /// How much bass, middle and high notes have had to say in the last seconds.
    says: [f32; PARTS],
    last: [f32; PARTS],
    quiet: [bool; PARTS],
    /// The part that each role listens to, as in the setting, and for how long.
    parts: [usize; ROLES],
    since: [f32; ROLES],
    /// Seconds without a beat and without sound.
    waiting: f32,
    silent: f32,
}

impl Default for Cast {
    fn default() -> Self {
        Self {
            says: [0.0; PARTS],
            last: [0.0; PARTS],
            quiet: [false; PARTS],
            parts: [ALL; ROLES],
            since: [STAYS; ROLES],
            waiting: 0.0,
            silent: 0.0,
        }
    }
}

fn ranges(settings: &mut Settings) -> [&mut usize; ROLES] {
    [&mut settings.music_wave_range, &mut settings.music_sparkle_range, &mut settings.music_color_range]
}

impl Cast {
    /// `wanted`: what the user or the director has chosen for the three.
    pub fn advance(&mut self, seconds: f32, levels: &Levels, wanted: [usize; ROLES]) {
        if *levels == Levels::default() || seconds <= 0.0 {
            self.silent += seconds;
            if self.silent > 3.0 {
                // Another song.
                *self = Self { parts: self.parts, silent: self.silent, ..Self::default() };
            }
            return;
        }
        self.silent = 0.0;
        self.waiting = if levels.hit > 0.0 { 0.0 } else { self.waiting + seconds };
        self.since.iter_mut().for_each(|since| *since += seconds);
        let now = [levels.bass, levels.mid + 0.3 * levels.riff, levels.treble];
        for ((says, last), now) in self.says.iter_mut().zip(&mut self.last).zip(now) {
            // A note of full strength each second counts as much as one that is always there.
            let rise = (now - *last).max(0.0) / seconds;
            *says += (0.5 * now + 0.5 * rise - *says) * (1.0 - (-seconds / 2.5).exp());
            *last = now;
        }
        let most = self.says.into_iter().fold(0.0, f32::max);
        for (quiet, says) in self.quiet.iter_mut().zip(self.says) {
            *quiet = says < LITTLE[usize::from(*quiet)] * most;
        }
        // A change looks best on a beat, and some music has none.
        if levels.hit > 0.0 || self.waiting > 1.5 {
            self.choose(wanted);
        }
    }

    fn choose(&mut self, wanted: [usize; ROLES]) {
        let most = self.says.into_iter().fold(0.0, f32::max);
        if most < 0.01 {
            return;
        }
        // What the user has chosen for one thing is taken for the others.
        let mut taken = [0; PARTS];
        for part in wanted.into_iter().filter(|part| (BASS..=HIGH).contains(part)) {
            taken[part - 1] += 1;
        }
        for role in 0..ROLES {
            let score = |part: usize| {
                let free = if taken[part - 1] == 0 { 1.0 } else { 0.3 };
                let enough = !self.quiet[part - 1];
                if enough { self.says[part - 1] * SUITS[role][part - 1] * free } else { 0.0 }
            };
            let now = self.parts[role];
            let (best, top) =
                (BASS..=HIGH).map(|part| (part, score(part))).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((ALL, 0.0));
            let held = if now == ALL { 0.0 } else { score(now) };
            let free = now != ALL && taken[now - 1] == 0;
            let stays = if free && held > 0.0 { STAYS } else { SOON };
            if top > 1.3 * held && self.since[role] >= stays {
                (self.parts[role], self.since[role]) = (best, 0.0);
            }
            if wanted[role] == AUTO && self.parts[role] != ALL {
                taken[self.parts[role] - 1] += 1;
            }
        }
    }

    /// Fills in what is on Auto. `strict`: leaves parts alone that say hardly anything, because the user wants just those.
    pub fn direct(&self, settings: &mut Settings, strict: bool) {
        for (range, part) in ranges(settings).into_iter().zip(self.parts) {
            let silent = (BASS..=HIGH).contains(range) && self.quiet[*range - 1];
            if *range == AUTO || (silent && !strict) {
                *range = part;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::looks::MIDDLE;

    /// Seconds of music: notes per second and how loud they are, for bass, middle and high notes.
    fn play(cast: &mut Cast, settings: &Settings, seconds: f32, song: [[f32; 2]; PARTS]) -> [usize; ROLES] {
        let mut settings = settings.clone();
        let wanted = ranges(&mut settings).map(|range| *range);
        let mut changes = 0;
        for i in 0..(seconds * 60.0) as usize {
            let t = i as f32 / 60.0;
            let [bass, mid, treble] =
                song.map(|[pace, loud]| loud * (-(t * pace).fract() / pace.max(0.1) / 0.12).exp());
            let hit = if (t * 2.0).fract() < 2.0 / 60.0 { 1.0 } else { 0.0 };
            let levels = Levels { bass, mid, treble, level: bass.max(mid).max(treble), hit, ..Levels::default() };
            let before = cast.parts;
            cast.advance(1.0 / 60.0, &levels, wanted);
            changes += usize::from(before != cast.parts);
        }
        assert!(changes as f32 <= 2.0 + seconds / 4.0, "{changes}");
        cast.direct(&mut settings, true);
        ranges(&mut settings).map(|range| *range)
    }

    fn auto() -> Settings {
        let [music_wave_range, music_sparkle_range, music_color_range] = [AUTO; ROLES];
        Settings { music_wave_range, music_sparkle_range, music_color_range, ..Settings::default() }
    }

    #[test]
    fn a_band_gives_each_role_a_part_of_its_own() {
        let mut cast = Cast::default();
        let parts = play(&mut cast, &auto(), 12.0, [[2.0, 0.9], [1.0, 0.5], [4.0, 0.4]]);
        assert_eq!(parts, [BASS, HIGH, MIDDLE]);
    }

    #[test]
    fn the_wave_follows_the_part_that_takes_over_and_comes_back() {
        let mut cast = Cast::default();
        assert_eq!(play(&mut cast, &auto(), 12.0, [[2.0, 0.9], [1.0, 0.3], [4.0, 0.2]])[0], BASS);
        assert_eq!(play(&mut cast, &auto(), 12.0, [[2.0, 0.0], [3.0, 0.7], [4.0, 0.3]])[0], MIDDLE);
        assert_eq!(play(&mut cast, &auto(), 20.0, [[2.0, 0.9], [1.0, 0.3], [4.0, 0.2]])[0], BASS);
    }

    #[test]
    fn nothing_listens_to_silence() {
        let mut cast = Cast::default();
        let parts = play(&mut cast, &auto(), 12.0, [[1.0, 0.0], [2.0, 0.8], [1.0, 0.0]]);
        assert_eq!(parts, [MIDDLE; ROLES]);
    }

    #[test]
    fn the_users_own_choices_stay_and_count_as_taken() {
        let mut cast = Cast::default();
        let settings = Settings { music_wave_range: HIGH, ..auto() };
        let [wave, sparkles, colours] = play(&mut cast, &settings, 12.0, [[2.0, 0.8], [2.0, 0.6], [4.0, 0.5]]);
        assert_eq!(wave, HIGH);
        assert!(sparkles != HIGH && colours != HIGH && sparkles != colours, "{sparkles} {colours}");
        // Even if there is nothing to hear.
        let bass = Settings { music_wave_range: BASS, ..auto() };
        assert_eq!(play(&mut cast, &bass, 12.0, [[2.0, 0.0], [2.0, 0.6], [4.0, 0.5]])[0], BASS);
        // The director's choice is only a wish.
        let mut wish = bass.clone();
        cast.direct(&mut wish, false);
        assert!(wish.music_wave_range == MIDDLE || wish.music_wave_range == HIGH);
    }

    #[test]
    fn a_part_near_the_limit_does_not_make_the_directors_choice_flicker() {
        for loud in 1..=12 {
            let mut cast = Cast::default();
            let wish = Settings { music_wave_range: BASS, music_sparkle_range: HIGH, ..auto() };
            let (mut last, mut changes) = (HIGH, 0);
            for i in 0..7200 {
                let t = i as f32 / 60.0;
                let note = |pace: f32, late: f32| (-((t + late) * pace).fract() / pace / 0.1).exp();
                // Hi-hats, each as loud as it likes.
                let hat = 0.05 * loud as f32 * [1.0, 0.3, 0.7, 0.2, 0.9][(t * 3.0) as usize % 5];
                let hit = if (t * 2.0).fract() < 2.0 / 60.0 { 1.0 } else { 0.0 };
                let (bass, mid, treble) = (0.9 * note(2.0, 0.0), 0.6 * note(1.0, 0.2), hat * note(3.0, 0.0));
                let levels = Levels { bass, mid, treble, level: bass, hit, ..Levels::default() };
                cast.advance(1.0 / 60.0, &levels, [BASS, HIGH, AUTO]);
                let mut now = wish.clone();
                cast.direct(&mut now, false);
                assert_eq!(now.music_wave_range, BASS);
                changes += usize::from(now.music_sparkle_range != last);
                last = now.music_sparkle_range;
            }
            assert!(changes <= 4, "{loud}: {changes} changes in two minutes");
        }
    }
}
