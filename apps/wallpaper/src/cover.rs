//! Follows the player that Windows knows: whether it plays, and the colours of the cover if somebody wants them.
//!
//! The reader owns the apartment, event tokens and decoder. Neither Windows callbacks nor the render
//! thread wait for a player. Only the latest palette can reach the drawing thread.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
    thread::{self, Thread},
    time::{Duration, Instant},
};

use crosswave_core::cover::{Palette, SIDE, extract};
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::{
        Foundation::{E_ABORT, E_INVALIDARG},
        Graphics::Imaging::*,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream},
            WinRT::{CreateStreamOverRandomAccessStream, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
    },
    core::{Error, Result, RuntimeType},
};

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    changed: AtomicBool,
    ready: AtomicBool,
    playing: AtomicBool,
    palette: Mutex<Option<Palette>>,
}

impl Shared {
    fn send(&self, palette: Option<Palette>) {
        if let Ok(mut slot) = self.palette.lock() {
            *slot = palette;
            self.ready.store(true, Ordering::Release);
        }
    }
}

pub struct Reader {
    shared: Arc<Shared>,
    worker: Option<Thread>,
    /// Whether it also reads the covers.
    pub covers: bool,
    /// The palette of the present song, if it has one. Nothing until the first answer.
    pub current: Option<Option<Palette>>,
}

impl Reader {
    pub fn start(covers: bool) -> Self {
        let shared = Arc::<Shared>::default();
        let state = shared.clone();
        let worker = thread::Builder::new()
            .name("player".into())
            .spawn(move || {
                // SAFETY: A new thread. All local Windows objects drop before the apartment closes.
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
                    follow(&state, covers);
                    // SAFETY: Balance the successful initialisation on this thread.
                    unsafe { RoUninitialize() };
                }
            })
            .ok()
            .map(|handle| handle.thread().clone());
        Self { shared, worker, covers, current: None }
    }

    /// Whether any player says that it is playing.
    pub fn playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn changed(&mut self) -> bool {
        if self.shared.ready.load(Ordering::Acquire)
            && let Ok(slot) = self.shared.palette.try_lock()
        {
            self.shared.ready.store(false, Ordering::Relaxed);
            self.current = Some(*slot);
            return true;
        }
        false
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(worker) = &self.worker {
            worker.unpark();
        }
    }
}

struct Events {
    shared: Arc<Shared>,
    worker: Thread,
}

impl Wake for Events {
    fn wake(self: Arc<Self>) {
        self.worker.unpark();
    }
}

impl Events {
    fn handler<A: RuntimeType, B: RuntimeType>(self: &Arc<Self>) -> TypedEventHandler<A, B> {
        let events = self.clone();
        TypedEventHandler::new(move |_, _| {
            events.shared.changed.store(true, Ordering::Release);
            events.worker.unpark();
            Ok(())
        })
    }

    /// Unlike a blocking join, this wait also ends when the last display goes away.
    fn finish<T>(self: &Arc<Self>, request: impl IntoFuture<Output = Result<T>>) -> Result<T> {
        let waker = Waker::from(self.clone());
        let mut future = std::pin::pin!(request.into_future());
        let until = Instant::now() + Duration::from_secs(5);
        while !self.shared.stop.load(Ordering::Acquire) {
            if let Poll::Ready(result) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
                return result;
            }
            let Some(left) = until.checked_duration_since(Instant::now()) else { break };
            thread::park_timeout(left);
        }
        Err(E_ABORT.into())
    }

    fn interrupted(&self) -> bool {
        self.shared.stop.load(Ordering::Acquire) || self.shared.changed.load(Ordering::Acquire)
    }

    fn delay(&self, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        while !self.interrupted()
            && let Some(left) = until.checked_duration_since(Instant::now())
        {
            thread::park_timeout(left);
        }
    }
}

struct Player {
    session: Session,
    media: Option<i64>,
    playback: Option<i64>,
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(token) = self.media {
            let _ = self.session.RemoveMediaPropertiesChanged(token);
        }
        if let Some(token) = self.playback {
            let _ = self.session.RemovePlaybackInfoChanged(token);
        }
    }
}

/// The player that plays, or else the one that Windows would control. And whether it plays.
fn select(manager: &Manager, events: &Arc<Events>, players: &mut Vec<Player>) -> (Option<Session>, bool) {
    let current = manager.GetCurrentSession().ok();
    let mut sessions = Vec::new();
    if let Ok(list) = manager.GetSessions() {
        for i in 0..list.Size().unwrap_or(0) {
            if let Ok(session) = list.GetAt(i) {
                sessions.push(session);
            }
        }
    }
    if let Some(session) = &current
        && !sessions.contains(session)
    {
        sessions.push(session.clone());
    }
    // A player in the background can start playing without becoming the current session.
    players.retain(|p| sessions.contains(&p.session));
    for session in &sessions {
        if !players.iter().any(|p| p.session == *session) {
            players.push(Player {
                media: session.MediaPropertiesChanged(&events.handler()).ok(),
                playback: session.PlaybackInfoChanged(&events.handler()).ok(),
                session: session.clone(),
            });
        }
    }
    // Between two songs, the next one is as good as playing.
    let playing = |s: &Session| {
        let status = s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus());
        status.is_ok_and(|status| matches!(status, Status::Playing | Status::Changing))
    };
    if current.as_ref().is_some_and(playing) {
        return (current, true);
    }
    match sessions.into_iter().find(playing) {
        Some(session) => (Some(session), true),
        None => (current, false),
    }
}

/// Soon after the PC starts, or while it is very busy, Windows may not answer.
fn follow(shared: &Arc<Shared>, covers: bool) {
    let mut pause = 2;
    while let Err(error) = read(shared, covers) {
        shared.playing.store(false, Ordering::Relaxed);
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        if pause == 2 {
            crate::log!("player: {error}");
            shared.send(None);
        }
        let until = Instant::now() + Duration::from_secs(pause);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            thread::park_timeout(left);
            if shared.stop.load(Ordering::Acquire) {
                return;
            }
        }
        pause = (3 * pause).min(60);
    }
}

fn read(shared: &Arc<Shared>, covers: bool) -> Result<()> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("CROSSWAVE_COVER_FILE").filter(|_| covers) {
        shared.send(file(&path).ok());
        return Ok(());
    }
    let events = Arc::new(Events { shared: shared.clone(), worker: thread::current() });
    let manager = events.finish(Manager::RequestAsync()?)?;
    let current = manager.CurrentSessionChanged(&events.handler()).ok();
    let sessions = manager.SessionsChanged(&events.handler()).ok();
    let mut players = Vec::new();
    let mut previous = None;
    while !shared.stop.load(Ordering::Acquire) {
        shared.changed.store(false, Ordering::Release);
        let (session, playing) = select(&manager, &events, &mut players);
        shared.playing.store(playing, Ordering::Relaxed);
        // A single notification can precede the thumbnail. Give an empty or unchanged result two
        // chances to catch up. Another event supersedes even a read already in flight.
        for delay in [80, 220, 500].into_iter().filter(|_| covers) {
            events.delay(delay);
            if events.interrupted() {
                break;
            }
            let palette = session.as_ref().and_then(|s| thumbnail(s, &events).ok());
            if events.interrupted() {
                break;
            }
            if session.is_none() || delay == 500 || (palette.is_some() && previous != Some(palette)) {
                if previous != Some(palette) {
                    shared.send(palette);
                    previous = Some(palette);
                }
                break;
            }
        }
        while !events.interrupted() {
            thread::park();
        }
    }
    if let Some(token) = current {
        let _ = manager.RemoveCurrentSessionChanged(token);
    }
    if let Some(token) = sessions {
        let _ = manager.RemoveSessionsChanged(token);
    }
    Ok(())
}

fn thumbnail(session: &Session, events: &Arc<Events>) -> Result<Palette> {
    let properties = events.finish(session.TryGetMediaPropertiesAsync()?)?;
    let art = events.finish(properties.Thumbnail()?.OpenReadAsync()?)?;
    let bytes = art.Size()?;
    // SAFETY: The local WinRT stream stays alive until after its IStream adapter is released.
    let stream = unsafe { CreateStreamOverRandomAccessStream(&art)? };
    decode(&stream, bytes)
}

#[cfg(debug_assertions)]
pub fn file(path: &std::ffi::OsStr) -> Result<Palette> {
    let size = std::fs::metadata(path).map_err(|_| Error::from(E_INVALIDARG))?.len();
    // SAFETY: COM is initialised on both capture and reader threads. WIC opens a terminated path read-only.
    unsafe {
        let stream = factory()?.CreateStream()?;
        stream
            .InitializeFromFilename(&windows::core::HSTRING::from(path), windows::Win32::Foundation::GENERIC_READ.0)?;
        decode(&stream, size)
    }
}

fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: The calling thread has initialised COM for the lifetime of the factory.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn decode(stream: &IStream, bytes: u64) -> Result<Palette> {
    if !(1..=8 * 1024 * 1024).contains(&bytes) {
        return Err(E_INVALIDARG.into());
    }
    let mut pixels = [0u8; SIDE * SIDE * 4];
    // SAFETY: Bound the stream itself as well as its reported size. Each source outlives its
    // consumer. CopyPixels has room for every row of the fixed-size straight RGBA bitmap.
    unsafe {
        let factory = factory()?;
        let part = factory.CreateStream()?;
        part.InitializeFromIStreamRegion(stream, 0, bytes)?;
        let decoder = factory.CreateDecoderFromStream(&part, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
            return Err(E_INVALIDARG.into());
        }
        let small = factory.CreateBitmapScaler()?;
        small.Initialize(&frame, SIDE as u32, SIDE as u32, WICBitmapInterpolationModeFant)?;
        let rgba = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &small)?;
        rgba.CopyPixels(std::ptr::null(), SIDE as u32 * 4, &mut pixels)?;
    }
    extract(&pixels, SIDE, SIDE).ok_or_else(|| Error::from(E_INVALIDARG))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wic_rejects_truncated_and_oversized_input() {
        let _com = crate::win::Com::init().unwrap();
        // A single red BGR texel and row padding. No fixture or file on disk.
        let mut bmp = [0u8; 58];
        bmp[..2].copy_from_slice(b"BM");
        for (i, value) in [(2, 58), (10, 54), (14, 40), (18, 1), (22, 1), (26, 1), (28, 24), (56, 255)] {
            bmp[i] = value;
        }
        let check = |bytes: &[u8], size| {
            // SAFETY: The stream and decoder are released before their backing slice.
            unsafe {
                let stream = factory()?.CreateStream()?;
                stream.InitializeFromMemory(bytes)?;
                decode(&stream, size)
            }
        };
        let p = check(&bmp, 58).unwrap();
        assert_eq!(p.swatches()[0].colour, crosswave_core::settings::Rgb::hex(0xff0000));
        for bad in [0, 8, 8 * 1024 * 1024 + 1, u64::MAX] {
            assert!(check(&bmp, bad).is_err());
        }
        bmp[18..22].copy_from_slice(&4097u32.to_le_bytes());
        assert!(check(&bmp, 58).is_err());
    }
}
