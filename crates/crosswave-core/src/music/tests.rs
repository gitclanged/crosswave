use super::*;
use crate::settings::MUSIC_MANUAL;
use std::f32::consts::TAU;

fn sine(hz: f32, amplitude: f32, rate: u32, packet: usize) -> Levels {
    let mut a = Analyser::default();
    // Apart from the loudness, which has tests of its own.
    a.settings.music_dynamics = 0.0;
    let mut levels = Levels::default();
    let signal: Vec<_> = (0..rate).map(|i| amplitude * (TAU * hz * (i as f32 / rate as f32)).sin()).collect();
    for samples in signal.chunks(packet) {
        a.pcm(samples, rate, 1);
        levels = a.advance(samples.len() as f32 / rate as f32, 0.5);
    }
    levels
}

fn close(a: Levels, b: Levels, tolerance: f32) {
    let values = |l: Levels| [l.bass, l.mid, l.treble, l.level, l.beat];
    for (x, y) in values(a).into_iter().zip(values(b)) {
        assert!((x - y).abs() < tolerance, "{a:?} vs {b:?}");
    }
}

#[test]
fn silence_and_low_noise_stay_dark() {
    for amplitude in [0.0, 0.0003] {
        assert_eq!(sine(55.0, amplitude, 48_000, 480), Levels::default());
    }
    let mut a = Analyser::default();
    for _ in 0..100 {
        a.spectrum(&[0.0001; 128], 1.0 / 30.0);
        assert_eq!(a.advance(1.0 / 30.0, 1.0), Levels::default());
    }
}

#[test]
fn tones_are_separated_and_track_across_devices_and_volumes() {
    for (index, hz) in [60.0, 800.0, 8000.0].into_iter().enumerate() {
        let reference = sine(hz, 0.8, 48_000, 480);
        for (i, band) in [reference.bass, reference.mid, reference.treble].into_iter().enumerate() {
            assert!(if i == index { band > 0.8 } else { band < 0.2 }, "{hz}: {reference:?}");
        }
        assert_eq!(reference.beat, 0.0);
        for rate in [44_100, 48_000, 96_000, 192_000] {
            for packet in [73, 512, 2048] {
                close(reference, sine(hz, 0.012, rate, packet), 0.025);
            }
        }
    }
}

#[test]
fn kicks_at_120_bpm_have_one_pulse_each() {
    let mut a = Analyser::default();
    let mut pulses = 0;
    let mut last = 0.0;
    for packet in 0..500 {
        let kick = (0..480).map(|i| {
            let time = ((packet % 50) * 480 + i) as f32 / 48_000.0;
            (TAU * 60.0 * time).sin() * (-time * 18.0).exp()
        });
        a.samples(kick, 48_000, 1);
        let beat = a.advance(0.01, 0.5).beat;
        if beat > 0.5 && last <= 0.5 {
            pulses += 1;
        }
        last = beat;
    }
    assert_eq!(pulses, 10);
}

#[test]
fn quick_stabs_keep_their_accents_out_of_the_bass() {
    let mut a = Analyser::default();
    a.settings.music_dynamics = 0.0;
    let mut hits = Vec::new();
    for block in 0..100 {
        let note = block / 20;
        let gain = if note == 3 { 0.24 } else { 0.45 };
        a.samples(
            (0..120).map(|i| {
                let t = ((block % 20) * 120 + i) as f32 / 12_000.0 - 0.083;
                if t < 0.0 { 0.0 } else { gain * (TAU * 970.0 * t).sin() * (-t * 36.0).exp() }
            }),
            12_000,
            1,
        );
        let levels = a.advance(0.01, 0.5);
        let bass = levels.heard(Range::Bass);
        assert_eq!((bass.hit, bass.beat), (0.0, 0.0));
        if levels.hit > 0.0 {
            assert!((8..=10).contains(&(block % 20)));
            hits.push((note, levels.hit));
        }
    }
    assert_eq!(hits.iter().map(|h| h.0).collect::<Vec<_>>(), [2, 3, 4]);
    assert!(hits[0].1 > 0.7 && hits[1].1 < 0.65 && hits[2].1 > 0.7, "{hits:?}");
}

#[test]
fn bands_hand_the_pulse_to_claps_and_back_on_time() {
    let mut a = Analyser::default();
    let mut hits = Vec::new();
    for frame in 0..60 {
        let mut bins = [0.0; 128];
        match frame {
            0 | 10 | 40 | 50 => bins[1] = 0.8,
            20 | 30 => bins[51] = 0.6,
            // Much softer hats between the claps.
            25 | 35 => bins[55] = 0.06,
            _ => {}
        }
        a.spectrum(&bins, 0.03);
        let levels = a.advance(0.03, 0.5);
        if levels.hit > 0.0 {
            hits.push((frame, levels.heard(Range::Bass).hit > 0.0));
        }
    }
    assert_eq!(hits, [(0, true), (10, true), (20, false), (30, false), (40, true), (50, true)]);
}

#[test]
fn three_clicks_and_a_delayed_kick_body_give_one_hit() {
    let mut a = Analyser::default();
    for frame in 0..45 {
        let mut bins = [0.0; 128];
        // The first two clicks are one interval apart. The third establishes a rhythm just before the kick arrives.
        if matches!(frame, 9 | 19 | 29) {
            bins[51] = 0.4;
        } else if frame == 30 {
            bins[1] = 0.9;
        }
        a.spectrum(&bins, 0.03);
        let levels = a.advance(0.03, 0.5);
        assert_eq!(levels.hit > 0.0, frame == 29);
        if frame == 30 {
            assert!(levels.heard(Range::Bass).beat > 0.5);
        }
    }
}

#[test]
fn display_clock_is_independent_of_packets_and_drains_to_exact_rest() {
    let at = |fps: usize| {
        let mut a = Analyser::default();
        a.settings.music_dynamics = 0.0;
        let mut pictures = Vec::new();
        let mut bins = [0.; 128];
        for i in 0..30 {
            bins[65] = if i % 15 < 4 { 0.5 } else { 0.0 };
            bins[93] = 0.1;
            a.spectrum(&bins, 1.0 / 30.0);
            let mut end = Levels::default();
            for _ in i * fps / 30..(i + 1) * fps / 30 {
                end = a.advance(1.0 / fps as f32, 0.5);
            }
            pictures.push(end);
        }
        assert!(pictures[0].beat > 0.5 && pictures[0].treble > 0.0);
        for _ in 0..fps * 2 {
            a.advance(1.0 / fps as f32, 1.0);
        }
        assert_eq!(a.shown, Levels::default());
        pictures
    };
    let usual = at(30);
    for fps in [60, 144, 240, 1000] {
        for (&x, y) in usual.iter().zip(at(fps)) {
            close(x, y, if fps == 144 { 0.07 } else { 0.015 });
        }
    }
}

#[test]
fn short_packets_restart_after_loopback_stops_delivering_audio() {
    let mut a = Analyser::default();
    for _ in 0..2 {
        assert_eq!(a.advance(3.0, 0.5), Levels::default());
        for i in 0..100 {
            let stereo = (0..48).flat_map(|j| {
                let v = (TAU * 60.0 * (i * 48 + j) as f32 / 48_000.0).sin();
                [v, -v]
            });
            a.samples(stereo, 48_000, 2);
            a.advance(0.001, 0.5);
        }
        assert!(a.shown.bass > 0.6);
    }
}

#[test]
fn malformed_input_cannot_poison_the_next_song() {
    let bad = [f32::NAN, f32::NEG_INFINITY, f32::MAX, f32::INFINITY, -f32::MAX];
    let mut a = Analyser::default();
    for rate in [0, 1, 8000, 48000, 768000, u32::MAX] {
        for channels in [0, 1, 2, 7, usize::MAX] {
            a.pcm(&bad.repeat(2501), rate, channels);
            a.spectrum(&bad, f32::MAX);
            for value in bad {
                a.spectrum(&[value; 128], 0.033);
                a.spectrum(&[value; 128], value);
                a.advance(value, value);
                let l = a.advance(0.016, value);
                for x in [l.bass, l.mid, l.treble, l.level, l.beat] {
                    assert!((0.0..=1.0).contains(&x));
                }
            }
        }
    }
    assert_eq!(a.advance(3.0, 1.0), Levels::default());
    let mut bins = [0.; 128];
    bins[10] = 1.0;
    a.spectrum(&bins, 0.03);
    // Not as strong as in the first song, because the memory has met something much louder.
    let mid = a.advance(0.03, 0.0).mid;
    assert!(mid > 0.4, "{mid}");
}

#[test]
fn every_kick_is_one_beat_even_after_a_calm_beginning_and_over_a_bass_line() {
    let tau = std::f32::consts::TAU;
    let song = |time: f32| {
        let pad = 0.05 * ((tau * 220.0 * time).sin() + (tau * 330.0 * time).sin());
        if time < 2.0 {
            return pad;
        }
        let since = (time - 2.0) % 0.5;
        let kick = 0.7 * (-7.0 * since).exp() * (tau * 52.0 * since).sin();
        // The bass line makes way for each kick, as it does in most dance music.
        let bass = 0.22 * (1.0 - 0.7 * (-9.0 * since).exp()) * (tau * 82.0 * time).sin();
        pad + kick + bass
    };
    let mut a = Analyser::default();
    let (mut beats, mut was) = (Vec::new(), false);
    for packet in 0..1000 {
        a.samples((0..480).map(|i| song((packet * 480 + i) as f32 / 48_000.0)), 48_000, 1);
        let beat = a.advance(0.01, 0.0).beat > 0.5;
        if beat && !was {
            beats.push(packet as f32 * 0.01);
        }
        was = beat;
    }
    assert_eq!(beats.len(), 16, "{beats:?}");
    assert!(beats.iter().enumerate().all(|(i, at)| (0.0..0.06).contains(&(at - 2.0 - 0.5 * i as f32))), "{beats:?}");
}

/// Plays kicks at 120 per minute over a quiet tone, as many images per second as asked for. Returns the last levels.
fn play(a: &mut Analyser, settings: &Settings, fps: usize, seconds: usize, strength: f32) -> Vec<Levels> {
    let count = 48_000 / fps;
    let image = |i: usize| {
        let sound = (i * count..(i + 1) * count).map(|j| {
            let time = j as f32 / 48_000.0;
            let since = time % 0.5;
            strength * (0.8 * (TAU * 60.0 * since).sin() * (-since * 12.0).exp() + 0.1 * (TAU * 440.0 * time).sin())
        });
        a.samples(sound, 48_000, 1);
        a.follow(1.0 / fps as f32, settings)
    };
    (0..seconds * fps).map(image).collect()
}

const MANUAL: fn() -> Settings = || Settings { music_enabled: true, music_mode: MUSIC_MANUAL, ..Settings::default() };

#[test]
fn silence_that_arrives_as_data_is_silence_too() {
    for music_dynamics in [0.0, 1.0] {
        let settings = Settings { music_dynamics, ..MANUAL() };
        let mut a = Analyser::default();
        play(&mut a, &settings, 60, 4, 1.0);
        assert!(a.trace().unwrap().0[0] > 0.9);
        let highest = a.loudness.highest;
        for i in 0..600 {
            // A few players add noise that nobody can hear.
            let noise = (0..800).map(|j| 0.0005 * ((i * 800 + j) as f32 * 1.7).sin());
            if i % 2 == 0 {
                a.samples(noise, 48_000, 1)
            } else {
                a.spectrum(&[0.0; 128], 1.0 / 60.0)
            }
            a.follow(1.0 / 60.0, &settings);
        }
        assert_eq!(a.trace().unwrap().0[0], 0.0);
        assert_eq!(a.shown, Levels::default());
        // The filters need a moment to come to rest.
        assert!((a.loudness.highest / highest - 1.0).abs() < 0.01);
    }
}

#[test]
fn few_images_per_second_still_hear_the_music() {
    for fps in [5, 10, 12, 30] {
        let mut a = Analyser::default();
        let levels = play(&mut a, &MANUAL(), fps, 8, 1.0);
        assert!(a.trace().unwrap().0[0] > 0.9, "{fps}");
        assert!(levels[fps..].iter().any(|l| l.beat > 0.2), "{fps}");
        assert!(levels[fps..].iter().all(|l| l.level > 0.05), "{fps}");
    }
}

#[test]
fn a_pause_keeps_the_usual_loudness_and_the_act() {
    let settings = Settings { music_enabled: true, ..Settings::default() };
    let mut a = Analyser::default();
    let loudest = |levels: &[Levels]| levels.iter().map(|l| l.level).fold(0.0, f32::max);
    // A player whose own volume is low.
    let before = loudest(&play(&mut a, &settings, 60, 240, 0.06)[200 * 60..]);
    let act = format!("{:?}", a.director);
    a.pause();
    assert_eq!(a.follow(1.0 / 60.0, &settings), Levels::default());
    assert_eq!(format!("{:?}", a.director).split("silent").next(), act.split("silent").next());
    let after = loudest(&play(&mut a, &settings, 60, 2, 0.06));
    assert!((after / before - 1.0).abs() < 0.2, "{before} {after}");
}

#[test]
fn a_quiet_song_after_a_loud_one_starts_quietly() {
    // Windows sends nothing at all when nothing plays.
    let mut a = Analyser::default();
    play(&mut a, &MANUAL(), 60, 10, 1.0);
    for _ in 0..300 {
        a.follow(1.0 / 60.0, &MANUAL());
    }
    let first = play(&mut a, &MANUAL(), 60, 1, 0.03);
    assert!(
        first.iter().all(|l| l.level < 0.4 && l.beat < 0.4),
        "{:?}",
        first.iter().map(|l| l.level).fold(0.0, f32::max)
    );
}

#[test]
fn chords_are_places_on_the_circle_of_fifths_and_silence_is_none() {
    let mut a = Analyser::default();
    let mut play = |notes: [f32; 3]| {
        let mut last = Levels::default();
        for packet in 0..100 {
            let sound = (0..480).map(|i| {
                let t = (packet * 480 + i) as f32 / 48_000.0;
                notes.map(|n| (TAU * (440.0 * ((n - 69.0) / 12.0).exp2() * t)).sin()).iter().sum::<f32>() / 6.0
            });
            a.samples(sound, 48_000, 1);
            last = a.follow(0.01, &Settings { music_enabled: true, ..Settings::default() });
        }
        last.harmony
    };
    let [c, g, f_sharp] = [[60.0, 64.0, 67.0], [55.0, 59.0, 62.0], [54.0, 58.0, 61.0]].map(&mut play);
    let along = |a: [f32; 2], b: [f32; 2]| (a[0] * b[0] + a[1] * b[1]) / (a[0].hypot(a[1]) * b[0].hypot(b[1]));
    assert!(c[0].hypot(c[1]) > 0.5 && along(c, g) > 0.7 && along(c, f_sharp) < -0.7, "{c:?} {g:?} {f_sharp:?}");
    for _ in 0..200 {
        a.follow(0.01, &Settings { music_enabled: true, ..Settings::default() });
    }
    assert_eq!(a.follow(0.01, &Settings::default()), Levels::default());
}

/// Two bars a second and a half long of a loud bass under noise and a chord. Every 0.75 s a side-chain mutes all of it for 60 ms, and
/// `event` sounds in the gap. Returns when a bass hit came and how strong it was.
fn side_chained(event: impl Fn(f32) -> f32) -> Vec<(f32, f32)> {
    let mut a = Analyser::default();
    let mut dice = 1_u32;
    let mut hits = Vec::new();
    for packet in 0..825 {
        a.samples(
            (0..480).map(|i| {
                let time = (packet * 480 + i) as f32 / 48_000.0;
                // Not a whole number of blocks, so that the gaps fall differently into them.
                let since = time % 0.7537;
                dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = dice as f32 / u32::MAX as f32 * 2.0 - 1.0;
                let bass = 0.6 * (TAU * 47.0 * time).sin() + 0.06 * (TAU * 94.0 * time).sin();
                let chord = 0.12 * ((TAU * 370.0 * time).sin() + (TAU * 554.0 * time).sin());
                let gate = ((since - 0.06) / 0.035).clamp(0.0, 1.0).max(1.0 - since / 0.003);
                0.9 * (gate * (bass + chord + 0.25 * noise) + if time > 3.0 { event(since) } else { 0.0 })
            }),
            48_000,
            1,
        );
        let levels = a.follow(0.01, &MANUAL());
        let bass = levels.heard(Range::Bass);
        if bass.hit > 0.0 && packet > 300 {
            hits.push(((packet + 1) as f32 * 0.01, bass.hit));
        }
    }
    hits
}

#[test]
fn kicks_that_a_side_chain_cuts_into_a_louder_bass_are_hits() {
    // A kick, and a shorter one that stays above the bass. Both are weaker than the bass.
    for (gain, low, decay) in [(0.35, 48.0, 0.1), (0.5, 85.0, 0.05)] {
        let hits =
            side_chained(|t| gain * (TAU * (low * t + 8.0 * (1.0 - (-t / 0.025).exp()))).sin() * (-t / decay).exp());
        assert_eq!(hits.len(), 7, "{low}: {hits:?}");
        for (i, (time, strength)) in hits.iter().enumerate() {
            let late = time - 0.7537 * (i + 4) as f32;
            assert!((0.0..0.08).contains(&late) && *strength > 0.9, "{low}: {late} {strength}");
        }
    }
}

#[test]
fn a_gap_in_the_bass_is_no_hit() {
    assert_eq!(side_chained(|_| 0.0), []);
    // Notes of one pitch. Their beginning looks like a fall for a moment.
    for hz in [93.0, 98.0, 102.0, 107.0, 110.0, 115.0, 139.0, 185.0, 220.0] {
        assert_eq!(side_chained(|t| 0.2 * (TAU * hz * t).sin() * (1.5 - t / 0.1).clamp(0.0, 1.0)), [], "{hz}");
    }
    // A voice that falls by more than an octave, and the body of a snare.
    let voice =
        |t: f32| (1..6).map(|k| 0.7_f32.powi(k) * (TAU * k as f32 * (260.0 * t - 300.0 * t * t)).sin()).sum::<f32>();
    assert_eq!(side_chained(|t| if t < 0.25 { 0.2 * voice(t) } else { 0.0 }), []);
    assert_eq!(
        side_chained(|t| 0.6 * (TAU * (185.0 * t + 2.0 * (1.0 - (-t / 0.015).exp()))).sin() * (-t / 0.06).exp()),
        []
    );
}
