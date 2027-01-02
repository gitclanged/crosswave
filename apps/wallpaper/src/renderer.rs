//! Replays the scene's pass list with Direct3D 11. Every decision about the picture is made in `crosswave-scene`.

use std::slice;

use crosswave_scene::{
    Scene, View,
    pass::{Blend, Draw, Filter, Format, Output, Pass, Size, Source, Stage, Texture, Vec4, Wrap},
};
use windows::Win32::Graphics::{Direct3D::*, Direct3D11::*, Dxgi::Common::*};

use crate::{
    Result,
    gpu::required,
    shaders,
    shows::{self, Show, Shows},
};

pub struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    programs: Vec<Program>,
    textures: Vec<Slot>,
    /// Textures that passes draw into, one set for each [`View::output`].
    drawn: Vec<DrawnSet>,
    grids: Vec<Grid>,
    add: ID3D11BlendState,
    no_culling: ID3D11RasterizerState,
}

struct Program {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    /// In the order of the scene's blocks.
    buffers: Vec<ID3D11Buffer>,
    /// What the buffers hold.
    uniforms: Vec<Vec4>,
}

struct Slot {
    sampler: ID3D11SamplerState,
    /// Only fixed images are shared between shows.
    image: Option<Image>,
}

/// The net, trace and sparkles may stay on the card between draws of the same show.
#[derive(Default)]
pub struct Uploads {
    images: Vec<Option<Image>>,
}

struct Image {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    /// For textures that passes draw into.
    target: Option<ID3D11RenderTargetView>,
    size: (u32, u32),
}

#[derive(Default)]
struct DrawnSet {
    /// What [`View::drawn_sizes`] said.
    sizes: [(u32, u32); 2],
    /// Whether there are textures for the afterglow. They are large, and most of the time no music plays.
    light: bool,
    images: Vec<Option<Image>>,
}

struct Grid {
    columns: u32,
    rows: u32,
    indices: ID3D11Buffer,
    count: u32,
}

impl Renderer {
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext, scene: &mut Scene) -> Result<Self> {
        let bytecode = shaders::load(scene.programs(), &crate::config::folder()?)?;
        let programs =
            scene.programs().iter().zip(&bytecode).map(|(p, b)| program(device, p, b)).collect::<Result<_>>()?;
        let textures = scene.textures().iter().map(|t| slot(device, t)).collect::<Result<_>>()?;
        scene.forget_sources();
        let (mut add, mut no_culling) = (None, None);
        let blend = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_ONE,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_ONE,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let raster = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        // SAFETY: Complete descriptions and live output slots.
        unsafe {
            let desc = D3D11_BLEND_DESC { RenderTarget: [blend; 8], ..Default::default() };
            device.CreateBlendState(&desc, Some(&mut add))?;
            device.CreateRasterizerState(&raster, Some(&mut no_culling))?;
        }
        Ok(Self {
            device: device.clone(),
            context: context.clone(),
            programs,
            textures,
            drawn: Vec::new(),
            grids: Vec::new(),
            add: required(add)?,
            no_culling: required(no_culling)?,
        })
    }

    pub fn remap(&mut self, shows: &Shows, sources: Vec<shows::Source>) -> Result<()> {
        if sources.iter().enumerate().all(|(i, source)| *source == shows::Source::Keep(i)) {
            self.drawn.truncate(sources.len());
            return Ok(());
        }
        let mut old = std::mem::take(&mut self.drawn);
        self.drawn.resize_with(sources.len(), DrawnSet::default);
        // Copy before moving: the unchanged display keeps the original textures, whichever comes first.
        for (i, source) in sources.iter().enumerate() {
            let shows::Source::Split(j) = *source else { continue };
            let view = shows.layout.picture(i);
            let scene = &shows.live[shows.layout.show(i)].scene;
            if !scene.has_light(i) || !old[j].light || old[j].sizes[1] != view.drawn_sizes()[1] {
                continue;
            }
            let set = &mut self.drawn[i];
            set.fit(&self.device, scene, &view)?;
            for (k, _) in scene.textures().iter().enumerate().filter(|(_, t)| t.size == Size::Afterglow) {
                if let (Some(from), Some(to)) = (&old[j].images[k], &set.images[k]) {
                    // SAFETY: Separate, equally sized textures from the same description on this device.
                    unsafe { self.context.CopyResource(&to.texture, &from.texture) };
                }
            }
        }
        for (set, source) in self.drawn.iter_mut().zip(sources) {
            if let shows::Source::Keep(i) = source {
                *set = std::mem::take(&mut old[i]);
            }
        }
        Ok(())
    }

    pub fn render(&mut self, target: &ID3D11RenderTargetView, view: &View<'_>, show: &mut Show) -> Result<()> {
        self.region(target, view, show, (view.width, view.height), [0., 0., 1., 1.], 0)
    }

    pub fn region(
        &mut self,
        target: &ID3D11RenderTargetView,
        view: &View<'_>,
        show: &mut Show,
        size: (u32, u32),
        region: Vec4,
        rate: u32,
    ) -> Result<()> {
        if show.uploads.images.is_empty() {
            let create = |t: &Texture| match (t.size, &t.source) {
                (Size::Fixed(w, h), Source::Uploaded) => image(&self.device, t, (w, h)).map(Some),
                _ => Ok(None),
            };
            show.uploads.images = show.scene.textures().iter().map(create).collect::<Result<_>>()?;
        }
        if self.drawn.len() <= view.output {
            self.drawn.resize_with(view.output + 1, DrawnSet::default);
        }
        if !self.drawn[view.output].light {
            // A display that left its group while it had another size could not take the light with it.
            show.scene.forget_light(view.output);
        }
        let frame = match &mut show.timeline {
            None => show.scene.region(view, region),
            Some(history) => history.frame(&mut show.scene, view, region, rate),
        };
        self.drawn[view.output].fit(&self.device, &show.scene, view)?;
        for upload in &frame.uploads {
            if let Some(image) = &show.uploads.images[upload.texture] {
                let (width, rows) = (image.size.0, upload.data.len() as u32 / image.size.0);
                assert!(rows <= image.size.1);
                let area = D3D11_BOX { left: 0, top: 0, front: 0, right: width, bottom: rows, back: 1 };
                // SAFETY: The area lies inside the texture, and the data has as many tightly packed rows of float4s.
                unsafe {
                    let pitch = width * size_of::<[f32; 4]>() as u32;
                    let data = upload.data.as_ptr().cast();
                    self.context.UpdateSubresource(&image.texture, 0, Some(&area), data, pitch, 0);
                }
            }
        }
        // SAFETY: The state belongs to this device.
        unsafe { self.context.RSSetState(&self.no_culling) };
        for pass in &frame.passes {
            self.draw(pass, target, size, view.output, show)?;
        }
        Ok(())
    }

    fn image<'a>(&'a self, texture: usize, output: usize, show: &'a Show) -> Option<&'a Image> {
        self.textures[texture]
            .image
            .as_ref()
            .or_else(|| self.drawn[output].images[texture].as_ref())
            .or_else(|| show.uploads.images[texture].as_ref())
    }

    fn draw(
        &mut self,
        pass: &Pass,
        screen: &ID3D11RenderTargetView,
        size: (u32, u32),
        set: usize,
        show: &Show,
    ) -> Result<()> {
        let count = match pass.draw {
            Draw::Grid { columns, rows } => Some(self.grid(columns, rows)?),
            _ => None,
        };
        let (output, size) = match pass.output {
            Output::Screen => (None, size),
            Output::Texture(id) => {
                let image = self.image(id, set, show).ok_or("a pass draws into a missing texture")?;
                (Some(image), image.size)
            }
        };
        let target = output.and_then(|image| image.target.as_ref()).unwrap_or(screen);
        let program = &self.programs[pass.program];
        let mut held = program.uniforms.as_slice();
        let description = &show.scene.programs()[pass.program];
        let context = &self.context;
        let viewport =
            D3D11_VIEWPORT { Width: size.0 as f32, Height: size.1 as f32, MaxDepth: 1.0, ..Default::default() };
        // SAFETY: All resources belong to this device. The uniform slices are exactly as long as their buffers. Index
        // buffers only hold vertex numbers below `columns * rows`, and the shaders read no vertex buffers.
        unsafe {
            context.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            context.RSSetViewports(Some(&[viewport]));
            if let Some(color) = &pass.clear {
                context.ClearRenderTargetView(target, color);
            }
            let blend = (pass.blend == Blend::Add).then_some(&self.add);
            context.OMSetBlendState(blend, None, u32::MAX);
            context.VSSetShader(&program.vertex, None);
            context.PSSetShader(&program.fragment, None);

            let mut uniforms = pass.uniforms.as_slice();
            for (block, buffer) in description.blocks.iter().zip(&program.buffers) {
                let (data, rest) = uniforms.split_at(block.len);
                uniforms = rest;
                // Most of them stay the same from image to image.
                let old = held.split_off(..block.len);
                if old.is_none_or(|old| {
                    !old.iter().flatten().map(|v| v.to_bits()).eq(data.iter().flatten().map(|v| v.to_bits()))
                }) {
                    context.UpdateSubresource(buffer, 0, None, data.as_ptr().cast(), 0, 0);
                }
                let buffer = [Some(buffer.clone())];
                match block.stage {
                    Stage::Vertex => context.VSSetConstantBuffers(block.slot.into(), Some(&buffer)),
                    Stage::Fragment => context.PSSetConstantBuffers(block.slot.into(), Some(&buffer)),
                }
            }
            for (slot, &id) in description.textures.iter().zip(&pass.textures) {
                let view = [self.image(id, set, show).map(|image| image.view.clone())];
                let sampler = [Some(self.textures[id].sampler.clone())];
                match slot.stage {
                    Stage::Vertex => {
                        context.VSSetShaderResources(slot.unit.into(), Some(&view));
                        context.VSSetSamplers(slot.unit.into(), Some(&sampler));
                    }
                    Stage::Fragment => {
                        context.PSSetShaderResources(slot.unit.into(), Some(&view));
                        context.PSSetSamplers(slot.unit.into(), Some(&sampler));
                    }
                }
            }
            match pass.draw {
                Draw::FullScreen => {
                    context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    context.Draw(3, 0);
                }
                Draw::Grid { .. } => {
                    if let Some(grid) = count.map(|index| &self.grids[index]) {
                        context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                        context.IASetIndexBuffer(&grid.indices, DXGI_FORMAT_R16_UINT, 0);
                        context.DrawIndexed(grid.count, 0, 0);
                    }
                }
                Draw::Quads { count } => {
                    context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                    context.DrawInstanced(4, count, 0, 0);
                }
            }
            // A texture that stays bound cannot be drawn into by a later pass.
            context.OMSetRenderTargets(None, None);
            let none = [const { None }; 16];
            context.VSSetShaderResources(0, Some(&none));
            context.PSSetShaderResources(0, Some(&none));
        }
        self.programs[pass.program].uniforms.clone_from(&pass.uniforms);
        Ok(())
    }

    fn grid(&mut self, columns: u32, rows: u32) -> Result<usize> {
        if let Some(index) = self.grids.iter().position(|g| (g.columns, g.rows) == (columns, rows)) {
            return Ok(index);
        }
        let mut indices = Vec::new();
        for row in 0..rows - 1 {
            for column in 0..columns - 1 {
                let a = u16::try_from(row * columns + column)?;
                let (right, below) = (a + 1, u16::try_from((row + 1) * columns + column)?);
                indices.extend([a, below, right, right, below, below + 1]);
            }
        }
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: size_of_val(indices.as_slice()) as u32,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_INDEX_BUFFER.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: indices.as_ptr().cast(), ..Default::default() };
        let mut buffer = None;
        // SAFETY: The data is as long as the buffer and lives through the call.
        unsafe { self.device.CreateBuffer(&desc, Some(&data), Some(&mut buffer))? };
        self.grids.push(Grid { columns, rows, indices: required(buffer)?, count: indices.len() as u32 });
        Ok(self.grids.len() - 1)
    }
}

impl DrawnSet {
    fn fit(&mut self, device: &ID3D11Device, scene: &Scene, view: &View<'_>) -> Result<()> {
        let (sizes, light) = (view.drawn_sizes(), scene.has_light(view.output));
        if self.sizes == sizes && self.light == light {
            return Ok(());
        }
        // The old ones go first, because both together may be too much for a small graphics memory.
        self.images.resize_with(scene.textures().len(), || None);
        for (slot, texture) in self.images.iter_mut().zip(scene.textures()) {
            // The scene counts on the light of the last images while its size stays the same.
            let of = usize::from(texture.size == Size::Afterglow);
            if self.sizes[of] != sizes[of] {
                *slot = None;
            }
        }
        for (slot, texture) in self.images.iter_mut().zip(scene.textures()) {
            let needed = matches!(texture.source, Source::Drawn) && (light || texture.size != Size::Afterglow);
            if !needed {
                *slot = None;
            } else if slot.is_none() {
                *slot = Some(image(device, texture, view.size_of(texture.size))?);
            }
        }
        (self.sizes, self.light) = (sizes, light);
        Ok(())
    }
}

fn program(
    device: &ID3D11Device,
    description: &crosswave_scene::pass::Program,
    bytecode: &shaders::Bytecode,
) -> Result<Program> {
    let (mut vertex, mut fragment) = (None, None);
    // SAFETY: Direct3D validates the bytecode, including its checksum. Live output slots.
    unsafe {
        device.CreateVertexShader(&bytecode.vertex, None, Some(&mut vertex))?;
        device.CreatePixelShader(&bytecode.fragment, None, Some(&mut fragment))?;
    }
    let buffers = description
        .blocks
        .iter()
        .map(|block| {
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: (block.len * size_of::<[f32; 4]>()) as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let mut buffer = None;
            // SAFETY: Complete description, live output slot.
            unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer))? };
            Ok(required(buffer)?)
        })
        .collect::<Result<_>>()?;
    Ok(Program { vertex: required(vertex)?, fragment: required(fragment)?, buffers, uniforms: Vec::new() })
}

fn slot(device: &ID3D11Device, texture: &Texture) -> Result<Slot> {
    let address = match texture.wrap {
        Wrap::Clamp => D3D11_TEXTURE_ADDRESS_CLAMP,
        Wrap::Repeat => D3D11_TEXTURE_ADDRESS_WRAP,
        Wrap::Mirror => D3D11_TEXTURE_ADDRESS_MIRROR,
    };
    let desc = D3D11_SAMPLER_DESC {
        Filter: match texture.filter {
            Filter::Nearest => D3D11_FILTER_MIN_MAG_MIP_POINT,
            Filter::Linear => D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
            Filter::Mipmaps => D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        },
        AddressU: address,
        AddressV: address,
        AddressW: address,
        MaxLOD: if texture.filter == Filter::Mipmaps { D3D11_FLOAT32_MAX } else { 0.0 },
        ..Default::default()
    };
    let mut sampler = None;
    // SAFETY: Complete description, live output slot.
    unsafe { device.CreateSamplerState(&desc, Some(&mut sampler))? };
    let image = match (texture.size, &texture.source) {
        (Size::Fixed(w, h), Source::Fixed(_)) => Some(image(device, texture, (w, h))?),
        _ => None,
    };
    Ok(Slot { sampler: required(sampler)?, image })
}

fn image(device: &ID3D11Device, description: &Texture, size: (u32, u32)) -> Result<Image> {
    let format = match description.format {
        Format::R8 => DXGI_FORMAT_R8_UNORM,
        Format::Rg8 => DXGI_FORMAT_R8G8_UNORM,
        Format::Rgba8 => DXGI_FORMAT_R8G8B8A8_UNORM,
        Format::Rg16F => DXGI_FORMAT_R16G16_FLOAT,
        Format::Rgba16F => DXGI_FORMAT_R16G16B16A16_FLOAT,
        Format::Rgba32F => DXGI_FORMAT_R32G32B32A32_FLOAT,
    };
    let (levels, drawn) = match &description.source {
        Source::Fixed(levels) => (levels.as_slice(), false),
        Source::Uploaded => (&[][..], false),
        Source::Drawn => (&[][..], true),
    };
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: levels.len().max(1) as u32,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: if levels.is_empty() { D3D11_USAGE_DEFAULT } else { D3D11_USAGE_IMMUTABLE },
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | if drawn { D3D11_BIND_RENDER_TARGET.0 } else { 0 }) as u32,
        ..Default::default()
    };
    let data: Vec<_> = levels
        .iter()
        .enumerate()
        .map(|(level, bytes)| {
            let pitch = (size.0 >> level).max(1) * description.format.bytes_per_pixel() as u32;
            assert_eq!(bytes.len() as u32, pitch * (size.1 >> level).max(1), "{}", description.name);
            D3D11_SUBRESOURCE_DATA { pSysMem: bytes.as_ptr().cast(), SysMemPitch: pitch, SysMemSlicePitch: 0 }
        })
        .collect();
    let (mut texture, mut view) = (None, None);
    // SAFETY: There is one entry per level, and the sizes were checked above.
    unsafe {
        device.CreateTexture2D(&desc, data.first().map(slice::from_ref).map(<[_]>::as_ptr), Some(&mut texture))?;
    }
    let texture: ID3D11Texture2D = required(texture)?;
    // SAFETY: Default view of a texture with the matching bind flag.
    unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut view))? };

    let target = drawn
        .then(|| {
            let mut target = None;
            // SAFETY: Default view of a texture with the matching bind flag.
            unsafe {
                device.CreateRenderTargetView(&texture, None, Some(&mut target))?;
            }
            required(target)
        })
        .transpose()?;
    Ok(Image { texture, view: required(view)?, target, size })
}
