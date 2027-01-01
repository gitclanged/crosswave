use std::f32::consts::TAU;

use super::*;
use crate::music::{Analyser, Levels};

const WAVEFORM: Follow =
    Follow { form: Form::Waveform, wave: Range::All, sparkles: Range::Bass, voices: false, settle: 1.0 };
const SPECTRUM: Follow = Follow { form: Form::Spectrum, ..WAVEFORM };
const IMAGE: f32 = 1.0 / 60.0;

/// Plays `seconds` of a sound in packets of 10 ms. `voice` gives both speakers from the time in seconds.
fn play(a: &mut Analyser, seconds: f32, voice: impl Fn(f32) -> [f32; 2]) {
    for packet in 0..(seconds * 100.0) as usize {
        a.samples((0..480).flat_map(|i| voice((packet * 480 + i) as f32 / 48_000.0)), 48_000, 2);
        a.advance(0.01, 0.5);
    }
}

fn tone(hertz: f32, strength: f32) -> impl Fn(f32) -> [f32; 2] {
    move |time| [strength * (TAU * hertz * time).sin(); 2]
}

fn sheet(a: &Analyser) -> (f32, Vec<[f32; LANES]>) {
    let ([turned, _], sheet) = a.trace().unwrap();
    let sheet: Vec<_> = sheet.collect();
    assert_eq!(sheet.len(), ROWS * COLUMNS);
    (turned, sheet)
}

fn furthest(a: &[[f32; LANES]], b: &[[f32; LANES]]) -> f32 {
    a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

#[test]
fn nothing_is_traced_unless_something_shows_it() {
    let on = Settings { music_enabled: true, ..Settings::default() };
    assert_eq!(Follow::from_settings(&Settings::default()), None);
    assert_eq!(Follow::from_settings(&on).unwrap().form, Form::Waveform);
    assert_eq!(Follow::from_settings(&Settings { music_form: 2, ..on.clone() }).unwrap().form, Form::Spectrum);
    // Sparkles may dance while the wave keeps its form.
    assert!(Follow::from_settings(&Settings { music_form: 0, ..on.clone() }).is_some());
    assert!(Follow::from_settings(&Settings { music_form: 0, music_dance: 0.0, music_ribbons: 0.0, ..on }).is_none());
    let mut a = Analyser::default();
    play(&mut a, 0.2, tone(60.0, 0.5));
    assert!(a.trace().is_none());
}

/// The highest point of the newest row.
fn top(a: &Analyser) -> f32 {
    sheet(a).1[..COLUMNS].iter().fold(0.0_f32, |top, v| top.max(v[0].abs()))
}

#[test]
fn the_wave_turns_with_music_moves_a_little_in_quiet_parts_and_rests_in_silence() {
    for follow in [WAVEFORM, SPECTRUM] {
        let mut a = Analyser::default();
        a.set_follow(Some(follow));
        play(&mut a, 3.0, tone(80.0, 0.6));
        let loud = top(&a);
        assert!(sheet(&a).0 == 1.0 && loud > 0.5, "{loud}");
        // A quiet part of the same song, for longer than any short memory lasts.
        for strength in [0.15, 0.04] {
            play(&mut a, 12.0, tone(80.0, strength));
            let quiet = top(&a) / loud;
            assert_eq!(sheet(&a).0, 1.0);
            // Twelve and twenty-four decibels less.
            assert!((strength..0.45 + strength).contains(&quiet), "{follow:?} {strength}: {quiet}");
        }
        play(&mut a, 1.2, tone(80.0, 0.6));
        assert!(top(&a) > 0.8 * loud);
        // A paused player sends nothing at all.
        let mut last = sheet(&a).0;
        for _ in 0..120 {
            a.advance(IMAGE, 0.5);
            let turned = sheet(&a).0;
            assert!(turned <= last && last - turned < 0.05, "{last} to {turned}");
            last = turned;
        }
        assert_eq!(last, 0.0);
        for _ in 0..300 {
            a.advance(IMAGE, 0.5);
        }
        assert!(sheet(&a).1.iter().flatten().all(|v| v.abs() < 0.01));
    }
}

#[test]
fn quiet_songs_stay_calmer_but_do_not_fall_asleep() {
    let settled = |strength: f32| {
        let mut a = Analyser::default();
        a.set_follow(Some(WAVEFORM));
        play(&mut a, 180.0, tone(300.0, strength));
        top(&a)
    };
    let [loud, soft, faint] = [0.4, 0.08, 0.01].map(settled);
    assert!(loud > 0.75, "{loud}");
    assert!((0.5..0.85).contains(&(soft / loud)), "{loud} {soft}");
    assert!((0.15..0.4).contains(&(faint / loud)), "{loud} {faint}");
}

#[test]
fn a_steady_tone_fills_the_height_and_glides() {
    for (hertz, swings) in [(50.0, 2..6), (100.0, 4..10), (700.0, 7..19)] {
        let mut a = Analyser::default();
        a.set_follow(Some(WAVEFORM));
        play(&mut a, 2.0, tone(hertz, 0.5));
        let mut last = sheet(&a).1;
        let top = last[..COLUMNS].iter().fold(0.0_f32, |top, v| top.max(v[0].abs()));
        assert!((0.75..1.05).contains(&top), "{hertz}: {top}");
        let crossings = last[..COLUMNS].windows(2).filter(|pair| (pair[0][0] < 0.0) != (pair[1][0] < 0.0)).count();
        assert!(swings.contains(&crossings), "{hertz}: {crossings}");
        // An oscilloscope without a trigger would jump by up to twice the height here.
        for packet in 200..260 {
            let time = |i: usize| (packet * 480 + i) as f32 / 48_000.0;
            a.samples((0..480).flat_map(|i| tone(hertz, 0.5)(time(i))), 48_000, 2);
            a.advance(0.01, 0.5);
            let now = sheet(&a).1;
            assert!(furthest(&now, &last) < 0.6, "{hertz}: {}", furthest(&now, &last));
            last = now;
        }
    }
}

#[test]
fn the_past_rolls_over_the_cloth() {
    let mut a = Analyser::default();
    a.set_follow(Some(WAVEFORM));
    play(&mut a, 1.0, |time| tone(70.0, 0.5 * (-8.0 * (time % 0.5)).exp())(time));
    let before = sheet(&a).1;
    for _ in 0..3 {
        a.advance(STEP, 0.5);
    }
    let after = sheet(&a).1;
    let rows = ROWS - 3;
    assert!(furthest(&after[3 * COLUMNS..], &before[..rows * COLUMNS]) < 1e-3);
}

#[test]
fn bass_is_in_the_middle_and_each_speaker_has_its_side() {
    let peak = |hertz: f32, left: f32, right: f32| {
        let mut a = Analyser::default();
        a.set_follow(Some(SPECTRUM));
        play(&mut a, 1.0, |time| {
            let value = (TAU * hertz * time).sin();
            [left * value, right * value]
        });
        let row = &sheet(&a).1[..COLUMNS];
        let (at, height) = row.iter().map(|v| v[0]).enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        assert!((0.5..=1.05).contains(&height), "{hertz}: {height}");
        at
    };
    for (hertz, left, right, place) in
        [(50.0, 0.5, 0.5, 54..74), (1000.0, 0.5, 0.0, 20..50), (1000.0, 0.0, 0.5, 78..108), (8000.0, 0.5, 0.0, 0..20)]
    {
        let at = peak(hertz, left, right);
        assert!(place.contains(&at), "{hertz}: {at}");
    }
}

#[test]
fn wave_and_sparkles_hear_what_they_listen_to() {
    let strongest = |form: Form, wave: Range, sparkles: Range| {
        let mut a = Analyser::default();
        a.set_follow(Some(Follow { form, wave, sparkles, voices: false, settle: 1.0 }));
        // The bass stops halfway, the high tone goes on.
        play(&mut a, 2.4, |time| {
            let bass = if time < 1.5 { 0.5 * (TAU * 60.0 * time).sin() } else { 0.0 };
            [bass + 0.2 * (TAU * 5000.0 * time).sin(); 2]
        });
        let now = &sheet(&a).1[..COLUMNS];
        [0, 1].map(|lane| now.iter().fold(0.0_f32, |top, v| top.max(v[lane].abs())))
    };
    for form in [Form::Waveform, Form::Spectrum] {
        let [high, bass] = strongest(form, Range::High, Range::Bass);
        assert!(high > 0.3 && bass < 0.12, "{form:?}: {high} {bass}");
    }
}

#[test]
fn a_chosen_range_fills_the_whole_spectrum() {
    // The middle and the edge of the right half, for the lowest and the highest tones of each range.
    for (range, low, high) in
        [(Range::Bass, 36.0, 200.0), (Range::Middle, 220.0, 2600.0), (Range::High, 2800.0, 12_000.0)]
    {
        for (hertz, place) in [(low, 64..82), (high, 108..128)] {
            let mut a = Analyser::default();
            a.set_follow(Some(Follow { wave: range, ..SPECTRUM }));
            play(&mut a, 1.0, tone(hertz, 0.5));
            let row = &sheet(&a).1[64..COLUMNS];
            let at = 64 + row.iter().map(|v| v[0]).enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
            assert!(place.contains(&at), "{range:?} {hertz}: {at}");
        }
        // The same from Wallpaper Engine's bands: the last one of the range is at the edge.
        let mut a = Analyser::default();
        a.set_follow(Some(Follow { wave: range, ..SPECTRUM }));
        let mut bins = [0.02; 128];
        bins[64 + range.bins()[1] as usize] = 0.8;
        for _ in 0..40 {
            a.spectrum(&bins, 1.0 / 30.0);
            a.advance(1.0 / 30.0, 0.5);
        }
        let row = &sheet(&a).1[64..COLUMNS];
        let at = row.iter().map(|v| v[0]).enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
        assert!(at > 55, "{range:?}: {at}");
    }
}

#[test]
fn a_spectrum_from_wallpaper_engine_makes_both_forms() {
    for follow in [WAVEFORM, SPECTRUM] {
        let mut a = Analyser::default();
        a.set_follow(Some(follow));
        let mut bins = [0.0; 128];
        let mut most = 0.0_f32;
        for beat in 0..40 {
            for i in 0..64 {
                let loud = if beat % 8 < 3 { 0.6 } else { 0.2 };
                bins[i] = loud / (1.0 + i as f32 * 0.1);
                bins[64 + i] = bins[i];
            }
            a.spectrum(&bins, 1.0 / 30.0);
            let before = sheet(&a).1;
            a.advance(IMAGE, 0.5);
            a.advance(IMAGE, 0.5);
            // The first beat rises from nothing and then takes a while to roll over the cloth.
            let change = furthest(&before, &sheet(&a).1);
            if beat > 9 {
                assert!(change < 1.2, "{beat}: {change}");
                most = most.max(if beat % 8 == 0 { 0.0 } else { change });
            }
        }
        // Apart from the beats themselves it only glides.
        assert!(most < 0.7, "{most}");
        let (turned, now) = sheet(&a);
        assert_eq!(turned, 1.0);
        let top = now.iter().flatten().fold(0.0_f32, |top, v| top.max(v.abs()));
        assert!((0.3..=1.05).contains(&top), "{top}");
        for _ in 0..240 {
            a.advance(IMAGE, 0.5);
        }
        assert_eq!(sheet(&a).0, 0.0);
    }
}

#[test]
fn the_form_does_not_depend_on_the_frame_rate() {
    let at = |rate: usize| {
        let mut a = Analyser::default();
        a.set_follow(Some(WAVEFORM));
        // Sound that fits both clocks: 50 packets and a whole number of images per second.
        for packet in 0..50 {
            a.samples((0..960).flat_map(|i| tone(75.0, 0.5)((packet * 960 + i) as f32 / 48_000.0)), 48_000, 2);
            for _ in 0..rate / 50 {
                a.advance(1.0 / rate as f32, 0.5);
            }
        }
        sheet(&a)
    };
    let (turned, usual) = at(100);
    for rate in [50, 150, 250, 500] {
        let (also_turned, other) = at(rate);
        assert!((turned - also_turned).abs() < 0.02, "{rate}: {turned} {also_turned}");
        assert!(furthest(&usual, &other) < 0.35, "{rate}: {}", furthest(&usual, &other));
    }
}

#[test]
fn damaged_sound_stays_within_bounds() {
    for follow in [WAVEFORM, SPECTRUM] {
        let mut a = Analyser::default();
        a.set_follow(Some(follow));
        for rate in [8000, 44_100, 192_000, 768_000] {
            a.pcm(&[f32::NAN, f32::INFINITY, 1.0, -1.0, f32::MIN].repeat(4000), rate, 2);
            a.spectrum(&[f32::NAN; 128], 0.03);
            a.spectrum(&[f32::INFINITY; 128], 0.03);
            a.spectrum(&[f32::MAX; 128], 0.03);
            for seconds in [0.016, 30.0, f32::NAN, 0.0] {
                let _: Levels = a.advance(seconds, 0.5);
                let (turned, sheet) = sheet(&a);
                assert!((0.0..=1.0).contains(&turned));
                assert!(sheet.iter().flatten().all(|v| v.abs() <= 1.1), "{rate}");
            }
        }
    }
}

#[test]
fn a_new_form_has_its_full_height_within_two_seconds() {
    let song = |time: f32| {
        let both =
            0.5 * (TAU * 60.0 * time).sin() + 0.12 * (TAU * 440.0 * time).sin() + 0.04 * (TAU * 5000.0 * time).sin();
        [both; 2]
    };
    let voices = Follow { form: Form::Voices, voices: true, ..WAVEFORM };
    let highest = |a: &Analyser, lane: usize| sheet(a).1.iter().fold(0.0_f32, |top, v| top.max(v[lane].abs()));
    let mut a = Analyser::default();
    a.set_follow(Some(SPECTRUM));
    play(&mut a, 6.0, song);
    a.set_follow(Some(voices));
    play(&mut a, 2.0, song);
    let soon = [0, 2, 3].map(|lane| highest(&a, lane));
    play(&mut a, 20.0, song);
    for (lane, soon) in [0, 2, 3].into_iter().zip(soon) {
        let usual = highest(&a, lane);
        assert!(soon > 0.8 * usual && usual > 0.2, "{lane}: {soon} {usual}");
    }
}

#[test]
fn what_the_sparkles_hear_never_holds_the_wave_up() {
    let run = |changing: bool| {
        let mut a = Analyser::default();
        for i in 0..240 {
            let sparkles = if changing && i / 20 % 2 == 1 { Range::High } else { Range::Middle };
            a.set_follow(Some(Follow { sparkles, ..WAVEFORM }));
            a.samples((0..800).flat_map(|j| tone(75.0, 0.5)((i * 800 + j) as f32 / 48_000.0)), 48_000, 2);
            a.advance(IMAGE, 0.5);
        }
        sheet(&a).1.into_iter().map(|[wave, ..]| wave).collect::<Vec<_>>()
    };
    assert_eq!(run(false), run(true));
}
