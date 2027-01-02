//! What happens around the wave while music plays. It leaves light behind that floats away and fades, beats throw extra
//! ribbons off it, and it may spin. How all of that moves changes with the song.
//!
//! The light is in two textures that take turns: each gets what is left of the other, moved on a little, together with
//! the present wave.

use std::f32::consts::TAU;

use crosswave_core::clock::smoothstep;
use crosswave_core::music::Levels;
use crosswave_core::settings::Settings;

use crate::camera::{self, Placement};
use crate::music::strength;
use crate::pass::Vec4;

/// Seconds until the light has faded to about a third, and the same for the part that still has the wave's colour.
const LASTS: [f32; 2] = [1.1, 0.4];
/// What the wave leaves behind between beats, as a share of what it leaves at the height of one.
const STEADY: f32 = 0.15;
/// Seconds without a beat, and without bass, that make the next beat with bass a drop.
const PAUSE: f32 = 1.5;
const BASSLESS: f32 = 4.0;
/// The longest that one way to move stays.
const CHANGE: f32 = 25.0;
/// As many as the settings allow.
const RIBBONS: usize = 4;
/// Ripples that can be under way at once, and how many widths of the screen each goes in a second.
pub(crate) const RIPPLES: usize = 4;
const TRAVELS: f32 = 1.0;
/// How far a ripple reaches to both sides, in the same measure. Much wider ones only lift the whole wave, and narrow
/// ones tear at it.
const REACH: f32 = 0.28;
/// A riff shakes the end of the wave like that of a rope. Widths of the screen from one link to the next. Nine notes a
/// second are about the most that somebody plays, and then there are three links for each.
const LINK: f32 = 0.04;
pub(crate) const LINKS: usize = 32;
/// How much brighter a strong note of a riff makes the wave where it is.
const GLINT: f32 = 0.9;
/// Vectors that `Show::moves` returns.
pub(crate) const MOVES: usize = 5 + 3 * LINKS / 4;
/// Seconds between two extra ribbons, unless there is a drop.
const APART: f32 = 2.5;

/// A way to move, in heights of the picture or in radians per second. The second number of each pair is what a beat
/// adds. In this order: light away from the wave to both sides, all of it upwards, its growth, its turn, the turn of
/// both halves in opposite directions, and the spin of the wave itself. The three in the middle count for each height
/// of distance from the middle of the wave.
type Flow = [[f32; 2]; 6];

/// In the order of the setting's options, after the automatic choice.
const FLOWS: [Flow; 5] = [
    [[0.035, 0.50], [0.0, 0.0], [0.03, 0.25], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
    [[0.0, 0.10], [0.12, 0.45], [0.03, 0.15], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
    [[0.01, 0.15], [0.0, 0.0], [0.14, 0.80], [0.16, 0.30], [0.0, 0.0], [0.0, 0.0]],
    [[0.02, 0.20], [0.0, 0.0], [0.05, 0.35], [0.0, 0.0], [0.20, 0.80], [0.0, 0.0]],
    [[0.02, 0.30], [0.0, 0.0], [0.06, 0.40], [0.0, 0.0], [0.0, 0.0], [0.24, 1.30]],
];
const SPIN: f32 = FLOWS[4][5][0];

/// The hues of the light, for each of the setting's options: the middle, how far they go to both sides of it, and how often
/// they go all the way around. 0 is red, and a third of the way is green. Most of them avoid yellow and green, which look
/// poisonous behind the wave. The background gives its colour to most of the first.
const PALETTES: [[f32; 3]; 6] =
    [[0.72, 0.20, 0.0], [0.72, 0.20, 0.0], [0.035, 0.055, 0.0], [0.55, 0.06, 0.0], [0.80, 0.08, 0.0], [0.0, 0.0, 1.0]];

/// How size, spread and speed of the sparkles and the shimmer follow the music: seconds to get there and back.
const FOLLOWS: [[f32; 2]; 4] = [[0.05, 0.35], [0.12, 0.9], [0.15, 0.6], [0.06, 0.5]];

/// What the music does to the sparkles that are in the air already, as factors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Swarm {
    pub size: f32,
    /// Added to the variety of sizes.
    pub variety: f32,
    pub spread: f32,
    pub speed: f32,
}

impl Swarm {
    pub const REST: Self = Self { size: 1.0, variety: 0.0, spread: 1.0, speed: 1.0 };
}

/// A ribbon that a beat has thrown off the wave.
#[derive(Clone, Copy, Default)]
struct Ribbon {
    age: f32,
    angle: f32,
    /// Seconds from its first to its last light. 0 for none.
    lives: f32,
    /// Counts all ribbons, and decides where this one goes.
    number: u32,
    /// How far its angle stays away from that of the wave when it has become part of it: a number of half turns.
    home: f32,
}

/// Seconds that one takes to come out of the wave, and to become part of it again.
const LEAVES: f32 = 1.3;
const RETURNS: f32 = 3.0;

impl Ribbon {
    /// How far it is part of the wave, from 0 to 1. `back`: how far all of them are on their way because the music has stopped.
    fn joined(&self, back: f32) -> f32 {
        // One after another.
        let back = 1.4 * back - 0.4 * chance(self.number, 8);
        // Each one also goes home at the end of its own life, in the middle of a song.
        back.max(1.0 - self.age / LEAVES).max(1.0 - (self.lives - self.age) / RETURNS).clamp(0.0, 1.0)
    }
}

/// Seconds that the wave takes to get from upside down into its usual form.
const MORPHS: f32 = 1.6;
/// A turn after which the wave looks the same.
const HALF: f32 = TAU / 2.0;

/// How to draw an extra ribbon.
pub(crate) struct Extra {
    pub placement: Placement,
    /// Only the free part rolls away. The rest already has the twist of the wave.
    roll: f32,
    /// Shares of the three lanes that the wave can show.
    pub voice: [f32; 3],
    /// How bright it is, and how much of it shows.
    pub light: [f32; 2],
    /// How far it is part of the wave, from 0 to 1, and at which of its ends that begins: 1 or -1.
    pub joined: [f32; 2],
    /// Whether its first column and its first row belong to the last ones of the wave.
    pub reversed: [bool; 2],
}

impl Extra {
    /// For `glue/wave.vert.glsl`. `lift`: height of the sound's form. `wave`: where the wave is.
    pub fn own(&self, lift: f32, wave: Placement) -> [Vec4; 4] {
        let [joined, end] = self.joined;
        let [columns, rows] = self.reversed.map(|reversed| f32::from(u8::from(reversed)));
        let [x, y, ..] = wave.shift;
        let [bass, mid, treble] = self.voice;
        [[lift, 1.0, joined, end], [bass, mid, treble, columns], wave.turn, [x, y, rows, self.roll]]
    }
}

#[derive(Clone, Default)]
pub(crate) struct Show {
    /// Seconds until the last light is gone.
    left: f32,
    /// How much of its light the wave leaves behind at the moment.
    leaves: f32,
    time: f32,
    hue: f32,
    heard: Levels,
    /// Seconds since the last beat, and since the last one with bass.
    waiting: f32,
    bassless: f32,
    /// From 0 to 1 while there are beats, and for some seconds after that.
    rhythm: f32,
    /// From 0 to 1 while a song holds its bass back.
    tension: f32,
    /// What the next beat after that sets free, and a slow turn of the light that follows.
    burst: f32,
    turn: f32,
    flow: Flow,
    /// Index of the way to move that `flow` is changing to, and the seconds since then.
    chosen: usize,
    since: f32,
    /// Angle of the wave in radians, and its speed.
    angle: f32,
    /// How much of it still hangs upside down, from 0 to 1, before easing.
    flipped: f32,
    spin: f32,
    backwards: bool,
    /// Beats per second lately, and how hard the music drives the spin: about 0.5 for a ballad, and 2 for a loud dance track.
    tempo: f32,
    drive: f32,
    /// Where the ripples of beats are and how strong they are, and which of them comes next. None has strength 0.
    ripples: [[f32; RIPPLES]; 2],
    next: usize,
    /// The direction in which they run, as in the setting. Another one has to wait until they have faded.
    runs: usize,
    rope: Rope,
    /// How far bass, middle and high notes have got threads for themselves, from 0 to 1.
    open: f32,
    /// How far the wave takes the form of the sound at all, from 0 to 1. Some looks leave it as it is.
    formed: f32,
    /// The same for the extra ribbons.
    ribbons_formed: f32,
    /// In the order of [`FOLLOWS`], each from 0 at rest to about 1.
    follows: [f32; 4],
    ribbons: [Ribbon; RIBBONS],
    spawned: u32,
    quiet: f32,
    /// Seconds without sound, and how far the extra ribbons are on their way back into the wave because of that.
    silent: f32,
    back: f32,
    /// How strong the whole show is. Only settings below 1 count here.
    strength: f32,
    /// Shares of the colours that the light may have, in the order of the setting's options.
    palettes: [f32; PALETTES.len()],
    /// Follows how much the music has to say, so that the ribbons do not vanish at once.
    lit: f32,
}

/// What a riff has done to the end of the wave, and where that is by now.
#[derive(Clone, Default)]
struct Rope {
    /// Newest first: the height of the melody from -1 to 1, how strong a note swings, and where it is in its swing.
    links: [[f32; LINKS]; 3],
    /// The next link, as far as it has got, and its share of one.
    next: [f32; 2],
    share: f32,
    /// Where the swing is now, in radians.
    turn: f32,
    /// The height of the melody in the last seconds. Notes above lift the wave, and notes below lower it.
    home: f32,
}

impl Rope {
    fn rests(&self) -> bool {
        self.links[0] == [0.0; LINKS] && self.links[1] == [0.0; LINKS]
    }

    fn advance(&mut self, seconds: f32, heard: Levels) {
        if heard.riff == 0.0 && self.next == [0.0; 2] && self.rests() {
            *self = Self { home: heard.pitch, ..Self::default() };
            return;
        }
        self.home += (heard.pitch - self.home) * (1.0 - (-seconds * heard.riff / 2.5).exp());
        // Most melodies stay within half an octave, and a chord that stays the same still has its rhythm.
        let melody = heard.riff * (0.6 * (7.0 * (heard.pitch - self.home)).tanh() + 0.5 * heard.pick);
        let note = heard.riff * (0.35 + 0.65 * heard.pick);
        // Low notes have long waves: a fifth of the screen for the lowest, and half of that for each two octaves.
        let turns = TAU * LINK * 5.0 * (2.0 * heard.pitch).exp2();
        let mut left = (seconds * TRAVELS / LINK).min(LINKS as f32);
        while left > 0.0 {
            let part = left.min(1.0 - self.share);
            self.next[0] += melody * part;
            self.next[1] += note * part;
            self.turn += turns * part;
            self.share += part;
            left -= part;
            if self.share >= 1.0 - 1e-5 {
                let clean = |v: f32| if v.abs() < 1e-3 { 0.0 } else { v.clamp(-1.0, 1.0) };
                for (links, next) in self.links.iter_mut().zip([clean(self.next[0]), clean(self.next[1]), self.turn]) {
                    links.rotate_right(1);
                    links[0] = next;
                }
                (self.next, self.share) = ([0.0; 2], 0.0);
            }
        }
        // All by the same number of whole turns, which nobody can see.
        if self.turn > 200.0 * TAU {
            self.turn -= 100.0 * TAU;
            self.links[2].iter_mut().for_each(|turn| *turn -= 100.0 * TAU);
        }
    }
}

impl Show {
    /// `near` is what the sparkles hear. `says` tells how much the music has to say, from 0 to 1.
    /// Returns whether the music drops in this image.
    pub fn advance(&mut self, seconds: f32, heard: Levels, near: Levels, says: f32, settings: &Settings) -> bool {
        if says == 0.0 && self.rests() {
            // The next song begins with a clean slate, and until then this costs nothing.
            *self = Self { chosen: self.chosen, hue: self.hue, spawned: self.spawned, ..Self::default() };
            return false;
        }
        let fade = |lasts: f32| (-seconds / lasts).exp();
        self.heard = heard;
        self.strength = settings.music_strength.min(1.0);
        let pace = if self.left == 0.0 { 1.0 } else { 1.0 - fade(0.7) };
        for (i, share) in self.palettes.iter_mut().enumerate() {
            let wanted = f32::from(u8::from(i == settings.music_afterglow_colors));
            *share += (wanted - *share) * pace;
        }
        self.rhythm *= fade(8.0);
        self.tempo = self.tempo * fade(4.0) + if heard.hit > 0.0 { 0.25 } else { 0.0 };
        let drive = 0.25 + heard.level * (0.5 + 0.5 * self.tempo.min(4.0));
        self.drive += (drive - self.drive) * (1.0 - fade(if drive > self.drive { 0.6 } else { 1.2 }));
        self.leaves = says * (STEADY + (1.0 - STEADY) * heard.beat);
        self.left = if says > 0.0 { 5.0 } else { (self.left - seconds).max(0.0) };
        self.time = (self.time + seconds) % 1000.0;
        self.hue = (self.hue + seconds * says * (0.02 + 0.03 * heard.level)).fract();
        self.burst *= fade(0.45);
        self.turn *= fade(3.0);
        self.since += seconds;
        self.quiet += seconds;
        self.lit += (says - self.lit) * (1.0 - fade(if says > self.lit { 0.3 } else { 0.8 }));
        let turning = self.runs != settings.music_ripple_way;
        let [places, strengths] = &mut self.ripples;
        for (place, strength) in places.iter_mut().zip(strengths.iter_mut()) {
            *place += seconds * TRAVELS;
            if turning {
                *strength = (*strength * fade(0.25) - 0.1 * seconds).max(0.0);
            }
            if *place > 0.5 + REACH {
                *strength = 0.0;
            }
        }
        if turning {
            for link in self.rope.links[..2].as_flattened_mut() {
                *link *= fade(0.15);
                *link = if link.abs() < 1e-3 { 0.0 } else { *link };
            }
        }
        if turning && *strengths == [0.0; RIPPLES] && self.rope.rests() {
            self.runs = settings.music_ripple_way;
        }
        let sings = !turning && matches!(settings.music_wave_range, 0 | 2);
        let hears = Levels { riff: if sings { heard.riff } else { 0.0 }, ..heard };
        self.rope.advance(seconds, hears);
        for (share, goal) in [
            (&mut self.open, settings.music_form == 3),
            (&mut self.formed, settings.music_form != 0),
            (&mut self.ribbons_formed, settings.ribbons_sound()),
        ] {
            let goal = f32::from(u8::from(goal));
            *share += (goal - *share).clamp(-seconds / 1.1, seconds / 1.1);
        }
        // The square keeps quiet passages calm.
        let steady = near.level * near.level;
        let wanted = [
            0.3 * steady + 0.8 * near.beat,
            0.4 * steady + 0.6 * near.beat,
            0.5 * steady + 0.5 * near.beat,
            (0.3 * heard.level + 0.9 * heard.treble).min(1.0),
        ];
        for ((now, wanted), [there, back]) in self.follows.iter_mut().zip(wanted).zip(FOLLOWS) {
            *now += (wanted - *now) * (1.0 - fade(if wanted > *now { there } else { back }));
        }
        let most = (settings.music_ribbons as usize).min(RIBBONS);
        let beat = heard.hit > 0.0 && says > 0.0;
        let kick = beat && heard.beat_high < 0.5;
        // Claps may fill a pause before a drop. In a slow song they also come between two kicks, which are no drops.
        let drop = kick && (self.waiting > PAUSE || self.bassless > BASSLESS);
        self.bassless = if kick { 0.0 } else { self.bassless + seconds };
        if beat {
            if self.waiting > 0.1 {
                self.ripple(heard.hit, settings);
            }
            if drop {
                self.burst = 0.4 + 0.6 * self.tension;
                self.backwards = !self.backwards;
                self.turn = if self.backwards { -1.0 } else { 1.0 };
            }
            if drop || self.since > CHANGE {
                (self.chosen, self.since) = ((self.chosen + 1) % FLOWS.len(), 0.0);
            }
            if drop {
                (0..most).for_each(|_| self.spawn(most));
            } else if self.quiet > APART && heard.level > 0.4 {
                self.spawn(most);
            }
            if self.waiting > 0.1 {
                self.rhythm = (self.rhythm + 0.34).min(1.0);
            }
            self.waiting = 0.0;
        } else {
            self.waiting += seconds;
        }
        if self.waiting > 0.6 * PAUSE && heard.level > 0.2 && self.rhythm > 0.3 {
            self.tension = (self.tension + seconds / 3.0).min(1.0);
        } else {
            // Without a beat for a long time, it is just a song without drums.
            self.tension *= fade(if self.waiting > PAUSE { 1.5 } else { 0.3 });
        }
        // They follow the wave while it settles, and are part of it soon after that. Music that goes on throws them off again.
        self.silent = if says > 0.0 { 0.0 } else { self.silent + seconds };
        let back = if self.silent > 0.25 { seconds / (1.4 * settings.music_settle).max(0.8) } else { -seconds / 0.8 };
        self.back = (self.back + back).clamp(0.0, 1.0);
        for (i, ribbon) in self.ribbons.iter_mut().enumerate() {
            // Those that the settings no longer allow end sooner.
            let sooner = if ribbon.lives - ribbon.age > RETURNS { 10.0 } else { 2.5 };
            ribbon.age += seconds * if i < most { 1.0 } else { sooner };
            if ribbon.joined(self.back) == 0.0 {
                ribbon.home = ((ribbon.angle - self.angle) / HALF).round() * HALF;
            }
            if ribbon.age >= ribbon.lives || self.back == 1.0 {
                *ribbon = Ribbon::default();
            }
        }
        let flow = &FLOWS[settings.music_flow.checked_sub(1).unwrap_or(self.chosen).min(FLOWS.len() - 1)];
        let pace = 1.0 - fade(0.7);
        for (now, wanted) in self.flow.as_flattened_mut().iter_mut().zip(flow.as_flattened()) {
            *now += (wanted - *now) * pace;
        }
        self.swing(seconds, says, settings.music_spin);
        drop
    }

    fn spawn(&mut self, most: usize) {
        if let Some(free) = self.ribbons[..most].iter_mut().find(|ribbon| ribbon.lives == 0.0) {
            self.spawned = self.spawned.wrapping_add(1);
            *free = Ribbon {
                age: 0.0,
                angle: self.angle,
                lives: 8.0 + 5.0 * chance(self.spawned, 0),
                number: self.spawned,
                home: 0.0,
            };
            self.quiet = 0.0;
        }
    }

    /// Turns the wave while the way to move says so, and back to the nearest full turn after that.
    fn swing(&mut self, seconds: f32, says: f32, pace: f32) {
        let share = says * self.strength * (self.flow[5][0] / SPIN * (10.0 * pace).min(1.0)).clamp(0.0, 1.0);
        let [steady, beat] = self.flow[5];
        let driven = steady * self.drive + beat * self.drive.min(1.5) * self.heard.beat;
        let speed = pace * ((1.0 - 0.8 * self.tension) * driven + 0.8 * share * self.burst);
        let wanted = says * self.strength * if self.backwards { -speed } else { speed };
        self.spin += (wanted - self.spin) * (1.0 - (-seconds / 0.12).exp());
        let back = (1.0 - share) * (1.0 - (-seconds / 0.7).exp());
        let turned = |angle: f32, round: f32| {
            let whole = round * (angle / round).round();
            (whole, (angle - whole) * (1.0 - back))
        };
        self.angle = turned(self.angle + seconds * self.spin, TAU).1;
        self.flipped = (self.flipped - seconds / MORPHS).max(0.0);
        if share < 0.5 && self.angle.abs() > 0.5 * HALF {
            // It does not turn all the way back. Half a turn away it is the same cloth upside down, and the rest is a change
            // of its form.
            let half = HALF.copysign(self.angle);
            self.angle -= half;
            self.flipped = 1.0 - self.flipped;
            self.ribbons.iter_mut().for_each(|ribbon| ribbon.home += half);
        }
        for ribbon in &mut self.ribbons {
            // Farther away things turn more slowly.
            let pace = 1.0 - 0.3 * smoothstep(ribbon.age / 4.0) * chance(ribbon.number, 5);
            // Upside down is as good as upright for them.
            let (half_turns, rest) = turned(ribbon.angle + seconds * self.spin * pace, HALF);
            ribbon.angle = (half_turns + rest) % TAU;
        }
        if share < 0.01 && self.angle.abs() < 0.0005 {
            (self.angle, self.spin) = (0.0, 0.0);
        }
    }

    /// Whether the picture needs the light that the wave has left behind.
    pub fn leaves_light(&self, settings: &Settings) -> bool {
        let shows = strength(settings.music_afterglow, settings) + strength(settings.music_shimmer, settings);
        self.left > 0.0 && shows > 0.0
    }

    /// Whether the wave has its usual place and form and is alone.
    pub fn rests(&self) -> bool {
        let alone = self.ribbons.iter().all(|ribbon| ribbon.lives == 0.0);
        self.left == 0.0 && self.angle == 0.0 && self.flipped == 0.0 && alone
    }

    /// Whether everything is back to normal.
    pub fn is_over(&self) -> bool {
        self.left == 0.0
    }

    pub fn swarm(&self, settings: &Settings) -> Swarm {
        let [size, spread, speed, _] = self.follows;
        let size = size * strength(settings.music_sizes, settings);
        Swarm {
            size: 1.0 + 0.7 * size,
            variety: 0.35 * size,
            spread: 1.0 + 0.8 * spread * strength(settings.music_spread, settings),
            speed: 1.0 + 1.2 * speed * strength(settings.music_speed, settings),
        }
    }

    /// Radians against the clock.
    pub fn angle(&self) -> f32 {
        self.angle
    }

    /// How far the wave lies, from 0 to 1. Sparkles bounce up and down, which only suits a wave that does.
    pub fn level(&self) -> f32 {
        self.angle.cos().powi(2)
    }

    /// How much of the wave still hangs upside down, from 0 to 1.
    pub fn flipped(&self) -> f32 {
        smoothstep(self.flipped)
    }

    /// How far bass, middle and high notes have got threads for themselves, from 0 to 1.
    pub fn open(&self) -> f32 {
        smoothstep(self.open)
    }

    /// How far the wave and the extra ribbons may take the form of the sound, from 0 to 1.
    pub fn formed(&self) -> [f32; 2] {
        [self.formed, self.ribbons_formed].map(smoothstep)
    }

    /// For `glue/wave.vert.glsl`: how much of a wave with this middle height still hangs upside down, and where it turns.
    pub fn flips(&self, middle: f32) -> [f32; 2] {
        let flipped = self.flipped();
        [flipped, if flipped > 0.0 { middle } else { 0.0 }]
    }

    /// Starts the ripple of a beat, unless the last one has hardly begun. It is never cut off, so it may have to wait.
    fn ripple(&mut self, strength: f32, settings: &Settings) {
        // From the middle, or from outside the picture, where nobody sees it begin.
        let start = if self.runs == 2 { -0.15 } else { -0.5 - 0.7 * REACH };
        let [places, strengths] = &mut self.ripples;
        let last = (self.next + RIPPLES - 1) % RIPPLES;
        let far = strengths[last] == 0.0 || places[last] > start + 0.3 * TRAVELS;
        if self.runs == settings.music_ripple_way && far && strengths[self.next] == 0.0 {
            (places[self.next], strengths[self.next]) = (start, strength);
            self.next = (self.next + 1) % RIPPLES;
        }
    }

    /// For `glue/wave.vert.glsl`: where the ripples are and how strong, which way they run, how far each reaches and how
    /// much of it parts the cloth. Then the same for the rope, and its links. `plain`: how much of the wave still looks
    /// like the console's.
    pub fn moves(&self, plain: f32, settings: &Settings) -> [Vec4; MOVES] {
        let mut moves = [[0.0; 4]; MOVES];
        let wave = self.lit * strength(settings.music_wave, settings);
        let [along, out] = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0]][self.runs.min(2)];
        let [places, strengths] = self.ripples;
        if wave * settings.music_ripples > 0.0 && strengths != [0.0; RIPPLES] {
            let seen = |i: usize| {
                let from_start = smoothstep((places[i] + if out > 0.0 { 0.15 } else { 0.5 + 0.7 * REACH }) / 0.25);
                let to_end = smoothstep((0.5 + REACH - places[i]) / 0.2);
                wave * settings.music_ripples * strengths[i] * from_start * to_end
            };
            moves[..3].copy_from_slice(&[places, std::array::from_fn(seen), [along, out, REACH, 1.0 - plain]]);
        }
        if wave * settings.music_riffs > 0.0 && !self.rope.rests() {
            // The first link comes in from outside the picture. The normal wave stays calm, and sound's shapes have room.
            let first = if out > 0.0 { 1.0 } else { 0.5 / LINK + 1.0 };
            let lifts = (0.17 - 0.11 * plain) * wave * settings.music_riffs;
            [moves[2][0], moves[2][1]] = [along, out];
            moves[3] = [LINK.recip(), first + 1.0 - self.rope.share, lifts, 0.5];
            // Each note is a glint that runs along, and shakes the cloth where it already has the form of the sound.
            (moves[4][0], moves[4][3]) = (1.0 - plain, GLINT * wave * settings.music_riffs.min(2.0));
            for (texel, links) in moves[5..].iter_mut().zip(self.rope.links.as_flattened().as_chunks().0) {
                *texel = *links;
            }
        }
        moves
    }

    /// How far the song holds its breath, from 0 to 1.
    pub fn tension(&self) -> f32 {
        self.tension
    }

    /// How far the parts of a song are apart: closer while it holds its breath, wide after that.
    pub fn opening(&self) -> f32 {
        1.0 - 0.6 * self.tension + 0.6 * self.burst
    }

    /// The extra ribbons for a picture of this shape. `middle`: height of the wave, from -1 to 1.
    pub fn ribbons(&self, aspect: f32, middle: f32) -> impl Iterator<Item = Extra> + '_ {
        let living = || self.ribbons.iter().filter(|ribbon| ribbon.lives > 0.0);
        // Many of them on top of each other would only be white.
        let all: f32 = living().map(|ribbon| self.strength * (1.0 - smoothstep(ribbon.joined(self.back)))).sum();
        let crowd = 1.0 / (1.0 + 0.35 * (all - 1.0).max(0.0));
        living().filter_map(move |ribbon| {
            let chance = |which| chance(ribbon.number, which);
            let Ribbon { age, angle, number, home, .. } = *ribbon;
            let joined = ribbon.joined(self.back);
            let light = crowd * (0.35 + 0.25 * chance(1)) * (0.8 + 0.5 * self.heard.beat);
            // They come out of the wave, one above and one below it in turn, and drift away.
            let side = if number.is_multiple_of(2) { 1.0 } else { -1.0 };
            let away = side * (0.18 + 0.22 * chance(2)) * (1.0 - (-age / 1.6).exp()) + side * 0.008 * age;
            let size = 0.9 - (0.25 + 0.25 * chance(3)) * smoothstep(age / 3.0);
            let lean = side * (0.03 + 0.13 * chance(4)) * smoothstep(age / 4.0);
            // The shader bends it into the wave, which may still be turning. Only the turn has to come from here, because points
            // that go straight to the other side would squeeze it on their way.
            let behind = (angle - self.angle - home + HALF).rem_euclid(TAU) - HALF;
            let angle = self.angle + home + (behind + lean) * (1.0 - smoothstep(joined));
            let mirrored = chance(6) < 0.5;
            let placement = camera::spun(angle, aspect)
                .around([0.0, middle], [0.0, middle + away])
                .after(Placement::stretched(if mirrored { -1.0 } else { 1.0 }, size, middle));
            let upside_down = (home / HALF).round() as i32 % 2 != 0;
            let voice = [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]][number as usize % 3];
            let end = if chance(7) < 0.5 { -1.0 } else { 1.0 };
            (joined < 1.0 && self.strength > 0.001).then_some(Extra {
                placement,
                roll: side * (0.8 + 1.8 * chance(8)) * smoothstep(age / 3.),
                voice,
                light: [light, self.strength],
                joined: [joined, end],
                reversed: [mirrored != upside_down, upside_down],
            })
        })
    }

    /// For `glue/afterglow.frag.glsl`. `age`: seconds since the other texture was drawn, if it was. `aspect`: width of
    /// the picture by its height. `middle`: place of the wave, from 0 to 1 to the right and up. `up`: the direction away
    /// from the wave, in heights of the picture.
    pub fn light(&self, age: Option<f32>, aspect: f32, middle: [f32; 2], up: [f32; 2]) -> [Vec4; 5] {
        // While the tension rises, the light stays where it is and lasts longer.
        let longer = 1.0 + 2.0 * self.tension;
        let [old, young] = LASTS.map(|lasts| age.map_or(0.0, |age| (-age / (lasts * longer)).exp()));
        let seconds = age.unwrap_or(0.0).min(0.1);
        let free = 1.0 - self.tension;
        let [apart, rise, grow, turn, wings, _] =
            self.flow.map(|[steady, beat]| free * (steady + beat * self.heard.beat));
        [
            [seconds, old, young, self.leaves],
            [middle[0], middle[1], aspect, self.time],
            [apart + 0.55 * self.burst, rise, grow + 0.45 * self.burst, turn + 0.22 * self.turn],
            [wings, 0.012 * (0.5 + self.heard.mid), 0.02 * seconds, 0.0],
            [up[0], up[1], 0.0, 0.0],
        ]
    }

    /// For `glue/picture.frag.glsl`: colours of old light on the left and on the right, and in the last numbers how much
    /// of it all shows and how much the background colours it. Then how strong the shimmer is, and where its colours are.
    /// `tints`: the same colours of the wave.
    pub fn colours(&self, tints: &[Vec4], settings: &Settings, cover: Option<&crate::colors::Cover>) -> [Vec4; 3] {
        let amount = cover.map_or(0.0, |art| art.amount());
        let places = [self.hue, (self.hue + 0.22).fract()];
        let (dyes, dip) = cover.map_or(([[0.0; 3]; 2], 0.0), |art| art.afterglow(places));
        let colour = |side: usize, last: f32| {
            let bright = tints[side][..3].iter().sum::<f32>() / 3.0;
            let place = places[side];
            let [r, g, b] = [0, 1, 2].map(|i| {
                let third = i as f32 / 3.0;
                let pure = |[middle, range, around]: [f32; 3]| {
                    let hue = middle - range * (TAU * place).cos() + around * place;
                    0.5 + 0.5 * (TAU * (hue - third)).cos()
                };
                let pure = self.palettes.iter().zip(PALETTES).map(|(share, hues)| share * pure(hues)).sum::<f32>();
                let usual = 0.3 + 1.2 * pure;
                bright * (usual + amount * (0.9 + 0.85 * dyes[side][i] - usual))
            });
            [r, g, b, last]
        };
        let shows = 0.65 * strength(settings.music_afterglow, settings);
        let shimmer = (0.6 * self.follows[3] * strength(settings.music_shimmer, settings)).min(1.0);
        let moves = [shimmer, 6.0 * self.hue, amount, amount * dip];
        [colour(0, shows), colour(1, 0.75 * self.palettes[0] * (1.0 - amount)), moves]
    }
}

/// An even spread of numbers from 0 to 1 over the ribbons, and the same ones each time.
fn chance(number: u32, which: u32) -> f32 {
    (number as f32 * 0.618_034 + which as f32 * 0.754_877 + 0.11 * (number % 7 * which) as f32).fract()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: Levels = Levels {
        bass: 0.8,
        mid: 0.5,
        treble: 0.4,
        level: 0.8,
        beat: 0.0,
        hit: 0.0,
        beat_high: 0.0,
        riff: 0.0,
        pick: 0.0,
        pitch: 0.0,
        harmony: [0.0; 2],
    };

    /// Runs a show with this many beats per second. Calls `look` after each image.
    fn run(show: &mut Show, settings: &Settings, seconds: f32, beats: f32, mut look: impl FnMut(&Show)) {
        for i in 0..(seconds * 60.0) as usize {
            let since = if beats > 0.0 { (i as f32 / 60.0) % beats.recip() } else { 9.0 };
            let hit = if since < 1.0 / 60.0 { 1.0 } else { 0.0 };
            let heard = Levels { beat: (-since / 0.08).exp(), hit, ..LOUD };
            show.advance(1.0 / 60.0, heard, heard, 1.0, settings);
            look(show);
        }
    }

    #[test]
    fn only_bass_that_was_really_gone_makes_a_drop() {
        // Claps fall between kicks that are `pause` seconds apart, `claps` to one kick.
        let drops = |pause: f32, claps: usize| {
            let (mut show, mut drops) = (Show::default(), Vec::new());
            let every = (60.0 * pause) as usize / (claps + 1);
            for i in 1..3000 {
                let high = !(i / every).is_multiple_of(claps + 1);
                let hit = if i % every == 0 { 1.0 } else { 0.0 };
                let heard = Levels { hit, beat_high: f32::from(u8::from(high)), ..LOUD };
                if show.advance(1.0 / 60.0, heard, heard, 1.0, &Settings::default()) {
                    drops.push(i);
                }
            }
            drops.len()
        };
        assert!(drops(0.5, 0) <= 1);
        // Half time at 140 beats a minute, and the long roll before a real one.
        assert!(drops(1.72, 1) <= 1, "{}", drops(1.72, 1));
        assert!(drops(8.0, 31) >= 5);
        assert!(drops(2.5, 0) >= 18);
    }

    #[test]
    fn spinning_ribbons_never_jump() {
        let settings = Settings { music_flow: 5, music_ribbons: 4.0, ..Settings::default() };
        let mut before: Vec<(u32, [f32; 4])> = Vec::new();
        let (mut show, mut turns, mut compared) = (Show::default(), 0, 0);
        let mut last = 0.0;
        run(&mut show, &settings, 60.0, 2.0, |show| {
            turns += usize::from((show.angle - last).abs() > 3.0);
            last = show.angle;
            let now: Vec<_> = show.ribbons.iter().map(|r| (r.number, camera::spun(r.angle, 1.0).turn)).collect();
            for (number, turn) in &now {
                if let Some((_, old)) = before.iter().find(|(old, _)| old == number && *number > 0) {
                    compared += 1;
                    assert!(turn.iter().zip(old).all(|(a, b)| (a - b).abs() < 0.15), "{old:?} {turn:?}");
                }
            }
            before = now;
        });
        assert!(turns > 1 && compared > 1000, "{turns} {compared}");
    }

    /// How far the ripples lift the wave at this place, as `glue/wave.vert.glsl` does it. -0.5 is the left edge.
    fn lifted([places, strengths, [along, out, wide, _], ..]: [Vec4; MOVES], x: f32) -> f32 {
        let way = along * x + out * (x * x + 0.002).sqrt();
        let one = |(place, strength): (f32, f32)| {
            (1.0 - ((way - place) / wide.max(0.01)).powi(2)).max(0.0).powi(3) * strength
        };
        places.into_iter().zip(strengths).map(one).sum()
    }

    #[test]
    fn ripples_run_the_chosen_way_and_never_jump() {
        const PLACES: usize = 21;
        for (way, from, to) in [(0, 0, 20), (1, 20, 0), (2, 10, 20)] {
            for plain in [0.0, 1.0] {
                let mut settings = Settings { music_ripple_way: way, ..Settings::default() };
                // When the first ripple was highest at each place.
                let (mut show, mut peaks, mut frame) = (Show::default(), [(0.0, 0); PLACES], 0);
                let mut last = [0.0; PLACES];
                let mut look = |show: &Show, settings: &Settings, peaks: &mut [(f32, i32); PLACES]| {
                    frame += 1;
                    for (i, last) in last.iter_mut().enumerate() {
                        let now = lifted(show.moves(plain, settings), i as f32 / (PLACES - 1) as f32 - 0.5);
                        assert!((now - *last).abs() < 0.2, "{way} {plain} {i}: {last} {now}");
                        peaks[i] = if now > peaks[i].0 { (now, frame) } else { peaks[i] };
                        *last = now;
                    }
                };
                // The first beat comes before the show is fully there.
                run(&mut show, &settings, 3.5, 0.25, |show| look(show, &settings, &mut [(0.0, 0); PLACES]));
                run(&mut show, &settings, 1.8, 0.5, |show| look(show, &settings, &mut peaks));
                assert!(peaks.iter().all(|(height, _)| *height > 0.3), "{way} {plain} {peaks:?}");
                assert!(peaks[to].1 > peaks[from].1 + 10, "{way} {plain} {peaks:?}");
                for other in [2, 1, 0] {
                    settings.music_ripple_way = other;
                    run(&mut show, &settings, 2.2, 2.0, |show| look(show, &settings, &mut peaks));
                }
            }
        }
    }

    /// How far the riff lifts the wave there, and how steep that is. Checks that the shader stays inside the links.
    fn shaken(moves: &[Vec4; MOVES], x: f32) -> f32 {
        let ([along, out, ..], [scale, first, lifts, _]) = (moves[2], moves[3]);
        if lifts == 0.0 {
            return 0.0;
        }
        let way = (along * x + out * (x * x + 0.002).sqrt()) * scale + first;
        assert!(way >= 1.0 && way < (LINKS - 2) as f32, "{x}: {way}");
        let (i, t) = (way as usize, way.fract());
        let weights =
            [(1.0 - t).powi(3), 4.0 - 6.0 * t * t + 3.0 * t.powi(3), 1.0 + 3.0 * (t + t * t - t.powi(3)), t.powi(3)];
        weights
            .iter()
            .enumerate()
            .map(|(k, weight)| moves[5 + (i + k - 1) / 4][(i + k - 1) % 4] * weight / 6.0 * lifts)
            .sum()
    }

    #[test]
    fn a_riff_runs_through_the_wave_without_jumps_and_leaves_it_at_rest() {
        for (way, fps) in [(0, 60), (1, 144), (2, 60), (0, 24)] {
            let settings = Settings { music_ripple_way: way, ..Settings::default() };
            let (mut show, mut last, mut most) = (Show::default(), [0.0; 9], [0.0_f32; 9]);
            let mut came = [None; 9];
            for i in 0..8 * fps {
                let t = i as f32 / fps as f32;
                // Eight notes a second from the second second on, each higher or lower than the one before.
                let (note, since) = ((t * 8.0) as usize, (t * 8.0).fract() / 8.0);
                let playing = (2.0..5.0).contains(&t);
                let riff = if playing { 1.0 } else { 0.0 };
                let pitch = [0.3, 0.45, 0.35, 0.6][note % 4];
                let heard = Levels { riff, pick: riff * (-since / 0.05).exp(), pitch: riff * pitch, ..LOUD };
                show.advance(1.0 / fps as f32, heard, heard, if t < 6.0 { 1.0 } else { 0.0 }, &settings);
                let moves = show.moves(1.0, &settings);
                for (k, last) in last.iter_mut().enumerate() {
                    let now = shaken(&moves, k as f32 / 8.0 - 0.5);
                    assert!((now - *last).abs() < 1.2 / fps as f32, "{way} {fps} {t} {k}: {last} {now}");
                    if now.abs() > 0.01 && t > 2.0 {
                        came[k].get_or_insert(t);
                    }
                    most[k] = most[k].max(now.abs());
                    *last = now;
                }
            }
            assert!(most.iter().all(|most| (0.02..0.07).contains(most)), "{way} {fps}: {most:?}");
            assert_eq!(show.moves(1.0, &settings)[3], [0.0; 4]);
            let came = came.map(Option::unwrap);
            let (from, to) = [(0, 8), (8, 0), (4, 0)][way];
            assert!(came[from] < 2.2 && came[to] > came[from] + 0.35, "{way} {fps}: {came:?}");
            let none = Settings { music_riffs: 0.0, ..settings };
            assert_eq!(show.moves(1.0, &none)[3], [0.0; 4]);
        }
    }

    #[test]
    fn the_music_sets_the_pace_of_the_spin() {
        let pace = |level: f32, beats: f32, settings: &Settings| {
            let (mut show, mut turned, mut last) = (Show::default(), 0.0, 0.0);
            for i in 0..1200 {
                let since = (i as f32 / 60.0) % beats.recip();
                let hit = if since < 1.0 / 60.0 { level } else { 0.0 };
                let heard = Levels { level, beat: level * (-since / 0.08).exp(), hit, ..Levels::default() };
                show.advance(1.0 / 60.0, heard, heard, 1.0, settings);
                turned += (show.angle - last + HALF).rem_euclid(TAU) - HALF;
                last = show.angle;
            }
            turned.abs() / 20.0
        };
        let settings = Settings { music_flow: 5, ..Settings::default() };
        let [ballad, dance, fast] =
            [(0.3, 1.0), (0.9, 2.1), (0.9, 3.0)].map(|(level, beats)| pace(level, beats, &settings));
        for (factor, turns) in [(0.0, 0.0..0.001), (0.5, 0.45..0.55), (3.0, 2.8..3.2)] {
            let with = pace(0.9, 2.1, &Settings { music_spin: factor, ..settings.clone() });
            assert!(turns.contains(&(with / dance)), "{factor}: {with} {dance}");
        }

        assert!(ballad > 0.05 && dance > 2.5 * ballad && fast > 1.2 * dance && fast < 2.0, "{ballad} {dance} {fast}");
    }

    #[test]
    fn an_upside_down_wave_changes_its_form_instead_of_turning_back() {
        // Two places on opposite corners of the cloth. They swap their roles when it counts as flipped.
        let corners = |show: &Show| {
            let places = [[0.7, 0.1], [-0.6, -0.3]];
            let f = show.flipped();
            let at = |i: usize| {
                let ([x, y], [u, v]) = (places[i], places[1 - i]);
                camera::spun(show.angle, 1.0).place([x + (-u - x) * f, y + (-v - y) * f])
            };
            [at(0), at(1)]
        };
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let (mut most, mut flips) = (0.0_f32, 0);
        for stops in 0..40 {
            let settings = Settings { music_flow: 5, ..Settings::default() };
            let mut show = Show::default();
            run(&mut show, &settings, 4.0 + 0.15 * stops as f32, 2.0, |_| ());
            let (mut last, mut before) = (show.angle, corners(&show));
            let mut turned = 0.0;
            for i in 0..600 {
                show.advance(1.0 / 60.0, Levels::default(), Levels::default(), 0.0, &settings);
                let now = corners(&show);
                let step = (near(now[0], before[0]) + near(now[1], before[1]))
                    .min(near(now[0], before[1]) + near(now[1], before[0]));
                assert!(step < 0.2, "{stops} {i}: {before:?} {now:?}");
                let turn = (show.angle - last + 0.5 * HALF).rem_euclid(HALF) - 0.5 * HALF;
                // The swing of the last beat still runs out.
                turned += if i > 30 { turn.abs() } else { 0.0 };
                flips += usize::from(show.flipped > 0.99);
                (last, before) = (show.angle, now);
            }
            most = most.max(turned);
            assert!(show.angle == 0.0 && show.flipped == 0.0);
        }
        assert!(most <= 0.5 * HALF && flips > 5, "{most} {flips}");
    }

    /// Each extra ribbon by its number: where its four corners are, and how far it is part of the wave.
    fn extras(show: &Show) -> Vec<(u32, [[f32; 2]; 4], f32)> {
        // Opposite corners of a cloth that is not even. The wave has the same ones.
        const CORNERS: [[f32; 2]; 4] = [[-0.9, -0.3], [0.8, -0.2], [-0.7, 0.3], [0.9, 0.1]];
        let living = show.ribbons.iter().filter(|ribbon| ribbon.lives > 0.0);
        let look = |ribbon: &Ribbon| {
            let &Show { angle, flipped, back, strength, heard, .. } = show;
            let mut alone = Show { angle, flipped, back, strength, heard, ..Show::default() };
            alone.ribbons[0] = *ribbon;
            let turned = show.flipped();
            // As in `glue/wave.vert.glsl`.
            let places = |e: Extra| {
                let [joined, end] = e.joined;
                std::array::from_fn(|i| {
                    let [columns, rows] = e.reversed.map(usize::from);
                    let of_wave = i ^ columns ^ (2 * rows);
                    let ([x, y], [u, v]) = (CORNERS[of_wave], CORNERS[3 - of_wave]);
                    let wave = camera::spun(angle, 1.0).place([x + (-u - x) * turned, y + (-v - y) * turned]);
                    let along = (i % 2) as f32;
                    let from_start = 0.85 * if end > 0.0 { along } else { 1.0 - along } + 0.15 * (i / 2) as f32;
                    let shape = smoothstep((1.8 * joined - 0.8 * from_start).clamp(0.0, 1.0) / 0.7);
                    let own = e.placement.place(CORNERS[i]);
                    [0, 1].map(|axis| own[axis] + (wave[axis] - own[axis]) * shape)
                })
            };
            (alone.ribbons(1.0, 0.0).next().map_or([[f32::NAN; 2]; 4], places), ribbon.joined(back))
        };
        living.map(|ribbon| (ribbon.number, look(ribbon).0, look(ribbon).1)).collect()
    }

    #[test]
    fn extra_ribbons_become_part_of_a_spinning_wave_without_a_jump() {
        let (mut compared, mut flips) = (0, 0);
        for stops in 0..40 {
            let settings = Settings { music_flow: 5, music_ribbons: 4.0, ..Settings::default() };
            let mut show = Show::default();
            let mut before: Vec<(u32, [[f32; 2]; 4], f32)> = Vec::new();
            let mut look = |show: &Show| {
                let now = extras(show);
                for (number, places, joined) in &now {
                    let Some((_, old, was)) = before.iter().find(|(other, ..)| other == number) else { continue };
                    let step = places.iter().zip(old).map(|(a, b): (_, &[f32; 2])| (a[0] - b[0]).hypot(a[1] - b[1]));
                    let most = step.fold(0.0, f32::max);
                    // The wave itself turns by up to 0.1 in one image.
                    assert!(most < 0.2, "{stops} {number}: {most} {old:?} {was} {places:?} {joined}");
                    compared += 1;
                }
                before = now;
            };
            run(&mut show, &settings, 4.0 + 0.15 * stops as f32, 2.0, &mut look);
            for _ in 0..400 {
                let last = show.angle;
                show.advance(1.0 / 60.0, Levels::default(), Levels::default(), 0.0, &settings);
                flips += usize::from((show.angle - last).abs() > 2.0);
                look(&show);
            }
            assert!(show.ribbons.iter().all(|ribbon| ribbon.lives == 0.0));
        }
        assert!(compared > 20_000 && flips > 5, "{compared} {flips}");
    }

    #[test]
    fn extra_ribbons_melt_into_the_wave_and_never_vanish_at_once() {
        for (stops, rate) in [(true, 60.0), (false, 60.0), (true, 240.0), (false, 30.0)] {
            let settings = Settings { music_ribbons: 4.0, ..Settings::default() };
            let mut show = Show::default();
            // Beats for eight seconds, and then either nothing or a song that goes on without any.
            let mut before: Vec<(u32, [[f32; 2]; 4], f32)> = Vec::new();
            let mut most = 0;
            for i in 0..(30.0 * rate) as usize {
                let t = i as f32 / rate;
                let heard = match t {
                    ..8.0 => {
                        let hit = if t % 0.5 < 1.0 / rate { 1.0 } else { 0.0 };
                        Levels { beat: (-(t % 0.5) / 0.1).exp(), hit, ..LOUD }
                    }
                    _ if stops => Levels::default(),
                    _ => LOUD,
                };
                show.advance(1.0 / rate, heard, heard, if t < 9.0 || !stops { 1.0 } else { 0.0 }, &settings);
                let now = extras(&show);
                most = most.max(now.len());
                for (number, _, joined) in &before {
                    match now.iter().find(|(other, ..)| other == number) {
                        Some((.., still)) => assert!((joined - still).abs() < 2.5 / rate, "{t}: {joined} {still}"),
                        // Gone, but only after the last of its light.
                        None => assert!(*joined > 1.0 - 2.5 / rate, "{t}: {joined}"),
                    }
                }
                before = now;
            }
            assert!(most > 1 && show.ribbons.iter().all(|ribbon| ribbon.lives == 0.0), "{most}");
        }
    }

    #[test]
    fn notes_of_a_riff_shine_in_every_form_but_do_not_shake_the_normal_wave() {
        let settings = Settings::default();
        let mut show = Show::default();
        let note = |t: f32| Levels { riff: 0.8, pick: (-(t % 0.2) / 0.05).exp(), pitch: 0.4 + 0.1 * t.sin(), ..LOUD };
        // Long enough for the swing to start again from zero several times.
        let mut last: Option<[Vec4; MOVES]> = None;
        for i in 0..60 * 120 {
            let heard = note(i as f32 / 60.0);
            show.advance(1.0 / 60.0, heard, heard, 1.0, &settings);
            let [normal, moves] = [1.0, 0.0].map(|plain| show.moves(plain, &settings));
            if moves[3][2] == 0.0 {
                assert!(i < 10, "{i}");
                continue;
            }
            assert!(normal[4][0] == 0.0 && moves[4][0] == 1.0 && normal[4][3] == moves[4][3] && moves[4][3] <= GLINT);
            assert!(moves.as_flattened().iter().all(|v| v.is_finite() && v.abs() < 2000.0));
            // The same place on the wave keeps its swing, however that is counted.
            let turn = |moves: &[Vec4; MOVES], i: usize| f64::from(moves[25 - 4 + i / 4][i % 4]);
            if let Some(last) = last {
                let moved = usize::from(moves[3][1] > last[3][1]);
                for i in 1..LINKS - 1 {
                    let away = (turn(&moves, i + moved).sin() - turn(&last, i).sin()).abs();
                    assert!(away < 0.01 || i + moved >= LINKS, "{i} {moved}: {away}");
                }
            }
            last = Some(moves);
        }
        run(&mut show, &settings, 12.0, 2.0, |_| {});
        assert_eq!(show.moves(0.0, &settings)[3..5], [[0.0; 4]; 2]);
    }

    #[test]
    fn only_a_song_with_beats_holds_its_breath() {
        let settings = Settings::default();
        let mut show = Show::default();
        run(&mut show, &settings, 30.0, 0.0, |show| assert_eq!(show.tension, 0.0));
        run(&mut show, &settings, 10.0, 2.0, |_| {});
        run(&mut show, &settings, 4.0, 0.0, |_| {});
        assert!(show.tension > 0.7, "{}", show.tension);
        run(&mut show, &settings, 20.0, 0.0, |_| {});
        assert!(show.tension < 0.01, "{}", show.tension);
    }

    #[test]
    fn colours_change_gently() {
        let mut settings = Settings::default();
        let mut show = Show::default();
        let mut last = None;
        for colours in [0, 1, 2, 5, 0] {
            settings.music_afterglow_colors = colours;
            run(&mut show, &settings, 4.0, 2.0, |show| {
                let now = show.colours(&[[1.0; 4]; 2], &settings, None)[1];
                let near = |last: Vec4| last.iter().zip(now).all(|(last, now)| (last - now).abs() < 0.05);
                assert!(last.is_none_or(near), "{last:?} {now:?}");
                last = Some(now);
            });
            assert!((last.unwrap()[3] - if colours == 0 { 0.75 } else { 0.0 }).abs() < 0.01);
        }
    }
}
