//! Run the same scene without a window. Stream mapped rows through WIC
//! to avoid an extra screen-sized allocation and respect the D3D row pitch.
use crate::{
    Result,
    args::Size,
    gpu::{Gpu, required},
    renderer::Renderer,
    shows::Show,
};
use crosswave_core::settings::Settings;
use crosswave_scene::View;
use std::path::Path;
use windows::{
    Win32::{
        Foundation::{E_FAIL, GENERIC_WRITE},
        Graphics::{Direct3D11::*, Dxgi::Common::*, Imaging::*},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{GUID, HSTRING},
};

pub fn render(settings: &Settings, path: &Path, (width, height): Size, time: f64) -> Result<()> {
    let container = match path.extension().and_then(|s| s.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("bmp") => GUID_ContainerFormatBmp,
        Some(ext) if ext.eq_ignore_ascii_case("png") => GUID_ContainerFormatPng,
        _ => return Err("choose a .bmp or .png filename".into()),
    };
    let gpu = Gpu::new()?;
    let mut show = Show::new(&crate::assets::load()?, settings)?;
    #[cfg(debug_assertions)]
    if settings.use_cover()
        && let Some(path) = std::env::var_os("CROSSWAVE_COVER_FILE")
    {
        show.scene.set_cover(crate::cover::file(&path).ok());
    }
    let mut renderer = Renderer::new(&gpu.device, &gpu.context, &mut show.scene)?;
    // For reproducible --screenshot comparisons, CROSSWAVE_MUSIC_LEVEL sets all five
    // envelopes to the same value (0..1). Captures never open the audio device.
    if settings.music_enabled
        && let Ok(value) = std::env::var("CROSSWAVE_MUSIC_LEVEL")
    {
        let level = value
            .parse::<f32>()
            .ok()
            .filter(|v| (0.0..=1.0).contains(v))
            .ok_or("expected CROSSWAVE_MUSIC_LEVEL in 0..1")?;
        show.scene.set_music(crosswave_core::music::Levels {
            bass: level,
            mid: level,
            treble: level,
            level,
            beat: level,
            hit: 0.0,
            ..Default::default()
        });
    }
    // Debug builds can turn a sound into a film. CROSSWAVE_MUSIC_FILE has 32-bit float samples at 48 kHz in stereo.
    // The film goes to the standard output, as 24-bit images at 60 per second.
    let film = (cfg!(debug_assertions) && settings.music_enabled)
        .then(|| std::env::var_os("CROSSWAVE_MUSIC_FILE"))
        .flatten()
        .map(std::fs::read)
        .transpose()?;
    #[cfg(debug_assertions)]
    if let Ok(layout) = std::env::var("CROSSWAVE_DESK") {
        return desk::render(&gpu, &mut renderer, &mut show, settings, &layout, (width, height), time, path, container);
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..Default::default()
    };
    let mut color = None;
    let mut staging = None;
    let cpu = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..desc
    };
    // SAFETY: Fully specified single-sample textures and live output slots.
    unsafe {
        gpu.device.CreateTexture2D(&desc, None, Some(&mut color))?;
        gpu.device.CreateTexture2D(&cpu, None, Some(&mut staging))?;
    }
    let (color, staging) = (required(color)?, required(staging)?);
    for _ in 0..(time * 60.).round() as u64 {
        show.scene.advance(1. / 60., crate::clock::now());
    }
    show.scene.advance(0., crate::clock::now());
    let view = View { output: 0, width, height, settings };
    if let Some(sound) = film {
        return play(&gpu, &mut renderer, &mut show, &view, (&color, &staging), &sound);
    }
    renderer.render(&gpu.view(&color)?, &view, &mut show)?;
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: Same shape, device and format. Blocking map waits for CopyResource.
    unsafe {
        gpu.context.CopyResource(&staging, &color);
        gpu.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
    }
    // SAFETY: The mapped data stays valid until Unmap below, including on
    // encoder errors. The last row may omit its trailing pitch padding.
    let bytes = unsafe {
        std::slice::from_raw_parts(
            mapped.pData.cast::<u8>(),
            (height as usize - 1) * mapped.RowPitch as usize + width as usize * 4,
        )
    };
    let result = encode(path, container, width, height, bytes, mapped.RowPitch as usize);
    // SAFETY: One successful map above, no further reads.
    unsafe { gpu.context.Unmap(&staging, 0) };
    Ok(result?)
}

fn play(
    gpu: &Gpu,
    renderer: &mut Renderer,
    show: &mut Show,
    view: &View<'_>,
    (color, staging): (&ID3D11Texture2D, &ID3D11Texture2D),
    sound: &[u8],
) -> Result<()> {
    use std::io::Write as _;
    let mut out = std::io::stdout().lock();
    let mut analyser = crosswave_core::music::Analyser::default();
    let samples: Vec<f32> = sound.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let (width, height) = (view.width as usize, view.height as usize);
    let mut image = vec![0u8; width * height * 3];
    for packet in samples.chunks(2 * 800) {
        // An empty device buffer is not the same as silence, so zeroes do not count as sound here either.
        if packet.iter().any(|v| *v != 0.0) {
            analyser.pcm(packet, 48_000, 2);
        }
        let levels = analyser.follow(1. / 60., view.settings);
        show.scene.set_sound(levels, &analyser);
        show.scene.advance(1. / 60., crate::clock::now());
        renderer.render(&gpu.view(color)?, view, show)?;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: Same shape, device and format. Blocking map waits for CopyResource. Each row that is read lies
        // inside the mapped texture, and nothing reads it after Unmap.
        unsafe {
            gpu.context.CopyResource(staging, color);
            gpu.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for (y, row) in image.chunks_exact_mut(width * 3).enumerate() {
                let source = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                let source = std::slice::from_raw_parts(source, width * 4);
                for (bgr, bgra) in row.as_chunks_mut::<3>().0.iter_mut().zip(source.as_chunks::<4>().0) {
                    bgr.copy_from_slice(&bgra[..3]);
                }
            }
            gpu.context.Unmap(staging, 0);
        }
        out.write_all(&image)?;
    }
    Ok(())
}

fn encode(
    path: &Path,
    container: GUID,
    width: u32,
    height: u32,
    bytes: &[u8],
    pitch: usize,
) -> windows::core::Result<()> {
    let mut row = vec![0u8; width as usize * 3];
    // SAFETY: COM has been initialized on this thread. WIC receives valid
    // output pointers and a full packed BGR scanline on each write.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let encoder = factory.CreateEncoder(&container, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = required(frame)?;
        frame.Initialize(None)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        if format != GUID_WICPixelFormat24bppBGR {
            return Err(E_FAIL.into());
        }
        for source in bytes.chunks(pitch) {
            for (bgr, bgra) in row.as_chunks_mut::<3>().0.iter_mut().zip(source.as_chunks::<4>().0) {
                bgr.copy_from_slice(&bgra[..3]);
            }
            frame.WritePixels(1, width * 3, &row)?;
        }
        frame.Commit()?;
        encoder.Commit()
    }
}

#[cfg(debug_assertions)]
mod desk;
