//! The output geometry and effective settings belong together. A wallpaper
//! surface and a recording each have a private scene and one output.
use crate::playback::framed;
use crosswave_core::settings::Settings;
use crosswave_scene::{
    Scene, View,
    pass::{Frame, Size},
};

#[derive(Default)]
pub struct Viewport {
    pub size: (u32, u32),
    pub settings: Settings,
}

impl Viewport {
    pub fn new(settings: &Settings, size: (u32, u32)) -> Self {
        let mut settings = framed(settings, size.0, size.1);
        // Otherwise a preset would reserve memory for light that it never shows.
        settings.adopt_preset();
        Self { size, settings }
    }

    fn shared(&self) -> View<'_> {
        View { output: 0, width: self.size.0, height: self.size.1, settings: &self.settings }
    }

    pub fn frame(&self, scene: &mut Scene) -> Frame {
        scene.frame(&self.shared())
    }

    pub fn texture_size(&self, size: Size) -> (u32, u32) {
        self.shared().size_of(size)
    }
}
