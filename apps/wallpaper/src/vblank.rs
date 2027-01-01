//! The refresh of a display that is slower than another one.
//!
//! Windows takes images for all displays at the pace of the fastest. Without this, a 60 Hz display next to one with
//! 500 Hz would get more than 400 images per second, and drawing those holds up the fast one.
use crate::{display::Display, win::Handle};
use std::{
    sync::{
        Arc,
        mpsc::{SyncSender, sync_channel},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::E_FAIL,
        Graphics::Dxgi::*,
        System::Threading::{CreateEventW, SetEvent},
    },
    core::{Error, Result},
};

struct Signal(Handle);
// SAFETY: An event handle can be waited for and set from every thread.
unsafe impl Send for Signal {}
// SAFETY: As above. Nothing changes the handle itself.
unsafe impl Sync for Signal {}

impl Signal {
    fn set(&self) {
        let Self(Handle(event)) = self;
        // SAFETY: Live for as long as this object.
        unsafe {
            let _ = SetEvent(*event);
        }
    }
}

/// Waits for refreshes on a thread of its own, because Windows has no handle for them. It sleeps without requests.
pub struct Refresh {
    signal: Arc<Signal>,
    /// Dropping it ends the thread.
    requests: SyncSender<()>,
}

fn output(name: &[u16; 32]) -> Option<IDXGIOutput> {
    // SAFETY: Enumeration gives owned references and ends with an error.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let adapters = (0..).map_while(|i| factory.EnumAdapters1(i).ok());
        adapters
            .flat_map(|adapter| (0..).map_while(move |i| adapter.EnumOutputs(i).ok()))
            .find(|output| output.GetDesc().is_ok_and(|d| d.DeviceName == *name))
    }
}

impl Refresh {
    pub fn new(display: &Display) -> Result<Self> {
        // SAFETY: An unnamed event that resets itself. It starts set, so that the first image comes at once.
        let signal = Arc::new(Signal(Handle::new(unsafe { CreateEventW(None, false, true, None)? })?));
        let (name, theirs) = (display.source, signal.clone());
        let period = Duration::from_secs_f64(1. / f64::from(display.hz.max(1)));
        let (requests, asked) = sync_channel::<()>(1);
        std::thread::Builder::new()
            .name("refresh".into())
            .spawn(move || {
                let output = output(&name);
                while asked.recv().is_ok() {
                    // SAFETY: A live output. The call fails when the display is gone or asleep.
                    if !output.as_ref().is_some_and(|output| unsafe { output.WaitForVBlank() }.is_ok()) {
                        std::thread::sleep(period);
                    }
                    theirs.set();
                }
            })
            .map_err(|_| Error::from(E_FAIL))?;
        Ok(Self { signal, requests })
    }

    pub fn event(&self) -> &Handle {
        &self.signal.0
    }

    /// Asks for the next refresh. A request that is still open serves this one as well.
    pub fn request(&self) {
        let _ = self.requests.try_send(());
    }
}
