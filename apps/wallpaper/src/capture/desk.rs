//! Debug-only desk proof. Render native tiles through the live crop path, then put the readbacks at equal
//! millimetres per pixel so that a ruler across a composite measures the same on each display.
use super::*;
use crosswave_core::desk::{Desk, Panel};

fn panel(text: &str) -> Result<Panel> {
    let parts = text.split(',').collect::<Vec<_>>();
    let [size, x, y, ppi, delay] = parts.as_slice() else {
        return Err("expected WxH,left_mm,top_mm,ppi,delay_ms".into());
    };
    let (w, h) = size.split_once('x').ok_or("expected WxH")?;
    let pixels = [w.parse::<u32>()?, h.parse::<u32>()?];
    let density = ppi.parse::<f32>()? / 25.4;
    let origin = [x.parse::<f32>()?, y.parse::<f32>()?];
    if !pixels.iter().all(|n| (1..=16384).contains(n))
        || !(0.1..=100.).contains(&density)
        || !origin.iter().all(|v| v.abs() <= 100000.)
    {
        return Err("invalid layout".into());
    }
    let centre = std::array::from_fn(|i| origin[i] + pixels[i] as f32 * 0.5 / density);
    let delay = delay.parse::<f32>()?;
    if !delay.is_finite() {
        return Err("invalid delay".into());
    }
    let mut edit = Settings { desk_delay: delay, ..Settings::default() };
    edit.constrain_alignment();
    Ok(Panel { pixels, centre, density, delay: edit.desk_delay })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    gpu: &Gpu,
    renderer: &mut Renderer,
    show: &mut Show,
    settings: &Settings,
    layout: &str,
    (width, height): Size,
    time: f64,
    path: &Path,
    container: GUID,
) -> Result<()> {
    let mut panels = layout.split(';').map(panel).collect::<Result<Vec<_>>>()?;
    let desk = Desk::new(&panels, settings.render_scale).ok_or("empty desk")?;
    let proof = std::env::var("CROSSWAVE_DESK_PROOF").unwrap_or_default();
    if proof == "whole" {
        // Control image with the very same intermediate textures but no cuts.
        panels = vec![Panel { pixels: [width, height], centre: desk.origin, density: 1., delay: 0. }];
    }
    let region = |p| if proof == "whole" { [0., 0., 1., 1.] } else { desk.region(p) };
    let mut tiles = Vec::new();
    let mut delays = Vec::new();
    for &panel in &panels {
        let output = delays.iter().position(|d| *d == panel.delay).unwrap_or_else(|| {
            delays.push(panel.delay);
            delays.len() - 1
        });
        let [w, h] = panel.pixels;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut colour = None;
        // SAFETY: The native size is checked above. The output slot lives through the call.
        unsafe { gpu.device.CreateTexture2D(&desc, None, Some(&mut colour))? };
        let colour = required(colour)?;
        tiles.push((output, panel, desc, gpu.view(&colour)?, colour));
    }
    show.delay(delays.into_iter().fold(0., f32::max));
    let count = (time * 60.).round() as u64;
    // Let the light accumulate instead of judging the afterglow by its first image.
    let warm = if settings.music_enabled {
        60
    } else if show.timeline.is_some() {
        8
    } else {
        0
    };
    for step in 0..=count {
        show.advance(if step == 0 { 0. } else { 1. / 60. }, crate::clock::now());
        if step < count.saturating_sub(warm) {
            continue;
        }
        for (output, panel, _, target, _) in &tiles {
            let settings = Settings { desk_delay: panel.delay, ..settings.clone() };
            let view = View { output: *output, width: desk.picture.0, height: desk.picture.1, settings: &settings };
            renderer.region(target, &view, show, panel.pixels.into(), region(*panel), 0)?;
        }
    }
    let pitch = width as usize * 4;
    let mut image = vec![0; pitch * height as usize];
    let alignment =
        matches!(proof.as_str(), "guides" | "timing").then(|| crate::align::Session::proof(&panels, proof == "timing"));
    for (i, (_, panel, desc, _, colour)) in tiles.into_iter().enumerate() {
        if let Some(session) = &alignment {
            use windows::core::Interface;
            let mut overlay = crosswave_ui::Overlay::new(&colour.cast()?, session.scale(i))?;
            session.draw(
                i,
                &mut overlay,
                &mut 0,
                desk,
                count as f64 / 60.,
                show.timeline.as_deref().map(|history| (history, 0)),
            )?;
        }
        let cpu = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..desc
        };
        let mut staging = None;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: The textures match and the copied pixel indices are clamped to the mapped rows.
        unsafe {
            gpu.device.CreateTexture2D(&cpu, None, Some(&mut staging))?;
            let staging = required(staging)?;
            gpu.context.CopyResource(&staging, &colour);
            gpu.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let [left, top, w, h] = region(panel);
            for (y, row) in image.chunks_exact_mut(pitch).enumerate() {
                let v = ((y as f32 + 0.5) / height as f32 - top) / h;
                if !(0.0..1.0).contains(&v) {
                    continue;
                }
                let sy = ((v * desc.Height as f32) as u32).min(desc.Height - 1);
                let source = mapped.pData.cast::<u8>().add(sy as usize * mapped.RowPitch as usize);
                for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let u = ((x as f32 + 0.5) / width as f32 - left) / w;
                    if !(0.0..1.0).contains(&u) {
                        continue;
                    }
                    let sx = ((u * desc.Width as f32) as u32).min(desc.Width - 1);
                    pixel.copy_from_slice(std::slice::from_raw_parts(source.add(sx as usize * 4), 4));
                }
            }
            gpu.context.Unmap(&staging, 0);
        }
    }
    Ok(encode(path, container, width, height, &image, pitch)?)
}
