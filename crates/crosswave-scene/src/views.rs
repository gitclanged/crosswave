//! Keeping the picture continuous when displays change groups or resume after a pause.

use crate::{Drawn, Scene, background::Fading};

/// Keep this with a view's drawn textures when the view changes scene or number.
#[derive(Clone, Copy, Default)]
pub struct History(Drawn);

impl Scene {
    pub fn history(&self, output: usize) -> History {
        History(self.outputs.get(output).copied().unwrap_or_default())
    }

    pub fn restore_history(&mut self, output: usize, history: History) {
        if self.outputs.len() <= output {
            self.outputs.resize(output + 1, Drawn::default());
        }
        self.outputs[output] = history.0;
    }

    /// Whether the picture of an output shows light that its wave has left behind, or may still show it again. Front ends need no
    /// memory for the afterglow while it does not.
    pub fn has_light(&self, output: usize) -> bool {
        self.outputs.get(output).is_some_and(|drawn| drawn.afterglow.is_some())
    }

    /// For a front end that has no textures with this light.
    pub fn forget_light(&mut self, output: usize) {
        if let Some(drawn) = self.outputs.get_mut(output) {
            drawn.afterglow = None;
        }
    }

    /// Whether nothing moves but the console's wave and sparkles: no music plays, and all that it did is over.
    pub fn is_calm(&self) -> bool {
        self.music.is_none()
            && self.show.rests()
            && self.sparks.is_none()
            && !self.colours.active()
            && self.intro.is_none()
    }

    /// Call this before the first image after the picture was hidden for so many seconds, and after any
    /// [`set_settings`](Self::set_settings).
    ///
    /// The clock has moved on, so the sky is that of the present moment at once instead of fading there. What music has left in the
    /// picture is gone if it had the time to settle. While music still plays, pass 0 to keep its colours.
    ///
    /// For a picture that is going to stand still, pass infinity: a fade would never end there, and that of the start-up
    /// would leave it black. A single image after `advance(0.0, now)` is then right.
    pub fn wake(&mut self, hidden: f32) {
        self.sky = Fading::default();
        if hidden == f32::INFINITY {
            self.intro = None;
        }
        if hidden > self.settings.music_settle {
            self.end_show();
            self.sparks = None;
            self.colours.reset();
            self.directed.clone_from(&self.settings);
            // This also forgets the afterglow.
            self.forget_textures();
        }
        for output in &mut self.outputs {
            output.slow_parts = None;
        }
    }

    /// A covered group missed the steps of the running wave. Resume in step without replaying them or replacing
    /// the sparkles and music effects that belong to this group.
    pub fn resume_with(&mut self, running: &Scene) {
        self.wave.clone_from(&running.wave);
        self.net = false;
        self.turn = running.turn;
        self.look = running.look;
        self.intro = running.intro;
        self.sky.clone_from(&running.sky);
        for output in &mut self.outputs {
            output.slow_parts = None;
        }
    }
}
