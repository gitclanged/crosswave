//! WASAPI shared loopback. Only device setup runs on a short-lived helper. The render
//! thread owns the capture service, drains it once per round and never waits for audio.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};
use std::time::{Duration, Instant};

use crate::shows::Shows;
use crosswave_core::music::Analyser;
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG, PROPERTYKEY},
        Media::{
            Audio::*,
            KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE},
            Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT},
        },
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree},
    },
    core::{AgileReference, Error, GUID, PCWSTR, Result},
};
use windows_core::implement;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct Music {
    opening: Option<Receiver<Result<Opened>>>,
    source: Option<Source>,
    retry: Option<Instant>,
}

impl Music {
    pub fn poll(&mut self, now: Instant, shows: &mut Shows) {
        if let Err(error) = self.read(now, shows) {
            self.source = None;
            self.opening = None;
            self.retry = Some(now + Duration::from_secs(3));
            crate::log!("music unavailable, retrying: {error}");
        }
    }

    fn read(&mut self, now: Instant, shows: &mut Shows) -> Result<()> {
        if let Some(source) = &mut self.source {
            if !source.outdated.load(Ordering::Relaxed) {
                return source.drain(shows);
            }
            crate::log!("music output changed");
            self.source = None;
        }
        if let Some(opening) = &self.opening {
            match opening.try_recv() {
                Ok(opened) => {
                    self.opening = None;
                    self.source = Some(Source::attach(opened?)?);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return Err(E_FAIL.into()),
            }
        } else if self.retry.is_none_or(|retry| now >= retry) {
            let (tx, rx) = mpsc::sync_channel(1);
            // Dropping the receiver on pause also discards an outstanding open, without a join.
            std::thread::Builder::new()
                .name("audio setup".into())
                .spawn(move || {
                    // SAFETY: A fresh thread. Balance this after all local COM references drop.
                    if let Err(error) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() } {
                        let _ = tx.send(Err(error));
                        return;
                    }
                    let _com = crate::win::Com;
                    let _ = tx.send(Opened::open());
                })
                .map_err(|_| Error::from(E_FAIL))?;
            self.opening = Some(rx);
        }
        Ok(())
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: Both caller threads initialise COM for the lifetime of their objects.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
}

fn output(devices: &IMMDeviceEnumerator) -> Result<(IMMDevice, String)> {
    // SAFETY: The endpoint supplies a task-allocated, terminated ID. Copy before freeing it.
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let id = device.GetId()?;
        if id.is_null() {
            return Err(E_FAIL.into());
        }
        let name = id.to_string();
        CoTaskMemFree(Some(id.0.cast()));
        Ok((device, name.map_err(|_| Error::from(E_FAIL))?))
    }
}

struct Opened {
    client: AgileReference<IAudioClient>,
    id: String,
    format: Format,
}

impl Opened {
    fn open() -> Result<Self> {
        let start = Instant::now();
        let (device, id) = output(&enumerator()?)?;
        // SAFETY: The device is live, and no activation options are needed for loopback.
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_INPROC_SERVER, None)? };
        // SAFETY: WASAPI allocates the header and cbSize extra bytes. Use the exact
        // mix format for a 200 ms buffer, then free it even if initialisation failed.
        let format = unsafe {
            let mix = client.GetMixFormat()?;
            if mix.is_null() {
                return Err(E_FAIL.into());
            }
            let header = *mix;
            let subtype = if u32::from(header.wFormatTag) == WAVE_FORMAT_EXTENSIBLE
                && usize::from(header.cbSize) >= size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()
            {
                Some((*mix.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat)
            } else {
                None
            };
            let format = Format::parse(header, subtype).and_then(|format| {
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, mix, None)?;
                Ok(format)
            });
            CoTaskMemFree(Some(mix.cast()));
            format?
        };
        // SAFETY: Initialisation succeeded. Starting can also take several milliseconds.
        unsafe { client.Start()? };
        // Marshal between apartments. GetService and its matching release both belong to the renderer.
        let client = AgileReference::new(&client)?;
        crate::log!("music device opened in {:.2?}: {format:?}", start.elapsed());
        Ok(Self { client, id, format })
    }
}

/// Hears from Windows when the sound goes somewhere else. Asking takes longer than a fast display shows an image, so doing
/// that again and again would make the wave stumble.
#[implement(IMMNotificationClient)]
struct Listener(Arc<AtomicBool>);

// Windows calls these on a thread of its own.
impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if (flow, role) == (eRender, eMultimedia) {
            self.0.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

struct Source {
    // Release the service before its client.
    capture: IAudioCaptureClient,
    client: IAudioClient,
    devices: IMMDeviceEnumerator,
    listener: IMMNotificationClient,
    /// Whether the sound goes to another device now.
    outdated: Arc<AtomicBool>,
    format: Format,
    capacity: u32,
    received: bool,
}

impl Source {
    fn attach(opened: Opened) -> Result<Self> {
        let start = Instant::now();
        let client = opened.client.resolve()?;
        let devices = enumerator()?;
        // SAFETY: The client was initialised for shared loopback and is now local to this apartment.
        let (capture, capacity) = unsafe { (client.GetService()?, client.GetBufferSize()?) };
        let outdated = Arc::<AtomicBool>::default();
        let listener: IMMNotificationClient = Listener(outdated.clone()).into();
        // SAFETY: The listener stays alive until `drop` has taken it off this list again.
        unsafe { devices.RegisterEndpointNotificationCallback(&listener)? };
        let source =
            Self { capture, client, devices, listener, outdated, format: opened.format, capacity, received: false };
        // It may have changed since it was opened, before anybody listened.
        if output(&source.devices)?.1 != opened.id {
            source.outdated.store(true, Ordering::Relaxed);
        }
        crate::log!("music loopback attached in {:.2?}", start.elapsed());
        Ok(source)
    }

    fn drain(&mut self, shows: &mut Shows) -> Result<()> {
        // Bound the work after a stall, even if packets keep arriving while we read.
        for _ in 0..32 {
            let mut data = std::ptr::null_mut();
            let (mut frames, mut flags) = (0, 0);
            // SAFETY: Writable result slots. An empty shared-mode buffer returns
            // success with zero frames and does not require ReleaseBuffer.
            unsafe { self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)? };
            if frames == 0 {
                break;
            }
            let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
            let bytes = (frames as usize).checked_mul(self.format.stride);
            let valid = frames <= self.capacity && bytes.is_some_and(|n| n <= isize::MAX as usize);
            if valid && !silent && !data.is_null() {
                // SAFETY: GetBuffer owns exactly frames * nBlockAlign readable bytes until
                // the matching release. A silent packet has no readable data.
                let packet = unsafe { std::slice::from_raw_parts(data, frames as usize * self.format.stride) };
                // Some drivers keep returning unflagged zeroes while the output is idle.
                if self.format.sample == Sample::U8 || packet.iter().any(|&b| b != 0) {
                    for analyser in shows.listeners() {
                        self.format.feed(packet, analyser);
                    }
                }
            }
            // SAFETY: One matching release for the entire non-empty packet on the same thread.
            unsafe { self.capture.ReleaseBuffer(frames)? };
            if !valid || (!silent && data.is_null()) {
                return Err(E_FAIL.into());
            }
            if !self.received && !silent {
                self.received = true;
                crate::log!("music loopback received a packet ({frames} frames)");
            }
        }
        Ok(())
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: Stop only a started client, before releasing either interface.
        unsafe {
            let _ = self.devices.UnregisterEndpointNotificationCallback(&self.listener);
            let _ = self.client.Stop();
        }
        crate::log!("music loopback released");
    }
}

#[derive(Clone, Copy, Debug)]
struct Format {
    rate: u32,
    channels: usize,
    stride: usize,
    sample: Sample,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sample {
    Float,
    Double,
    U8,
    I16,
    I24,
    I32,
}

impl Format {
    fn parse(header: WAVEFORMATEX, subtype: Option<GUID>) -> Result<Self> {
        let rate = header.nSamplesPerSec;
        let channels = usize::from(header.nChannels);
        let stride = usize::from(header.nBlockAlign);
        let bits = header.wBitsPerSample;
        let tag = match u32::from(header.wFormatTag) {
            WAVE_FORMAT_EXTENSIBLE if subtype == Some(KSDATAFORMAT_SUBTYPE_IEEE_FLOAT) => WAVE_FORMAT_IEEE_FLOAT,
            WAVE_FORMAT_EXTENSIBLE if subtype == Some(KSDATAFORMAT_SUBTYPE_PCM) => WAVE_FORMAT_PCM,
            tag => tag,
        };
        let sample = match (tag, bits) {
            (WAVE_FORMAT_IEEE_FLOAT, 32) => Sample::Float,
            (WAVE_FORMAT_IEEE_FLOAT, 64) => Sample::Double,
            (WAVE_FORMAT_PCM, 8) => Sample::U8,
            (WAVE_FORMAT_PCM, 16) => Sample::I16,
            (WAVE_FORMAT_PCM, 24) => Sample::I24,
            (WAVE_FORMAT_PCM, 32) => Sample::I32,
            _ => return Err(E_INVALIDARG.into()),
        };
        if !(8000..=768000).contains(&rate) || channels == 0 || stride != channels * usize::from(bits / 8) {
            return Err(E_INVALIDARG.into());
        }
        Ok(Self { rate, channels, stride, sample })
    }

    fn feed(self, packet: &[u8], analyser: &mut Analyser) {
        let Self { rate, channels, sample, .. } = self;
        // PCM with fewer valid bits than its container is left-aligned, so the same scale applies.
        match sample {
            Sample::Float => {
                analyser.samples(packet.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)), rate, channels)
            }
            Sample::Double => analyser.samples(
                packet.as_chunks::<8>().0.iter().map(|b| f64::from_le_bytes(*b) as f32),
                rate,
                channels,
            ),
            Sample::U8 => analyser.samples(packet.iter().map(|&v| (f32::from(v) - 128.) / 128.), rate, channels),
            Sample::I16 => analyser.samples(
                packet.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.),
                rate,
                channels,
            ),
            Sample::I24 => analyser.samples(
                packet
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|&[a, b, c]| i32::from_le_bytes([0, a, b, c]) as f32 / 2147483648.),
                rate,
                channels,
            ),
            Sample::I32 => analyser.samples(
                packet.as_chunks::<4>().0.iter().map(|b| i32::from_le_bytes(*b) as f32 / 2147483648.),
                rate,
                channels,
            ),
        }
    }
}
