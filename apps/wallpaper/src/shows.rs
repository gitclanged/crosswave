//! Group displays only when settings or the layout change. Drawing needs just the two resulting indices.

use crosswave_assets::Assets;
use crosswave_core::{clock::LocalTime, displays, music::Analyser, settings::Settings};
use crosswave_scene::{Scene, pass::Language, timing::Timeline, views::History};

use crate::renderer::Uploads;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct Layout {
    motion: Vec<Settings>,
    views: Vec<Picture>,
}

struct Picture {
    size: (u32, u32),
    settings: Settings,
    displays: Vec<String>,
    show: usize,
}

impl Layout {
    pub fn new<'a>(shared: &Settings, displays: impl Iterator<Item = (&'a str, (u32, u32), Settings)>) -> Self {
        let mut layout = Self { motion: Vec::with_capacity(1), views: Vec::with_capacity(displays.size_hint().0) };
        for (key, size, settings) in displays {
            // Displays that only differ in their pace still show the same picture.
            let mut settings = Settings { limit_frame_rate: false, frame_rate: 0.0, ..settings };
            // And those with the same preset play the same music, whatever the user's own settings are behind it.
            settings.adopt_preset();
            if let Some(view) = layout.views.iter_mut().find(|v| v.size == size && v.settings == settings) {
                view.displays.push(key.to_owned());
                continue;
            }
            let show = layout.motion.iter().position(|s| s.same_music(&settings)).unwrap_or_else(|| {
                layout.motion.push(shared.with_music_from(&settings));
                layout.motion.len() - 1
            });
            layout.views.push(Picture { size, settings, displays: vec![key.to_owned()], show });
        }
        for (i, motion) in layout.motion.iter_mut().enumerate() {
            let members = layout.views.iter().filter(|v| v.show == i);
            *motion = displays::shared_motion(motion, members.map(|v| &v.settings));
        }
        layout
    }

    pub fn view(&self, key: &str) -> usize {
        self.views.iter().position(|v| v.displays.iter().any(|id| id == key)).expect("display in this layout")
    }

    pub fn show(&self, view: usize) -> usize {
        self.views[view].show
    }

    pub fn picture(&self, output: usize) -> crosswave_scene::View<'_> {
        let Picture { size: (width, height), settings, .. } = &self.views[output];
        crosswave_scene::View { output, width: *width, height: *height, settings }
    }

    /// A covered display needs a first picture but should not open the sound device for it.
    fn activity(&self, show: usize, screens: impl Iterator<Item = (usize, bool, bool)>) -> (bool, bool) {
        let (mut active, mut visible) = (false, false);
        for (_, drawing, seen) in screens.filter(|(view, ..)| self.show(*view) == show) {
            active |= drawing;
            visible |= seen;
        }
        (active, visible && self.motion[show].music_enabled)
    }

    fn previous(&self, old: &Self) -> (Vec<Source>, Vec<Source>) {
        let overlap = |a: &Picture, b: &Picture| a.displays.iter().any(|id| b.displays.contains(id));
        let shows = assign(&self.motion, &old.motion, Settings::same_music, |i, j| {
            self.views.iter().filter(|v| v.show == i).any(|a| old.views.iter().any(|b| b.show == j && overlap(a, b)))
        });
        let views = assign(
            &self.views,
            &old.views,
            |a, b| a.size == b.size && a.settings == b.settings,
            |i, j| overlap(&self.views[i], &old.views[j]),
        );
        (shows, views)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Keep(usize),
    Split(usize),
    New,
}

/// Reserve unchanged groups first, even when the user edited the first display. Then a slider keeps its own group
/// unless it actually splits off from a shared one.
fn assign<T>(
    new: &[T],
    old: &[T],
    equal: impl Fn(&T, &T) -> bool,
    overlap: impl Fn(usize, usize) -> bool,
) -> Vec<Source> {
    let mut sources: Vec<_> =
        new.iter().map(|a| old.iter().position(|b| equal(a, b)).map_or(Source::New, Source::Keep)).collect();
    for i in 0..new.len() {
        if sources[i] == Source::New {
            let mut candidates = (0..old.len()).filter(|&j| overlap(i, j));
            if let Some(j) = candidates.clone().find(|&j| !sources.contains(&Source::Keep(j))) {
                sources[i] = Source::Keep(j);
            } else if let Some(j) = candidates.next() {
                sources[i] = Source::Split(j);
            }
        }
    }
    sources
}

pub struct Show {
    pub scene: Box<Scene>,
    pub uploads: Uploads,
    pub timeline: Option<Box<Timeline>>,
    delay: f32,
    analyser: Option<Box<Analyser>>,
    active: bool,
    listening: bool,
    /// A new, edited or resumed show needs one frame even if its clock has not moved.
    invalidated: bool,
}

impl Show {
    pub fn new(assets: &Assets, settings: &Settings) -> crate::Result<Self> {
        let mut scene = Box::new(Scene::new(assets, Language::Hlsl)?);
        scene.set_settings(settings);
        Ok(Self {
            scene,
            uploads: Uploads::default(),
            timeline: None,
            delay: 0.,
            analyser: None,
            active: false,
            listening: false,
            invalidated: true,
        })
    }

    pub fn delay(&mut self, longest: f32) {
        // Delays are rounded to whole images, by up to half an image more.
        self.delay = longest + 9.;
        if longest > 0. {
            self.timeline.get_or_insert_default();
        } else if self.timeline.take().is_some() {
            self.scene.forget_uploads();
        }
    }

    pub fn advance(&mut self, seconds: f32, now: LocalTime) {
        if seconds == 0. && !self.invalidated {
            // Another display can ask for this same moment in a later drawing round.
            // Advancing again would both discard the shared wave and repeat the last beat.
            return;
        }
        self.invalidated = false;
        self.scene.advance(seconds, now);
        if let Some(history) = &mut self.timeline {
            history.record(&mut self.scene, seconds, self.delay);
        }
    }

    fn split(&self) -> Self {
        Self {
            scene: self.scene.clone(),
            uploads: Uploads::default(),
            timeline: None,
            delay: 0.,
            analyser: self.analyser.clone(),
            active: self.active,
            listening: self.listening,
            invalidated: true,
        }
    }
}

pub struct Shows {
    pub layout: Layout,
    pub live: Vec<Show>,
}

impl Shows {
    pub fn new(first: Show) -> Self {
        Self { layout: Layout::default(), live: vec![first] }
    }

    /// Return where the renderer can find each view's textures.
    pub fn configure(&mut self, layout: Layout) -> crate::Result<Vec<Source>> {
        // All displays were hidden. The renderer still has the fixed textures and programs.
        if self.live.is_empty()
            && let Some(settings) = layout.motion.first()
        {
            let mut first = Show::new(&crate::assets::load()?, settings)?;
            first.scene.forget_sources();
            self.live.push(first);
        }
        let (mut sources, views) = layout.previous(&self.layout);
        let history: Vec<_> = views
            .iter()
            .map(|source| match *source {
                Source::Keep(i) | Source::Split(i) => self.live[self.layout.show(i)].scene.history(i),
                Source::New => History::default(),
            })
            .collect();

        // A newly connected display starts at the running wave's position, including the fraction of a step.
        let running = self.live.iter().position(|show| show.active).unwrap_or(0);
        if self.layout.motion.is_empty() && !sources.is_empty() {
            sources[0] = Source::Keep(0);
        }
        // Take all copies before moving originals, so a split always sees the previous settings and sound.
        let copies: Vec<_> = sources
            .iter()
            .map(|source| match *source {
                Source::Keep(_) => None,
                Source::Split(i) => Some(self.live[i].split()),
                Source::New => Some(self.live[running].split()),
            })
            .collect();
        let mut old: Vec<_> = self.live.drain(..).map(Some).collect();
        for (index, (source, copy)) in sources.into_iter().zip(copies).enumerate() {
            let mut show = match source {
                Source::Keep(i) => old[i].take(),
                _ => copy,
            }
            .ok_or("a show was assigned twice")?;
            let settings = &layout.motion[index];
            show.scene.keep_outputs(0);
            let motion_changed = !matches!(source, Source::Keep(i) if self.layout.motion.get(i) == Some(settings));
            let mut changed = motion_changed;
            for (i, view) in layout.views.iter().enumerate().filter(|(_, v)| v.show == index) {
                show.scene.restore_history(i, history[i]);
                changed |= !matches!(views[i], Source::Keep(j) if self.layout.views[j].settings == view.settings);
            }
            if changed {
                show.scene.set_settings(settings);
                show.invalidated = true;
            }
            if motion_changed {
                show.timeline = None;
            }
            show.delay(
                layout.views.iter().filter(|v| v.show == index).map(|v| v.settings.desk_delay).fold(0., f32::max),
            );
            if !settings.music_enabled {
                show.analyser = None;
                show.listening = false;
            }
            self.live.push(show);
        }
        self.layout = layout;
        Ok(views)
    }

    pub fn activity(&mut self, screens: impl Iterator<Item = (usize, bool, bool)> + Clone) -> bool {
        let mut needed = false;
        let running = self.live.iter().position(|show| show.active);
        for i in 0..self.live.len() {
            let (active, listen) = self.layout.activity(i, screens.clone());
            if active
                && !self.live[i].active
                && let Some(j) = running
                && let Ok([resumed, other]) = self.live.get_disjoint_mut([i, j])
            {
                resumed.scene.resume_with(&other.scene);
            }
            let show = &mut self.live[i];
            show.invalidated |= active && !show.active;
            show.active = active;
            if show.listening && !listen {
                if let Some(analyser) = &mut show.analyser {
                    analyser.pause();
                }
                show.scene.set_music(Default::default());
            }
            show.listening = listen;
            needed |= listen;
        }
        needed
    }

    pub fn listeners(&mut self) -> impl Iterator<Item = &mut Analyser> {
        self.live.iter_mut().filter(|s| s.listening).map(|s| &mut **s.analyser.get_or_insert_default())
    }

    /// Whether any show needs to advance even at the same moment.
    pub fn needs_frame(&self) -> bool {
        self.live.iter().any(|show| show.active && show.invalidated)
    }

    /// Whether any of them wants to know if a player plays, and whether any wants the cover of its song.
    pub fn needs_player(&self) -> (bool, bool) {
        let listening = || self.live.iter().zip(&self.layout.motion).filter(|(show, _)| show.listening);
        (listening().any(|(_, motion)| motion.music_may_color()), listening().any(|(_, motion)| motion.use_cover()))
    }

    pub fn set_playing(&mut self, playing: bool) {
        self.live.iter_mut().for_each(|show| show.scene.set_playing(playing));
    }

    pub fn set_cover(&mut self, palette: Option<crosswave_core::cover::Palette>) {
        for show in self.live.iter_mut().filter(|s| s.listening) {
            show.scene.set_cover(palette);
        }
    }

    pub fn advance(&mut self, seconds: f32, now: LocalTime) {
        for (show, motion) in self.live.iter_mut().zip(&self.layout.motion).filter(|(s, _)| s.active) {
            if show.listening && seconds > 0.0 {
                let sound = show.analyser.get_or_insert_default();
                let levels = sound.follow(seconds, motion);
                show.scene.set_sound(levels, sound);
            }
            show.advance(seconds, now);
        }
    }
}
