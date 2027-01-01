//! Keeping the picture continuous when displays change groups or resume after a pause.

use crate::{Drawn, Scene};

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
