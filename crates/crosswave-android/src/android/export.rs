//! A dedicated context for the MediaCodec input surface. Kotlin owns the
//! codec, sets each presentation time and swaps on the same worker thread.
use super::{
    Env, Object, Result, boundary, egl, read,
    renderer::{Overlap, Renderer},
};
use crate::{
    import,
    video::{Recording, Timeline},
    viewport::Viewport,
};
use crosswave_core::{clock::LocalTime, settings::Settings};
use std::{cell::RefCell, path::Path};

struct Export {
    _context: egl::Context,
    recording: Recording,
    renderer: Option<Renderer>,
    overlap: Option<Overlap>,
}

impl Export {
    fn draw(&mut self) -> Result<i64> {
        let picture = self.recording.next_picture().ok_or("No more video frames")?;
        if self.renderer.is_none() {
            self.renderer = Some(Renderer::new(picture.current)?);
        }
        let renderer = self.renderer.as_mut().ok_or("Video renderer unavailable")?;
        if let Some(ahead) = picture.ahead {
            self.overlap.as_ref().ok_or("Missing video target")?.draw(
                renderer,
                picture.view,
                picture.current,
                ahead,
                picture.sample.ahead_weight,
            )?;
        } else {
            if let Some(overlap) = self.overlap.take() {
                overlap.release();
            }
            renderer.draw(picture.current, picture.view)?;
        }
        Ok(picture.sample.nanos)
    }
}

thread_local! {
    static EXPORT: RefCell<Option<Box<Export>>> = const { RefCell::new(None) };
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_beginVideo(
    env: Env,
    _: Object,
    surface: Object,
    pack: Object,
    settings: Object,
    width: i32,
    height: i32,
    fps: i32,
    date: i32,
    second: i32,
) -> i32 {
    boundary(0, || {
        if width <= 0 || height <= 0 || EXPORT.with_borrow(Option::is_some) {
            return Err("Invalid recording request");
        }
        let timeline = Timeline::new(fps as u32).ok_or("Invalid video rate")?;
        let size = (width as u32, height as u32);
        let date = date as u32;
        let time = LocalTime::new(date / 10000, date / 100 % 100, date % 100, second as f32 / 3600.);
        let view = Viewport::new(&Settings::from_text(&read(env, settings)?).0, size);
        let assets = import::load_assets(Path::new(&read(env, pack)?)).map_err(|_| "Missing video assets")?;
        let recording = Recording::new(&assets, timeline, time, view).map_err(|_| "Video scene failed")?;
        let mut context = egl::Context::new(true)?;
        context.attach(env, surface)?;
        let overlap = Some(Overlap::new(size)?);
        let export = Export { _context: context, recording, renderer: None, overlap };
        EXPORT.with_borrow_mut(|slot| *slot = Some(Box::new(export)));
        Ok(timeline.count() as i32)
    })
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_drawVideo(_: Env, _: Object) -> i64 {
    boundary(-1, || EXPORT.with_borrow_mut(|slot| slot.as_mut().ok_or("Missing recording")?.draw()))
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_crosswave_Native_endVideo(_: Env, _: Object) {
    boundary((), || {
        EXPORT.with_borrow_mut(|slot| *slot = None);
        Ok(())
    })
}
