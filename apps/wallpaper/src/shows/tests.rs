use super::*;
use Source::{Keep, New, Split};
use crosswave_core::settings::MUSIC_MANUAL;
use crosswave_scene::pass::Frame;

fn layout(displays: &[(&str, &Settings)]) -> Layout {
    Layout::new(&Settings::default(), displays.iter().map(|&(id, s)| (id, (1280, 720), s.clone())))
}

fn music() -> Settings {
    Settings { music_enabled: true, music_mode: MUSIC_MANUAL, ..Settings::default() }
}

#[test]
fn views_share_motion_by_music_and_take_only_the_sparkles_they_need() {
    let a = Settings { sparkle_count: 0.4, ..music() };
    let b = Settings { sparkle_count: 2., hue_shift: 20., ..a.clone() };
    let c = Settings { limit_frame_rate: true, frame_rate: 30., ..a.clone() };
    let d = Settings { music_wave_range: 1, ..a.clone() };
    let e = Settings { sparkles_enabled: false, sparkle_count: 5., ..d.clone() };
    let f = Settings { music_enabled: false, ..e.clone() };
    let result = layout(&[("A", &a), ("B", &b), ("C", &c), ("D", &d), ("E", &e), ("F", &f)]);
    assert_eq!(result.views.len(), 5);
    assert_eq!(result.view("A"), result.view("C"));
    assert_eq!(result.views.iter().map(|v| v.show).collect::<Vec<_>>(), [0, 0, 1, 1, 2]);
    assert_eq!(result.motion.len(), 3);
    assert_eq!(result.motion[0].sparkle_count, 2.);
    assert_eq!(result.motion[0].hue_shift, 0.);
    assert_eq!(result.motion[1].sparkle_count, 0.4);
    assert!(!result.motion[2].sparkles_enabled);
}

#[test]
fn a_split_reuses_the_unchanged_show_then_the_slider_keeps_both() {
    let normal = music();
    let mut edit = Settings { music_strength: 0.7, ..music() };
    let shared = layout(&[("A", &normal), ("B", &normal)]);
    let mut apart = layout(&[("A", &edit), ("B", &normal)]);
    let split = vec![Split(0), Keep(0)];
    assert_eq!(apart.previous(&shared), (split.clone(), split));
    for i in 1..20 {
        edit.music_strength = i as f32 * 0.05;
        let next = layout(&[("A", &edit), ("B", &normal)]);
        let keep = vec![Keep(0), Keep(1)];
        assert_eq!(next.previous(&apart), (keep.clone(), keep));
        apart = next;
    }
    assert_eq!(shared.previous(&apart), (vec![Keep(1)], vec![Keep(1)]));
}

#[test]
fn plugging_in_reordering_and_hiding_leave_the_other_displays_alone() {
    let a = Settings::default();
    let b = music();
    let c = Settings { music_smoothness: 0.9, ..music() };
    let before = layout(&[("A", &a), ("B", &b)]);
    let after = layout(&[("C", &c), ("B", &b), ("A", &a)]);
    assert_eq!(after.previous(&before).0, [New, Keep(1), Keep(0)]);
    let one = layout(&[("A", &a)]);
    assert_eq!(one.previous(&after).0, [Keep(2)]);
    let none = layout(&[]);
    assert!(none.previous(&one).0.is_empty());
    assert_eq!(before.previous(&none).0, [New, New]);
    let two = layout(&[("B", &b), ("D", &b)]);
    assert_eq!(two.previous(&before).0, [Keep(1)]);
}

#[test]
fn only_visible_listeners_need_sound_even_for_the_first_picture() {
    let plain = Settings::default();
    let loud = music();
    let different = Settings { wave_scale: 1.5, ..loud.clone() };
    let plan = layout(&[("A", &plain), ("B", &loud), ("C", &different)]);
    let activity =
        |i, first, b, c| plan.activity(i, [(0, true, true), (1, b || first, b), (2, c || first, c)].into_iter());
    assert_eq!(activity(0, false, true, true), (true, false));
    assert_eq!(activity(1, true, false, false), (true, false));
    assert_eq!(activity(1, false, false, false), (false, false));
    assert_eq!(activity(1, false, true, false), (true, true));
    assert_eq!(activity(1, false, false, true), (true, true));
    assert_eq!(activity(1, false, true, true), (true, true));
}

fn start() -> Option<Shows> {
    if std::env::var_os("CROSSWAVE_PACK").is_none() {
        eprintln!("Set CROSSWAVE_PACK to run the display scene checks.");
        return None;
    }
    let mut show = Show::new(&crate::assets::load().unwrap(), &Settings::default()).unwrap();
    show.scene.forget_sources();
    Some(Shows::new(show))
}

const DT: f32 = 1. / 60.;

#[test]
fn the_desk_shares_every_pass_until_delays_diverge_and_releases_history_at_zero() {
    let Some(mut shows) = start() else { return };
    let shared = Settings { seamless: true, ..music() };
    let plan = |delay| {
        Layout::new(
            &shared,
            [("L", 0.), ("M", delay), ("R", 0.)]
                .into_iter()
                .map(|(id, desk_delay)| (id, (2611, 881), Settings { desk_delay, ..shared.clone() })),
        )
    };
    shows.configure(plan(0.)).unwrap();
    assert_eq!(shows.layout.views.len(), 1);
    assert!(shows.live[0].timeline.is_none());
    shows.configure(plan(13.)).unwrap();
    assert_eq!(shows.live.len(), 1);
    assert_eq!(shows.layout.views.len(), 2);
    assert_eq!(shows.layout.view("L"), shows.layout.view("R"));
    assert!(shows.live[0].timeline.is_some());
    shows.configure(plan(0.)).unwrap();
    assert!(shows.live[0].timeline.is_none());
}

#[test]
fn only_the_visible_album_display_needs_the_reader() {
    let Some(mut shows) = start() else { return };
    let normal = music();
    let cover = Settings { music_color_source: 1, ..music() };
    let off = Settings { music_enabled: false, ..cover.clone() };
    shows.configure(layout(&[("A", &normal), ("B", &cover), ("C", &off)])).unwrap();
    for (draw, visible) in [(true, false), (true, true), (false, false)] {
        assert!(shows.activity([(0, true, true), (1, draw, visible), (2, true, true)].into_iter()));
        assert_eq!(shows.needs_player(), (true, visible));
    }
    // Nobody has to ask the player for a display that keeps the user's own colours.
    let own = Settings { music_color_source: 2, ..music() };
    shows.configure(layout(&[("A", &own)])).unwrap();
    assert!(shows.activity([(0, true, true)].into_iter()));
    assert_eq!(shows.needs_player(), (false, false));
}

fn now() -> LocalTime {
    LocalTime::new(2027, 1, 1, 12.)
}

fn frame(shows: &mut Shows, view: usize) -> Frame {
    let show = shows.layout.show(view);
    shows.live[show].scene.frame(&shows.layout.picture(view))
}

#[test]
fn a_second_round_at_the_same_moment_reuses_the_wave() {
    use crate::pacing::Animation;
    use std::time::{Duration, Instant};

    let Some(mut shows) = start() else { return };
    let settings = Settings { seamless: true, ..music() };
    shows.configure(layout(&[("A", &settings), ("B", &settings)])).unwrap();
    // Supply the same hit to both scenes without opening an analyser.
    shows.activity([(0, true, false), (0, true, false)].into_iter());
    let mut reference = shows.live[0].scene.clone();
    let (mut clock, mut fast, mut slow) = (Animation::default(), Animation::default(), Animation::default());
    let start = Instant::now();
    slow.tick(start, 60);
    for ms in [0, 18] {
        fast.tick(start + Duration::from_millis(ms), 500);
        let dt = clock.follow(&fast, None);
        if dt > 0. {
            let hit = crosswave_core::music::Levels { hit: 1., beat: 1., bass: 1., level: 1., ..Default::default() };
            reference.set_music(hit);
            shows.live[0].scene.set_music(hit);
        }
        reference.advance(dt, now());
        shows.advance(dt, now());
        assert!(frame(&mut shows, 0) == reference.frame(&shows.layout.picture(0)));
    }
    // The 60 Hz display wakes later, but its picture is already due.
    let later = start + Duration::from_millis(19);
    slow.tick(later, 60);
    let dt = clock.follow(&slow, fast.next(later, 500, 500));
    assert_eq!(dt, 0.);
    assert!(!shows.needs_frame());
    shows.advance(dt, now());
    let repeat = frame(&mut shows, 0);
    assert!(repeat.uploads.is_empty());
    assert!(repeat.passes.iter().all(|p| p.output == crosswave_scene::pass::Output::Screen));
    assert!(repeat == reference.frame(&shows.layout.picture(0)));
}

#[test]
fn editing_a_still_picture_advances_it_once() {
    let Some(mut shows) = start() else { return };
    let mut reference = shows.live[0].scene.clone();
    for boot_intro in [false, true] {
        let settings = Settings { boot_intro, ..Settings::default() };
        let plan = Layout::new(&settings, [("A", (1280, 720), settings.clone())].into_iter());
        shows.configure(plan).unwrap();
        shows.activity([(0, true, true)].into_iter());
        assert!(shows.needs_frame());
        reference.set_settings(&settings);
        reference.advance(0., now());
        for _ in 0..2 {
            shows.advance(0., now());
            assert!(!shows.needs_frame());
            assert!(frame(&mut shows, 0) == reference.frame(&shows.layout.picture(0)));
        }
    }
}

#[test]
fn shared_frames_match_one_scene_and_splitting_does_not_interrupt_it() {
    let Some(mut shows) = start() else { return };
    let settings = music();
    let mut reference = shows.live[0].scene.clone();
    reference.set_settings(&settings);
    let mut analyser = Analyser::default();
    let packet: Vec<_> = (0..800).map(|i| (i as f32 * std::f32::consts::TAU / 800.).sin() * 0.25).collect();
    let shared = || layout(&[("A", &settings), ("B", &settings)]);
    shows.configure(shared()).unwrap();
    let original = std::ptr::from_ref(&*shows.live[0].scene);
    assert!(shows.activity([(0, true, true), (0, true, true)].into_iter()));
    let mut edited = Settings { music_wave_range: 1, ..settings.clone() };
    let mut split = None;
    for i in 0..120 {
        if (60..90).contains(&i) {
            edited.music_strength = (i - 59) as f32 / 20.;
            shows.configure(layout(&[("A", &edited), ("B", &settings)])).unwrap();
            assert!(shows.activity([(0, true, true), (1, true, true)].into_iter()));
            let current = std::ptr::from_ref(&*shows.live[0].scene);
            assert_ne!(current, original);
            assert_eq!(*split.get_or_insert(current), current);
        } else if i == 90 {
            shows.configure(shared()).unwrap();
            assert!(shows.activity([(0, true, true), (0, true, true)].into_iter()));
        }
        let b = shows.layout.view("B");
        assert_eq!(std::ptr::from_ref(&*shows.live[shows.layout.show(b)].scene), original);
        assert_eq!(shows.live.len(), if (60..90).contains(&i) { 2 } else { 1 });
        assert_eq!(shows.listeners().count(), shows.live.len());
        for sound in shows.listeners() {
            sound.pcm(&packet, 48_000, 1);
        }
        analyser.pcm(&packet, 48_000, 1);
        reference.set_sound(analyser.follow(DT, &settings), &analyser);
        reference.advance(DT, now());
        shows.advance(DT, now());
        let expected =
            reference.frame(&crosswave_scene::View { output: 0, width: 1280, height: 720, settings: &settings });
        let kept = frame(&mut shows, b);
        assert!(kept == expected, "frame {i}");
        if b != 0 {
            let different = frame(&mut shows, 0);
            assert!(different != kept);
            assert_eq!(shows.live[0].analyser.as_ref().unwrap().settings().music_wave_range, 1);
        }
    }
    shows.configure(layout(&[])).unwrap();
    assert!(shows.live.is_empty());
    shows.configure(shared()).unwrap();
    assert_eq!(shows.live.len(), 1);
}

#[test]
fn a_new_show_starts_at_the_same_wave_and_only_listens_while_visible() {
    let Some(mut shows) = start() else { return };
    let plain = Settings::default();
    let active = music();
    shows.configure(layout(&[("A", &plain)])).unwrap();
    assert!(!shows.activity([(0, true, true)].into_iter()));
    for _ in 0..35 {
        shows.advance(0.013, now());
    }
    shows.configure(layout(&[("A", &plain), ("B", &active)])).unwrap();
    assert!(shows.activity([(0, true, true), (1, true, true)].into_iter()));
    shows.advance(DT, now());
    assert!(frame(&mut shows, 0) == frame(&mut shows, 1));
    assert_eq!(shows.listeners().count(), 1);
    assert!(!shows.activity([(0, true, true), (1, false, false)].into_iter()));
    assert_eq!(shows.listeners().count(), 0);
    assert!(!shows.live[1].active);
    for _ in 0..37 {
        shows.advance(DT, now());
        frame(&mut shows, 0);
    }
    assert!(shows.activity([(0, true, true), (1, true, true)].into_iter()));
    assert_eq!(shows.listeners().count(), 1);
    shows.advance(DT, now());
    let net = shows.live[0].scene.textures().iter().position(|t| t.name == "net").unwrap();
    let wave = |f: Frame| f.uploads.into_iter().find(|u| u.texture == net).unwrap();
    assert!(wave(frame(&mut shows, 0)) == wave(frame(&mut shows, 1)));
}

#[test]
fn several_shows_at_startup_listen_once_each_and_pause_independently() {
    let Some(mut shows) = start() else { return };
    let shared = music();
    let bass = Settings { music_wave_range: 1, ..shared.clone() };
    let plain = Settings { music_enabled: false, ..shared.clone() };
    let screens = [("A", &bass), ("B", &shared), ("C", &plain), ("D", &bass)];
    shows.configure(Layout::new(&shared, screens.map(|(id, s)| (id, (1280, 720), s.clone())).into_iter())).unwrap();
    assert_eq!(shows.live.len(), 3);
    let visibility = |a, b, d| [(0, a, a), (1, b, b), (2, true, true), (0, d, d)].into_iter();
    assert!(shows.activity(visibility(true, true, true)));
    assert_eq!(shows.listeners().count(), 2);
    assert!(shows.activity(visibility(false, true, true)));
    assert_eq!(shows.listeners().count(), 2);
    assert!(shows.activity(visibility(false, true, false)));
    assert_eq!(shows.listeners().count(), 1);
    assert!(!shows.activity(visibility(false, false, false)));
    assert_eq!(shows.listeners().count(), 0);
    assert!(shows.live[2].active);
}
