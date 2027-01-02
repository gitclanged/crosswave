use super::*;
use crosswave_core::{clock::LocalTime, cover::extract};
use crosswave_scene::pass::Frame;
use std::f32::consts::TAU;

const RATE: u32 = 48_000;

/// The same numbers in every run.
struct Dice(u32);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) % sides
    }
}

/// A drum on every half second over soft noise. Returns one speaker at full scale ±1.
fn drums(seconds: u32) -> Vec<f32> {
    let mut dice = Dice(7);
    (0..seconds * RATE)
        .map(|i| {
            let t = (i % (RATE / 2)) as f32 / RATE as f32;
            let kick = 0.8 * (-t * 14.0).exp() * (TAU * (55.0 * t + 4.0 * (1.0 - (-t * 30.0).exp()))).sin();
            kick + 0.02 * (dice.roll(2001) as f32 / 1000.0 - 1.0)
        })
        .collect()
}

fn in_bits(sound: &[f32], volume: f32) -> Vec<u8> {
    sound.iter().map(|sample| (sample * volume * 128.0 + 128.0).round().clamp(0.0, 255.0) as u8).collect()
}

/// A phone that mixes 20 ms at a time and is asked for snapshots at uneven moments. Calls `take` with each of them, its time
/// in nanoseconds and the sample where it ends.
fn phone(bytes: &[u8], mut take: impl FnMut(&[u8], u64, usize)) {
    let mut dice = Dice(1);
    let (mut now, mut end) = (30_000_000_u64, 0);
    while (now / 1_000_000) as usize * 48 + 960 < bytes.len() {
        let millis = (now / 1_000_000) as usize;
        // Android knows the place only to the millisecond, and a late mixer lets it fall back a little.
        let back = if dice.roll(9) == 0 { 96 } else { 0 };
        end = (millis * 48).max(SNAPSHOT + back) - back;
        take(&bytes[end - SNAPSHOT..end], now, end);
        now += u64::from(10_000 + dice.roll(5_000)) * 1000;
    }
    assert!(end > 0);
}

#[test]
fn snapshots_become_the_sound_again_without_gaps_or_echoes() {
    let bytes = in_bits(&drums(3), 0.5);
    let (mut stitcher, mut whole, mut start) = (Stitcher::default(), Vec::new(), None);
    phone(&bytes, |snapshot, now, end| {
        start.get_or_insert(end - SNAPSHOT);
        let new = stitcher.join(snapshot, RATE, now);
        whole.extend_from_slice(&snapshot[SNAPSHOT - new..]);
    });
    let start = start.unwrap();
    assert!(whole.len() > 2 * RATE as usize);
    assert!(whole == bytes[start..start + whole.len()]);
}

#[test]
fn a_late_or_repeated_snapshot_is_harmless() {
    let bytes = in_bits(&drums(2), 0.5);
    let mut stitcher = Stitcher::default();
    let mut join = |end: usize, millis: u64| stitcher.join(&bytes[end - SNAPSHOT..end], RATE, millis * 1_000_000);
    assert_eq!(join(4000, 100), SNAPSHOT);
    assert_eq!(join(4500, 110), 500);
    // A player that has stopped leaves the last sound in Android's memory.
    assert_eq!(join(4500, 120), 0);
    assert_eq!(join(4400, 130), 0);
    assert_eq!(join(4600, 140), 100);
    // 1,920 samples have passed, and nothing connects both. Everything in the snapshot is new.
    assert_eq!(join(6600, 180), SNAPSHOT);
    // Another song after 5 ms. Only the clock can tell.
    assert_eq!(join(40_000, 185), 240);
    // Too long ago, or another device.
    assert_eq!(join(40_100, 500), SNAPSHOT);
    assert_eq!(stitcher.join(&bytes[..SNAPSHOT], 44_100, 501_000_000), SNAPSHOT);
}

#[test]
fn nothing_that_a_driver_returns_can_break_it() {
    let mut dice = Dice(3);
    let (mut sound, mut place, mut samples) = (Sound::default(), Place::default(), Vec::new());
    for i in 0..3000 {
        let size = [0, 1, 47, 48, 49, 128, 1023, 1024, 1025][dice.roll(9) as usize];
        let noisy = dice.roll(2) == 0;
        let snapshot: Vec<u8> = (0..size).map(|_| if noisy { dice.roll(256) as u8 } else { 255 }).collect();
        let rate = [0, 7999, 8000, 44_100, 48_000, 768_000, u32::MAX][dice.roll(7) as usize];
        let now = [0, i * 1_000_000, u64::MAX][dice.roll(3) as usize];
        let volume = [0.0, -1.0, 0.5, 1.0, 9.0, f32::NAN, f32::INFINITY][dice.roll(7) as usize];
        sound.hear(&snapshot, rate, now, volume);
        sound.take(&mut place, &mut samples);
        assert!(samples.len() <= RING && samples.iter().all(|sample| sample.abs() <= 1.0), "{i}");
    }
}

#[test]
fn silence_ends_the_sound_and_short_pauses_do_not() {
    let (mut sound, mut now) = (Sound::default(), 1);
    let mut heard = |sound: &mut Sound, value: u8, seconds: f32| {
        let before = sound.written;
        for _ in 0..(seconds * 100.0) as usize {
            let mut snapshot = [ZERO; SNAPSHOT];
            // Something that fits only in one place.
            snapshot[SNAPSHOT - 300] = value;
            now += 10_000_000;
            sound.hear(&snapshot, RATE, now, 1.0);
        }
        (sound.written - before) as f32 / RATE as f32
    };
    assert_eq!(heard(&mut sound, ZERO, 1.0), 0.0);
    assert!(heard(&mut sound, 200, 1.0) > 0.0);
    let rest = heard(&mut sound, ZERO, 2.0);
    assert!((0.3..0.6).contains(&rest), "{rest}");
    assert_eq!(heard(&mut sound, ZERO, 2.0), 0.0);
}

#[test]
fn the_volume_of_the_phone_does_not_make_the_music_quieter() {
    let song = drums(4);
    let highest = |true_volume: f32, told: f32| {
        let (mut sound, mut place, mut samples) = (Sound::default(), Place::default(), Vec::new());
        let mut highest = 0.0_f32;
        let mut over = 0;
        phone(&in_bits(&song, true_volume), |snapshot, now, _| {
            sound.hear(snapshot, RATE, now, told);
            sound.take(&mut place, &mut samples);
            highest = samples.iter().fold(highest, |most, sample| most.max(sample.abs()));
            over += samples.iter().filter(|sample| sample.abs() > 1.0).count();
        });
        assert_eq!(over, 0);
        highest
    };
    let usual = highest(1.0, 1.0);
    for volume in [0.5, 0.1, 0.03] {
        assert!((highest(volume, volume) / usual - 1.0).abs() < 0.2, "{volume}");
    }
    // Headphones that set their volume themselves, and a phone that says nothing about it.
    assert!((highest(1.0, 0.03) / usual - 1.0).abs() < 0.2);
    assert!(highest(0.1, 1.0) < 0.2 * usual);
}

#[test]
fn a_change_of_volume_is_followed_at_once() {
    let mut sound = Sound::default();
    let snapshot =
        |peak: u8| std::array::from_fn::<u8, SNAPSHOT, _>(|i| if i % 97 < 48 { ZERO + peak } else { ZERO - peak });
    let mut last = |peak: u8, volume: f32, now: u64| {
        sound.hear(&snapshot(peak), RATE, now * 1_000_000_000, volume);
        sound.ring[(sound.written - 1) as usize % RING].abs()
    };
    let loud = last(100, 1.0, 1);
    assert!((last(10, 0.1, 2) / loud - 1.0).abs() < 0.05);
    assert!((last(100, 1.0, 3) / loud - 1.0).abs() < 0.05);
}

/// Bluetooth devices that set their volume themselves: the samples stay as they are, whatever the phone says.
#[test]
fn a_volume_that_the_samples_do_not_follow_is_found_out_within_seconds() {
    let (seconds, change) = (20, 8);
    for loudness in [0.9, 0.2] {
        let song = in_bits(&drums(seconds), loudness);
        for (before, after) in [(0.03, 1.0), (0.1, 0.5), (0.5, 0.1), (1.0, 0.03)] {
            // The highest sample of each second, with the change and as if the volume had always been the same.
            let highest = |before: f32| {
                let (mut sound, mut place, mut samples) = (Sound::default(), Place::default(), Vec::new());
                let mut highest = vec![0.0_f32; seconds as usize + 1];
                phone(&song, |snapshot, now, _| {
                    let second = (now / 1_000_000_000) as usize;
                    sound.hear(snapshot, RATE, now, if second < change { before } else { after });
                    sound.take(&mut place, &mut samples);
                    highest[second] = samples.iter().fold(highest[second], |most, sample| most.max(sample.abs()));
                });
                highest
            };
            let (changed, always) = (highest(before), highest(after));
            for second in change + 6..seconds as usize - 1 {
                let ratio = changed[second] / always[second];
                assert!((ratio - 1.0).abs() < 0.2, "{loudness}, {before} to {after}, second {second}: {ratio}");
            }
        }
    }
}

/// When beats begin, heard as a picture with 60 images a second would.
fn beats(mut next: impl FnMut(&mut Analyser, usize) -> bool) -> Vec<f32> {
    let settings = Settings { music_enabled: true, music_mode: 1, ..Settings::default() };
    let mut analyser = Analyser::default();
    let mut found = Vec::new();
    for i in 0.. {
        if !next(&mut analyser, i) {
            return found;
        }
        if analyser.follow(1.0 / 60.0, &settings).hit > 0.0 {
            found.push(i as f32 / 60.0);
        }
    }
    unreachable!()
}

#[test]
fn snapshots_give_the_same_beats_as_the_sound_itself() {
    let song = drums(12);
    let itself = beats(|analyser, i| {
        let Some(part) = song.get(i * 800..(i + 1) * 800) else { return false };
        analyser.samples(part.iter().flat_map(|sample| [*sample; 2]), RATE, 2);
        true
    });
    assert!(itself.len() >= 20, "{}", itself.len());
    for volume in [1.0, 0.1, 0.02] {
        let bytes = in_bits(&song, 0.5 * volume);
        let mut snapshots = Vec::new();
        phone(&bytes, |snapshot, now, _| snapshots.push((snapshot.to_vec(), now)));
        let (mut sound, mut place, mut samples) = (Sound::default(), Place::default(), Vec::new());
        let mut waiting = snapshots.iter().peekable();
        let found = beats(|analyser, i| {
            let now = (i as u64 + 1) * 1_000_000_000 / 60;
            while let Some((snapshot, at)) = waiting.next_if(|(_, at)| *at <= now) {
                sound.hear(snapshot, RATE, *at, volume);
            }
            sound.take(&mut place, &mut samples);
            analyser.samples(samples.iter().flat_map(|sample| [*sample; 2]), RATE, 2);
            waiting.peek().is_some()
        });
        // The phone answers a little later than the first beat, and misses the last one.
        let wanted = itself.iter().filter(|at| (0.2..11.4).contains(*at));
        for at in wanted.clone() {
            assert!(found.iter().any(|other| (other - at).abs() < 0.04), "{volume}: {at}");
        }
        assert!(found.len() <= wanted.count() + 2, "{volume}");
    }
}

#[test]
fn each_picture_listens_at_its_own_pace_and_a_new_one_starts_now() {
    let bytes = in_bits(&drums(1), 0.5);
    let (mut sound, mut samples) = (Sound::default(), Vec::new());
    let (mut steady, mut rare) = (Place::default(), Place::default());
    let (mut first, mut second) = (0, 0);
    sound.take(&mut steady, &mut samples);
    let mut count = 0;
    phone(&bytes, |snapshot, now, _| {
        sound.hear(snapshot, RATE, now, 1.0);
        sound.take(&mut steady, &mut samples);
        first += samples.len();
        count += 1;
        if count % 5 == 0 {
            sound.take(&mut rare, &mut samples);
            second += samples.len();
        }
        let mut late = Place::default();
        sound.take(&mut late, &mut samples);
        assert!(samples.is_empty());
    });
    assert!(first > 0 && second > first / 2 && second <= first);
    // One that has slept longer than the memory lasts gets only what is left of it.
    sound.written += 10 * RING as u64;
    sound.take(&mut rare, &mut samples);
    assert_eq!(samples.len(), RING);
}

fn scene() -> Option<(Scene, Scene)> {
    let Some(path) = std::env::var_os("CROSSWAVE_PACK") else {
        eprintln!("Set CROSSWAVE_PACK to test a picture that listens");
        return None;
    };
    let load = || crosswave_gles::import::load(std::path::Path::new(&path)).unwrap();
    Some((load(), load()))
}

fn image(scene: &mut Scene, settings: &Settings) -> Frame {
    scene.advance(1.0 / 60.0, LocalTime::new(2027, 6, 1, 12.0));
    crosswave_gles::viewport::Viewport::new(settings, (1080, 2400)).frame(scene)
}

#[test]
fn a_picture_that_hears_nothing_is_the_same_as_one_that_does_not_listen() {
    let Some((mut plain, mut listens)) = scene() else { return };
    let (deaf, hears) = (Settings::default(), Settings { music_enabled: true, ..Settings::default() });
    plain.set_settings(&deaf);
    listens.set_settings(&hears);
    let (mut ear, sound) = (Ear::default(), Sound::default());
    ear.choose(&hears, false, &mut listens);
    assert!(ear.listens());
    for i in 0..120 {
        ear.hear(&sound);
        ear.follow(1.0 / 60.0, &hears, &mut listens);
        // Nothing of the visualizer is in the picture or in memory.
        assert!(image(&mut plain, &deaf) == image(&mut listens, &hears), "{i}");
    }
    assert!(ear.analyser.is_none());
}

#[test]
fn battery_saver_ends_the_colours_even_in_the_middle_of_a_song() {
    let Some((mut picture, _)) = scene() else { return };
    let settings = Settings { music_enabled: true, ..Settings::default() };
    picture.set_settings(&settings);
    let (mut ear, mut sound) = (Ear::default(), Sound::default());
    ear.choose(&settings, false, &mut picture);
    phone(&in_bits(&drums(3), 0.5), |snapshot, now, _| {
        sound.hear(snapshot, RATE, now, 1.0);
        ear.hear(&sound);
        ear.follow(1.0 / 80.0, &settings, &mut picture);
        image(&mut picture, &settings);
    });
    ear.choose(&settings, true, &mut picture);
    // From now on nobody asks the player.
    for _ in 0..60 * 10 {
        image(&mut picture, &settings);
    }
    assert!(picture.is_calm());
}

#[test]
fn only_what_plays_now_holds_the_colours_of_a_song() {
    let Some((mut picture, _)) = scene() else { return };
    let settings = Settings { music_enabled: true, ..Settings::default() };
    picture.set_settings(&settings);
    let (mut ear, mut sound) = (Ear::default(), Sound::default());
    ear.choose(&settings, false, &mut picture);
    // Somebody else may have listened before.
    sound.hear(&[200; SNAPSHOT], RATE, 1, 1.0);
    ear.hear(&sound);
    assert!(ear.trust <= 0.0);
    sound.hear(&[200; SNAPSHOT], RATE, 2, 1.0);
    ear.hear(&sound);
    assert!(ear.trust > 0.0);
    // A paused player may go on sending silence.
    sound.playing = false;
    ear.hear(&sound);
    assert!(ear.trust <= 0.0);

    // The picture was hidden, and the last snapshot is old.
    sound.playing = true;
    for playing in [false, true] {
        ear.close(&mut picture);
        ear.choose(&settings, false, &mut picture);
        ear.wake(0.0, playing, &mut sound, &mut picture);
        ear.hear(&sound);
        assert_eq!(ear.trust > 0.0, playing);
    }
    for _ in 0..61 {
        ear.hear(&sound);
        ear.follow(1.0 / 60.0, &settings, &mut picture);
    }
    assert!(ear.trust <= 0.0);
}

#[test]
fn the_colours_of_a_cover_reach_each_picture_once_and_again_after_a_change_of_the_settings() {
    let Some((mut picture, _)) = scene() else { return };
    let settings = Settings { music_enabled: true, music_color_source: 1, ..Settings::default() };
    picture.set_settings(&settings);
    let (mut ear, mut sound) = (Ear::default(), Sound::default());
    let red = extract(&[200, 20, 30, 255].repeat(64), 8, 8);
    assert!(red.is_some());
    sound.show(red);
    sound.show(red);
    assert_eq!(sound.cover.0, 1);
    ear.choose(&settings, false, &mut picture);
    ear.look(&sound, &mut picture);
    assert_eq!(ear.cover, Some(1));
    ear.choose(&settings, false, &mut picture);
    assert_eq!(ear.cover, None);
    sound.show(None);
    ear.look(&sound, &mut picture);
    assert_eq!(ear.cover, Some(2));
}

#[test]
fn a_cover_gives_the_picture_its_colours() {
    let settings = Settings { music_enabled: true, music_color_source: 1, ..Settings::default() };
    let show = |cover: Option<[u8; 4]>| {
        let (mut picture, _) = scene()?;
        picture.set_settings(&settings);
        let (mut ear, mut sound) = (Ear::default(), Sound::default());
        ear.choose(&settings, false, &mut picture);
        sound.show(cover.and_then(|pixel| extract(&pixel.repeat(64), 8, 8)));
        phone(&in_bits(&drums(2), 0.5), |snapshot, now, _| {
            sound.hear(snapshot, RATE, now, 1.0);
            ear.hear(&sound);
            ear.look(&sound, &mut picture);
            ear.follow(1.0 / 80.0, &settings, &mut picture);
            image(&mut picture, &settings);
        });
        Some(image(&mut picture, &settings))
    };
    let Some(none) = show(None) else { return };
    let red = show(Some([200, 20, 30, 255]));
    assert!(show(None).as_ref() == Some(&none) && red == show(Some([200, 20, 30, 255])));
    assert!(red != Some(none) && red != show(Some([20, 30, 200, 255])));
}

#[test]
fn a_picture_that_returns_keeps_only_the_colours_of_a_song_that_still_plays() {
    let Some((mut picture, _)) = scene() else { return };
    let settings = Settings { music_enabled: true, ..Settings::default() };
    picture.set_settings(&settings);
    let (mut ear, mut sound) = (Ear::default(), Sound::default());
    for (visit, (playing, saver)) in [(true, false), (false, false), (true, true)].into_iter().enumerate() {
        ear.choose(&settings, false, &mut picture);
        sound.playing = true;
        phone(&in_bits(&drums(3), 0.5), |snapshot, now, _| {
            sound.hear(snapshot, RATE, now + visit as u64 * 10_000_000_000, 1.0);
            ear.hear(&sound);
            ear.follow(1.0 / 80.0, &settings, &mut picture);
            image(&mut picture, &settings);
        });
        assert!(!picture.is_calm());
        ear.close(&mut picture);
        // Hours later. The listener stopped during a pause, and the new one has not said anything yet.
        sound.playing = false;
        ear.choose(&settings, saver, &mut picture);
        ear.wake(10_000.0, playing, &mut sound, &mut picture);
        let holds = playing && !saver;
        assert_eq!((picture.is_calm(), sound.playing), (!holds, holds), "{visit}");
        ear.hear(&sound);
        assert_eq!(ear.trust > 0.0, holds, "{visit}");
    }
}

#[test]
fn a_picture_moves_with_the_music_and_stops_listening_when_it_should() {
    let Some((mut picture, _)) = scene() else { return };
    let settings = Settings { music_enabled: true, ..Settings::default() };
    picture.set_settings(&settings);
    let mut ear = Ear::default();
    ear.choose(&settings, false, &mut picture);
    let mut sound = Sound::default();
    phone(&in_bits(&drums(3), 0.5), |snapshot, now, _| {
        sound.hear(snapshot, RATE, now, 1.0);
        ear.hear(&sound);
        ear.follow(1.0 / 80.0, &settings, &mut picture);
        image(&mut picture, &settings);
    });
    assert!(!picture.is_calm() && ear.last.level > 0.0);

    // Some time after the music nothing is left of it, not even the last of the light.
    for _ in 0..60 * 40 {
        ear.hear(&sound);
        ear.follow(1.0 / 60.0, &settings, &mut picture);
        image(&mut picture, &settings);
    }
    assert_eq!(ear.last, Levels::default());
    assert!(!picture.has_light(0));

    for (change, saver) in [
        (Settings { music_strength: 0.0, ..settings.clone() }, false),
        (settings.clone(), true),
        (Settings { music_enabled: false, ..settings.clone() }, false),
    ] {
        ear.choose(&settings, false, &mut picture);
        assert!(ear.listens());
        ear.choose(&change, saver, &mut picture);
        assert!(!ear.listens());
        assert_eq!(ear.analyser.is_some(), change.music_enabled);
    }
    ear.choose(&settings, false, &mut picture);
    ear.close(&mut picture);
    assert!(!ear.listens());
}
