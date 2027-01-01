//! A chord sets the hue at one edge. Keep turns unwrapped so the spline can cross red in either direction.

use std::f32::consts::TAU;

use crosswave_core::clock::smoothstep;
use crosswave_core::music::Levels;
use crosswave_core::settings::Settings;

use crate::pass::Vec4;

mod cover;
pub(super) use cover::Cover;

/// Two neighbours at either end leave the spline room to move between samples.
const STEP: f32 = 0.125;
const ACROSS: f32 = 2.5 / STEP;
const LINKS: usize = ACROSS as usize + 4;
const BASE: usize = 6 + LINKS / 4;
pub(super) const UNIFORMS: usize = BASE + CLOUDS.len();
pub(super) const WITH_COVER: usize = UNIFORMS + cover::STOPS;
/// How far each shape blows the colours about like clouds of ink, twists them around the middle, and spreads them from a part of the wave. In
/// the order of the setting's options, after the automatic choice.
const SHAPES: [[f32; 3]; 4] = [[1.0, 0.0, 0.4], [0.6, 1.0, 0.5], [0.55, 0.0, 1.0], [0.15, 0.0, 0.0]];
/// The ones that the automatic choice takes turns with.
const TURNS: [usize; 2] = [0, 2];
/// Each cloud hears one part of the music: 0 is the bass, 2 the high notes. Then its size at rest, how fast it wanders, where it
/// is at first, and whether it pushes the ink away from its middle or draws it in.
const CLOUDS: [(usize, f32, f32, [f32; 2], f32); 5] = [
    (0, 0.62, 0.7, [0.6, 2.2], 1.0),
    (0, 0.50, 0.9, [3.9, 5.3], -1.0),
    (1, 0.42, 1.3, [2.3, 0.4], 1.0),
    (1, 0.38, 1.6, [5.2, 3.5], -1.0),
    (2, 0.33, 2.1, [1.4, 4.4], 1.0),
];
/// Every cloud is back at its start after this many turns of its phase.
const ROUND: f32 = 10.0 * TAU;
/// Seconds that a shape stays before another one may take its place on a beat. A drop brings one sooner.
const STAYS: [f32; 2] = [6.0, 26.0];
/// Seconds between two parts of the wave that new colours come from, and that the way from one to the other takes.
const PARTS: [f32; 2] = [4.0, 2.2];
/// How much of the last two and a half seconds the picture shows: usually so little that nobody sees a new colour arrive, and
/// most of it while a song builds up.
const SHOWS: [f32; 2] = [0.4, 0.75];
/// Seconds of near silence after which a player may say what it likes: somebody has probably turned its sound off. And how many
/// times as long as the music before it a silence may last. The sound of a message is no music, whatever a muted video says.
const WAITS: f32 = 90.0;
const PATIENCE: f32 = 4.0;
/// Start a song without a clear chord in blue.
const BLUE: f32 = 0.61;

/// What the colours follow.
#[derive(Clone, Copy, Default)]
pub(super) struct Heard {
    /// The part of the music that they listen to, and all of it.
    pub part: Levels,
    pub whole: Levels,
    /// Whether the bass has just come back after a pause, and how far a song with beats holds its breath.
    pub drop: bool,
    pub tension: f32,
    /// Whether a player says that a song is still going on.
    pub playing: bool,
}

#[derive(Clone, Default)]
pub(super) struct Colours {
    pub cover: Option<Box<Cover>>,
    chord: f32,
    drift: f32,
    hue: f32,
    links: [f32; LINKS],
    /// Fraction of the way to the next sample.
    phase: f32,
    /// Fade in and out separately from the hue. A pause partway through either can then reverse it.
    fade: f32,
    /// For how long there has been next to nothing to hear, and how much music there was since the colours came.
    quiet: f32,
    played: f32,
    amount: f32,
    richer: f32,
    way: [f32; 2],
    /// The present shape, the one that it changes to, and for how long that has been chosen.
    shape: [f32; 3],
    chosen: usize,
    since: f32,
    /// The parts of the wave that new colours come from, before and now, from 0 to 1. And how far the change has got.
    parts: [f32; 2],
    moved: f32,
    /// Where the ink has flowed to, and the slow swing of the whole picture.
    flow: f32,
    swing: f32,
    /// How far each cloud has wandered and how far the music has blown it up.
    clouds: [[f32; 2]; CLOUDS.len()],
    /// How much is going on, lately and in the last seconds. The difference tells whether a song builds up.
    lately: f32,
    usual: f32,
    builds: f32,
    dark: f32,
    usually_dark: f32,
}

fn shortest(turn: f32) -> f32 {
    turn - turn.round()
}

impl Colours {
    pub fn reset(&mut self) {
        *self = Self { cover: self.cover.take(), ..Self::default() };
    }

    pub fn enabled(settings: &Settings) -> bool {
        settings.music_enabled && settings.music_colors > 0.0 && settings.music_strength > 0.0
    }

    pub fn advance(&mut self, seconds: f32, heard: &Heard, settings: &Settings) {
        let sounds = heard.whole.level > 0.05;
        self.quiet = if sounds { 0.0 } else { self.quiet + seconds };
        // Only a sound begins the colours, but a silent part of a song does not end them.
        if sounds || heard.playing && self.fade > 0.0 && self.quiet < WAITS.min(PATIENCE * self.played) {
            self.build(seconds, heard, settings);
            self.listen(seconds, heard, settings);
            if sounds {
                self.played = (self.played + seconds).min(WAITS);
                self.fade = (self.fade + seconds / 1.2).min(1.0);
            }
        } else {
            // Hold the whole picture still on the way back. Otherwise the last chord would overtake the fade.
            self.fade = (self.fade - seconds / settings.music_settle).max(0.0);
            if self.fade == 0.0 {
                self.reset();
                return;
            }
        }
        self.amount = smoothstep(self.fade) * settings.music_strength.min(1.0) * settings.music_colors.min(1.0);
        self.richer = (settings.music_colors - 1.0).max(0.0);
    }

    /// The shape of the colours and the darkness between them.
    fn build(&mut self, seconds: f32, heard: &Heard, settings: &Settings) {
        let &Heard { part, whole, drop, tension, .. } = heard;
        let pace = |takes: f32| 1.0 - (-seconds / takes).exp();
        let busy = 0.6 * whole.level + 0.5 * whole.treble + 0.3 * whole.beat;
        if self.fade == 0.0 {
            (self.lately, self.usual, self.since) = (busy, busy, 0.0);
            self.shape = SHAPES[settings.music_color_shape.checked_sub(1).unwrap_or(self.chosen)];
            (self.parts, self.moved) = ([0.5; 2], 1.0);
        }
        self.lately += (busy - self.lately) * pace(1.3);
        if self.quiet == 0.0 {
            self.usual += (busy - self.usual) * pace(8.0);
        }
        if drop {
            // This is what the song was building up to.
            self.usual = self.usual.max(busy);
        }
        let builds = smoothstep((self.lately - self.usual - 0.03) / 0.13).max(0.7 * tension);
        self.builds += (builds - self.builds) * pace(if builds > self.builds { 0.8 } else { 1.2 });

        self.since += seconds;
        let [least, most] = STAYS;
        // Music without beats changes them too, only later.
        let (beat, patience) = (whole.hit > 0.0, 2.5);
        if (drop && self.since > least) || (beat && self.since > most) || self.since > patience * most {
            let now = TURNS.iter().position(|&shape| shape == self.chosen).unwrap_or(0);
            (self.chosen, self.since) = (TURNS[(now + 1) % TURNS.len()], 0.0);
        }
        let wanted = SHAPES[settings.music_color_shape.checked_sub(1).unwrap_or(self.chosen)];
        for (now, wanted) in self.shape.iter_mut().zip(wanted) {
            *now += (wanted - *now) * pace(1.6);
        }
        // While everybody watches the colours sweep across, they keep their place.
        let [stays, takes] = PARTS;
        let due = if drop { 1.0 } else { stays / takes * if beat { 1.0 } else { patience } };
        if self.moved >= due && (drop || self.builds < 0.3) {
            // Never near the last ones.
            let [_, last] = self.parts;
            (self.parts, self.moved) = ([last, (last + 0.618_034).fract()], 0.0);
        }
        self.moved += seconds / takes;
        // Beats stir the ink.
        self.flow = (self.flow + seconds * (0.07 + 0.16 * whole.level + 0.35 * whole.beat)) % TAU;
        self.swing = (self.swing + seconds * (0.05 + 0.1 * whole.level)) % TAU;
        let bands = [part.bass.max(0.8 * part.beat), part.mid.max(0.8 * part.pick), part.treble];
        for ([wandered, swell], (band, _, speed, ..)) in self.clouds.iter_mut().zip(CLOUDS) {
            let heard = bands[band].min(1.0);
            // They swell like a breath and sink slowly. To jump with each beat would look like a fault of the picture.
            *swell += (heard - *swell) * pace(if heard > *swell { 0.22 } else { 1.1 });
            *wandered = (*wandered + seconds * speed * (0.08 + 0.3 * *swell)) % ROUND;
        }

        // Loud parts keep some black at the edges, which makes their colours shine.
        let quiet = 1.0 - smoothstep((self.lately - 0.2) / 0.4);
        // Quiet and a held breath are the same silence. Counted twice, a piano on its own would turn the whole picture black.
        let silence = (0.42 * quiet).max(0.4 * tension);
        let dark = 0.2 + silence + 0.2 * self.builds - 0.12 * whole.beat;
        // Some light always stays around the wave, unless somebody asks for more darkness.
        let dark = dark.min(0.68) * settings.music_darkness;
        // No sound at all can last, so it looks like the song before it. Darker, it would look as if the colours had left.
        let held = self.usually_dark + 0.4 * tension * settings.music_darkness;
        let dark = (dark + smoothstep(self.quiet / 0.5) * (held - dark)).clamp(0.0, 0.82);
        self.dark += (dark - self.dark) * pace(if dark > self.dark || self.quiet > 0.0 { 1.3 } else { 0.22 });
        if self.quiet == 0.0 {
            // At the start of a song there is nothing to remember yet.
            self.usually_dark += (self.dark - self.usually_dark) * pace(self.played.clamp(0.1, 8.0));
        }
    }

    fn listen(&mut self, seconds: f32, &Heard { part: heard, drop, .. }: &Heard, settings: &Settings) {
        let [x, y] = heard.harmony;
        // A nearly cancelled chord has no reliable direction. Drums alone keep the last good one.
        if x.hypot(y) > 0.18 {
            self.chord = y.atan2(x) / TAU;
        }
        let way = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0]][settings.music_ripple_way.min(2)];
        if self.fade == 0.0 {
            self.way = way;
            self.hue = BLUE + self.chord;
            self.links.fill(self.hue);
        }
        // A change of direction should not swap the ends of the picture in one go.
        for (now, wanted) in self.way.iter_mut().zip(way) {
            *now += (wanted - *now).clamp(-seconds, seconds);
        }
        self.drift = (self.drift + seconds * heard.level / 60.0 + if drop { 1.0 / 3.0 } else { 0.0 }).fract();
        // One part alone pushes the colours with each of its notes. All of them together have their own balance.
        let pushes = match settings.music_color_range {
            0 => 0.065 * (heard.treble - heard.bass),
            _ => 0.15 * heard.bass + 0.05 * heard.beat,
        };
        let target = BLUE + self.chord + self.drift + pushes;
        // Limit even a change to the opposite chord. Nobody should notice how a new colour arrives, except in a build-up.
        let (takes, speed) = (0.9 - 0.4 * self.builds, 0.13 + 0.15 * self.builds);
        let change = shortest(target - self.hue) * (1.0 - (-seconds / takes).exp());
        let before = self.hue;
        self.hue += change.clamp(-speed * seconds, speed * seconds);
        self.phase += seconds / STEP;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.links.rotate_right(1);
            self.links[0] = self.hue - (self.hue - before) * (self.phase * STEP / seconds);
        }
        // Whole turns are invisible, but over hours they would cost us the small steps between images.
        if self.hue.abs() > 8.0 {
            let turns = self.hue.round();
            self.hue -= turns;
            self.links.iter_mut().for_each(|link| *link -= turns);
        }
    }

    pub fn active(&self) -> bool {
        self.amount > 0.0
    }

    /// The parts of the wave that new colours come from, from its start at 0 to its end at 1.
    pub fn parts(&self) -> [f32; 2] {
        self.parts.map(|part| 0.08 + 0.84 * part)
    }

    /// The two background programs have different numbers of their own uniforms before these.
    pub fn uniforms(&self, tone: Vec4, threshold: f32, place: &[Vec4; 2]) -> [Vec4; UNIFORMS] {
        let mut data = [[0.0; 4]; UNIFORMS];
        data[0] = [tone[0], tone[1], threshold, self.richer];
        data[1] = [self.way[0], self.way[1], 2.0 - self.phase, self.amount];
        data[2..BASE - 4].copy_from_slice(self.links.as_chunks().0);
        let [bent, twisted, rings] = self.shape;
        data[BASE - 4] = [bent, twisted, rings, self.flow];
        data[BASE - 3] = [self.shows(), smoothstep(self.moved), self.dark, 1.1 * self.swing.sin()];
        data[BASE - 2..BASE].copy_from_slice(place);
        let [width, height, ..] = place[1];
        for ((cloud, [wandered, swell]), (_, size, _, [x, y], way)) in
            data[BASE..].iter_mut().zip(self.clouds).zip(CLOUDS)
        {
            let size = size * (0.8 + 0.6 * swell);
            let (x, y) = ((x + wandered).sin(), (y + 1.3 * wandered).sin());
            *cloud = [0.47 * width * x, 0.43 * height * y, size.powi(-2), way * (0.3 + 0.55 * swell)];
        }
        data
    }

    /// The share of the hues' past that the picture shows.
    fn shows(&self) -> f32 {
        let [usually, building] = SHOWS;
        usually + (building - usually) * smoothstep(self.builds)
    }

    /// `place`: where both parts of the wave are on the screen, from 0 to 1 to the right and up. Then the size of the screen,
    /// whose shorter side is 1.
    pub fn write(&self, data: &mut [Vec4], tone: Vec4, threshold: f32, place: &[Vec4; 2]) {
        data[..UNIFORMS].copy_from_slice(&self.uniforms(tone, threshold, place));
        if let Some(cover) = &self.cover {
            data[BASE - 1][2] = cover.amount();
            data[UNIFORMS..].copy_from_slice(cover.uniforms());
        }
    }

    /// A little of the opposite colour catches the wave and the sparkles. Multiplication keeps a user's
    /// dark tint dark and never brings back a channel they have turned off. Only a cover may replace their colour, because
    /// then they have asked for its colours. `takes`: how far.
    pub fn accent(&self, mut light: Vec4, across: f32, takes: f32) -> Vec4 {
        if self.active() {
            let x = across - 0.5;
            let distance = 0.5 + self.way[0] * x + self.way[1] * (2.0 * x.abs() - 0.5);
            let [before, now] = self.parts().map(|part| 1.1 * (across - part).abs());
            let away = before + smoothstep(self.moved) * (now - before);
            let distance = distance + self.shape[2] * (away - distance);
            let at = 2.0 - self.phase + ACROSS * (self.shows() * distance).clamp(0.0, 1.0);
            let i = at as usize;
            let hue = self.links[i] + at.fract() * (self.links[i + 1] - self.links[i]);
            let strength = self.amount * (0.13 + 0.05 * self.richer);
            let tint = [0.0, 1.0 / 3.0, 2.0 / 3.0].map(|third| -(TAU * (hue - third)).cos());
            let art =
                self.cover.as_ref().map(|cover| (cover.dye(light, hue + 0.5), cover.amount() * self.amount * takes));
            for (channel, v) in light.iter_mut().zip(tint) {
                *channel *= 1.0 + strength * v;
            }
            if let Some((art, share)) = art {
                for (v, art) in light.iter_mut().zip(art) {
                    *v += share * (art - *v);
                }
            }
        }
        light
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(turn: f32) -> Heard {
        let (sin, cos) = (TAU * turn).sin_cos();
        same(Levels { harmony: [cos, sin], level: 1.0, ..Levels::default() })
    }

    fn same(levels: Levels) -> Heard {
        Heard { part: levels, whole: levels, ..Heard::default() }
    }

    fn settings() -> Settings {
        Settings { music_enabled: true, ..Settings::default() }
    }

    /// Sample the same four links the shader reads, including while they move between two images. Without clouds and rings.
    fn shown(colours: &Colours, x: f32) -> f32 {
        let data = colours.uniforms([0.0; 4], 1.0, &[[0.5; 4]; 2]);
        let [along, out, first, _] = data[1];
        let along = 0.5 + along * (x - 0.5) + out * ((4.0 * (x - 0.5).powi(2) + 0.01).sqrt() - 0.5);
        let at = first + 20.0 * (data[BASE - 3][0] * along).clamp(0.0, 1.0);
        let i = (at as usize).clamp(1, 21);
        let t = at - i as f32;
        let s = 1.0 - t;
        let weights = [s.powi(3), 4.0 - 6.0 * t * t + 3.0 * t.powi(3), 4.0 - 6.0 * s * s + 3.0 * s.powi(3), t.powi(3)];
        weights.iter().zip(&data[2..BASE - 4].as_flattened()[i - 1..]).map(|(w, hue)| w * hue).sum::<f32>() / 6.0
    }

    #[test]
    fn a_new_chord_arrives_alike_at_any_rate_and_shows_hardly_any_edge() {
        let run = |fps: usize| {
            let (mut colours, settings) = (Colours::default(), settings());
            let dt = 1.0 / fps as f32;
            for _ in 0..2 * fps {
                colours.advance(dt, &chord(0.0), &settings);
            }
            let start = shown(&colours, 0.0);
            let mut last = start;
            let mut samples = [0.0_f32; 120];
            for i in 1..=4 * fps {
                colours.advance(dt, &chord(0.25), &settings);
                let next = shown(&colours, 0.0);
                assert!((next - last).abs() <= 0.43 * dt);
                let apart = (next - shown(&colours, 1.0)).abs();
                assert!(apart < 0.18, "{fps}: the two sides are {apart} apart");
                if i.is_multiple_of(fps / 30) {
                    samples[i * 30 / fps - 1] = next - start;
                }
                last = next;
            }
            assert!(samples[29] < 0.2 && (0.24..0.33).contains(&samples[119]), "{samples:?}");
            samples
        };
        let slow = run(30);
        for fps in [60, 240] {
            for (a, b) in slow.iter().zip(run(fps)) {
                assert!((a - b).abs() < 0.006, "{fps}: {a} {b}");
            }
        }
    }

    #[test]
    fn only_a_build_up_lets_the_colours_sweep_across() {
        let (mut colours, settings) = (Colours::default(), settings());
        let dt = 1.0 / 60.0;
        let sound = |level: f32| same(Levels { level, harmony: [1.0, 0.0], ..Levels::default() });
        for _ in 0..1200 {
            colours.advance(dt, &sound(0.4), &settings);
        }
        assert!(colours.shows() < 0.43, "{}", colours.shows());
        for i in 0..300 {
            colours.advance(dt, &sound(0.4 + 0.5 * i as f32 / 300.0), &settings);
        }
        assert!(colours.shows() > 0.6, "{}", colours.shows());
        for _ in 0..1800 {
            colours.advance(dt, &sound(0.9), &settings);
        }
        assert!(colours.shows() < 0.43, "{}", colours.shows());
    }

    #[test]
    fn the_new_colour_starts_on_the_right_or_in_the_middle_too() {
        for way in 0..3 {
            let settings = Settings { music_ripple_way: way, ..settings() };
            let mut colours = Colours { builds: 1.0, ..Colours::default() };
            for i in 0..180 {
                let heard = Heard { tension: 1.4, ..chord(if i < 120 { 0.0 } else { 0.25 }) };
                colours.advance(1.0 / 60.0, &heard, &settings);
            }
            let [left, middle, right] = [0.0, 0.5, 1.0].map(|x| shown(&colours, x));
            match way {
                0 => assert!(left - middle > 0.15 && middle > right, "{left} {middle} {right}"),
                1 => assert!(right - middle > 0.15 && middle > left, "{left} {middle} {right}"),
                _ => assert!(middle - left > 0.15 && left == right, "{left} {middle} {right}"),
            }
        }
    }

    #[test]
    fn the_chord_crosses_the_seam_the_short_way_and_noise_never_replaces_it() {
        let (mut colours, settings) = (Colours::default(), settings());
        let dt = 1.0 / 60.0;
        for _ in 0..120 {
            colours.advance(dt, &chord(0.48), &settings);
        }
        let before = colours.hue;
        for _ in 0..300 {
            colours.advance(dt, &chord(-0.48), &settings);
            assert!((before..before + 0.14).contains(&colours.hue));
        }
        assert!((colours.hue - before - 0.04 - 5.0 / 60.0).abs() < 0.004, "{}", colours.hue - before);
        let before = colours.hue;
        for _ in 0..60 {
            colours.advance(dt, &same(Levels { level: 1.0, ..Levels::default() }), &settings);
        }
        assert!((colours.hue - before - 1.0 / 60.0).abs() < 0.002);
    }

    #[test]
    fn a_drop_turns_once_by_a_third_even_without_chords() {
        let mut show = crate::show::Show::default();
        let (mut colours, settings) = (Colours::default(), settings());
        let dt = 1.0 / 60.0;
        for i in 0..600 {
            let levels = Levels { level: 1.0, hit: if i == 120 { 1.0 } else { 0.0 }, ..Levels::default() };
            let drop = show.advance(dt, levels, levels, 1.0, &settings);
            assert_eq!(drop, i == 120);
            colours.advance(dt, &Heard { drop, ..same(levels) }, &settings);
        }
        assert!((colours.hue - BLUE - 10.0 / 60.0 - 1.0 / 3.0).abs() < 0.02, "{}", colours.hue - BLUE);
    }

    #[test]
    fn darkness_comes_and_goes_gently_follows_its_setting_and_ends_with_the_music() {
        let dt = 1.0 / 60.0;
        let darkest = |darkness: f32| {
            let settings = Settings { music_darkness: darkness, ..settings() };
            let (mut colours, mut last, mut most) = (Colours::default(), 0.0_f32, [0.0_f32; 3]);
            for i in 0..1800 {
                // Loud with beats, then the breath before a drop, then the drop.
                let part = i / 600;
                let beat = if part == 1 { 0.0 } else { 1.0 - (i % 30) as f32 / 30.0 };
                let whole = Levels { level: if part == 1 { 0.3 } else { 0.9 }, beat, ..Levels::default() };
                let tension = if part == 1 { ((i - 600) as f32 / 300.0).min(1.0) } else { 0.0 };
                let heard = Heard { part: whole, whole, drop: i == 1200, tension, playing: false };
                colours.advance(dt, &heard, &settings);
                let dark = colours.uniforms([0.0; 4], 1.0, &[[0.5; 4]; 2])[BASE - 3][2];
                assert!((dark - last).abs() < 0.07, "{i}: {last} {dark}");
                last = dark;
                if i % 600 > 300 {
                    most[part] = most[part].max(dark);
                }
            }
            for _ in 0..300 {
                colours.advance(dt, &Heard::default(), &settings);
            }
            assert!(!colours.active());
            most
        };
        assert_eq!(darkest(0.0), [0.0; 3]);
        let [loud, breath, after] = darkest(1.0);
        assert!(loud < 0.4 && breath > 0.6 && breath < 0.7 && after < 0.4, "{loud} {breath} {after}");
        assert!(darkest(2.0)[0] > 1.5 * loud);
    }

    #[test]
    fn a_piano_on_its_own_never_turns_the_picture_black_and_still_changes_it() {
        let dt = 1.0 / 60.0;
        let mut show = crate::show::Show::default();
        let (mut colours, settings) = (Colours::default(), settings());
        let (mut darkest, mut places) = (0.0_f32, 0);
        for i in 0..7200 {
            // Three notes that count as beats, then one that only fades. Nothing at all counts in the second minute.
            let (bar, at) = (i % 240, i % 60);
            let level = 0.35 * (-(at as f32) / 90.0).exp();
            let hit = if at == 0 && bar < 180 && i < 3600 { 0.4 } else { 0.0 };
            let heard = Levels { level, mid: level, hit, beat_high: 1.0, ..Levels::default() };
            let drop = show.advance(dt, heard, heard, 1.0, &settings);
            let before = colours.parts;
            colours.advance(dt, &Heard { drop, tension: show.tension(), ..same(heard) }, &settings);
            darkest = darkest.max(colours.dark);
            places += usize::from(i > 3600 && colours.parts != before);
        }
        assert!((0.5..0.7).contains(&darkest), "{darkest}");
        assert!(places >= 4, "{places}");
    }

    #[test]
    fn each_cloud_swells_with_its_part_of_the_music_and_never_jumps() {
        let (mut colours, settings) = (Colours::default(), settings());
        let clouds =
            |colours: &Colours| colours.uniforms([0.0; 4], 1.0, &[[0.5; 4], [1.78, 1.0, 0.0, 0.0]])[BASE..].to_vec();
        let bass = same(Levels { bass: 1.0, level: 0.6, ..Levels::default() });
        colours.advance(1.0 / 60.0, &bass, &settings);
        let (mut last, first) = (clouds(&colours), clouds(&colours));
        for i in 0..1200 {
            // Near the end of the round, which must not show either.
            if i == 600 {
                colours.clouds.iter_mut().for_each(|cloud| cloud[0] = ROUND - 0.5);
                last = clouds(&colours);
            }
            colours.advance(
                1.0 / 60.0,
                &if i % 60 < 30 { bass } else { same(Levels { level: 0.2, ..Levels::default() }) },
                &settings,
            );
            let now = clouds(&colours);
            for (now, last) in now.iter().zip(&last) {
                assert!(now.iter().zip(last).take(2).all(|(a, b)| (a - b).abs() < 0.03), "{i}: {last:?} {now:?}");
                assert!(
                    (now[2] / last[2] - 1.0).abs() < 0.1 && (now[3] - last[3]).abs() < 0.05,
                    "{i}: {last:?} {now:?}"
                );
            }
            last = now;
            if i == 29 {
                // Larger, and a stronger push.
                assert!(last[0][2] < 0.6 * first[0][2] && last[0][3] > 1.5 * first[0][3]);
                assert!((last[2][2] - first[2][2]).abs() < 1e-3 && (last[4][3] - first[4][3]).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn the_colours_wait_for_a_song_that_falls_silent_but_not_for_ever() {
        let (mut colours, settings) = (Colours::default(), settings());
        let dt = 1.0 / 60.0;
        let silence = Heard { playing: true, ..Heard::default() };
        // A player alone does not change anything.
        colours.advance(dt, &silence, &settings);
        assert!(!colours.active());
        // Nor does the sound of a message while a muted video runs.
        let mut short = colours.clone();
        for i in 0..240 {
            short.advance(dt, &if i < 24 { Heard { playing: true, ..chord(0.2) } } else { silence }, &settings);
            assert!(short.fade < 0.35);
        }
        assert!(!short.active());
        for _ in 0..25 * 60 {
            colours.advance(dt, &chord(0.2), &settings);
        }
        for _ in 0..60 * 60 {
            colours.advance(dt, &silence, &settings);
        }
        assert_eq!(colours.amount, 1.0);
        // It is as bright as the music was, loud or quiet.
        assert!(colours.dark < 0.25, "{}", colours.dark);
        let soft = Heard { playing: true, ..same(Levels { level: 0.15, ..Levels::default() }) };
        let mut calm = Colours::default();
        let darkness = [soft, silence].map(|heard| {
            (0..20 * 60).for_each(|_| calm.advance(dt, &heard, &settings));
            calm.dark
        });
        assert!(darkness[0] > 0.5 && (darkness[1] - darkness[0]).abs() < 0.03, "{darkness:?}");
        // Somebody has stopped the song.
        let mut stopped = colours.clone();
        for _ in 0..130 {
            stopped.advance(dt, &Heard::default(), &settings);
        }
        assert!(!stopped.active());
        // Or its sound is off.
        for _ in 0..35 * 60 {
            colours.advance(dt, &silence, &settings);
        }
        assert!(!colours.active());
    }

    #[test]
    fn a_shape_stays_for_a_while_and_bands_only_come_when_asked_for() {
        let dt = 1.0 / 60.0;
        let (mut colours, mut settings) = (Colours::default(), settings());
        let (mut last, mut changes) = (0, 0);
        for i in 0..7200 {
            let hit = if i % 30 == 0 { 1.0 } else { 0.0 };
            let heard = Heard { drop: i % 600 == 0, ..same(Levels { level: 1.0, hit, ..Levels::default() }) };
            let before = colours.shape;
            colours.advance(dt, &heard, &settings);
            changes += usize::from(colours.chosen != last);
            last = colours.chosen;
            assert!(TURNS.contains(&colours.chosen));
            if i > 0 {
                assert!(before.iter().zip(colours.shape).all(|(a, b)| (a - b).abs() < 0.02));
            }
        }
        assert!((8..=12).contains(&changes), "{changes}");
        settings.music_color_shape = 4;
        for _ in 0..900 {
            colours.advance(dt, &chord(0.0), &settings);
        }
        assert!(colours.shape.iter().zip(SHAPES[3]).all(|(a, b)| (a - b).abs() < 0.01));
    }

    #[test]
    fn the_return_retraces_the_mix_without_turning_and_can_change_its_mind() {
        for settle in [0.2, 2.0, 10.0] {
            let settings = Settings { music_settle: settle, ..settings() };
            let mut colours = Colours::default();
            let dt = 1.0 / 60.0;
            for i in 0..150 {
                colours.advance(dt, &chord(i as f32 / 130.0), &settings);
            }
            for _ in 0..(settle * 30.0) as usize {
                colours.advance(dt, &Heard::default(), &settings);
            }
            assert!((colours.amount - 0.5).abs() < 0.001);
            let before = shown(&colours, 0.0);
            colours.advance(dt, &chord(-0.45), &settings);
            assert!((shown(&colours, 0.0) - before).abs() < 0.01);
            assert!((0.5..0.53).contains(&colours.amount));
            let held = colours.links;
            let phase = colours.phase;
            for _ in 0..((settle + 2.0) / dt) as usize {
                let last = colours.amount;
                colours.advance(dt, &Heard::default(), &settings);
                assert!(colours.amount <= last);
                if colours.active() {
                    // Every point stays on its segment between music and the user's colour.
                    assert_eq!((colours.links, colours.phase), (held, phase));
                }
            }
            assert!(!colours.active());
            assert_eq!(colours.amount.to_bits(), 0);
        }
    }
}
