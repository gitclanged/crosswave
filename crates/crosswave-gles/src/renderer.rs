//! Direct replay of the shared pass list. All GL names live in one private,
//! unshared context. Destroying it also cleans up any partially built resources.
use crate::{
    gl::*,
    passes::{self, GRIDS},
    viewport::Viewport,
};
use crosswave_scene::{
    Scene,
    pass::{Blend, Draw, Filter, Format, Output, Pass, Program, Size, Source, Texture, Wrap},
};
use std::{ffi::CString, ptr::null};

type Dimensions = (u32, u32);
type Result<T> = std::result::Result<T, &'static str>;

/// Takes short diagnostic messages. They never contain file contents or shader listings.
pub type Log = fn(&str);

struct Linked {
    program: u32,
    blocks: Vec<(i32, usize)>,
}

fn link(p: &Program, log: Log) -> Result<Linked> {
    // SAFETY: The render looper has made its own context current. Sources are
    // complete byte slices with explicit lengths. GL copies them synchronously.
    unsafe {
        let program = glCreateProgram();
        let shaders = [(0x8b31, &p.vertex), (0x8b30, &p.fragment)].map(|(kind, source)| {
            let shader = glCreateShader(kind);
            glShaderSource(shader, 1, &source.as_ptr().cast(), &(source.len() as i32));
            glCompileShader(shader);
            glAttachShader(program, shader);
            // It lives on until the program goes.
            glDeleteShader(shader);
            shader
        });
        glLinkProgram(program);
        let mut linked = 0;
        glGetProgramiv(program, 0x8b82, &mut linked);
        if linked == 0 {
            for (stage, shader) in ["vertex", "fragment"].into_iter().zip(shaders) {
                let (mut text, mut len) = ([0u8; 200], 0);
                glGetShaderInfoLog(shader, text.len() as i32, &mut len, text.as_mut_ptr().cast());
                let text = String::from_utf8_lossy(&text[..(len.max(0) as usize).min(text.len())]);
                // The first line names the place and the problem. More could quote the shader.
                log(&format!("{} {stage}: {}", p.name, text.lines().next().unwrap_or_default()));
            }
            return Err(p.name);
        }
        glUseProgram(program);
        let location = |name: &str| -> Result<i32> {
            let name = CString::new(name).map_err(|_| "Invalid uniform name")?;
            Ok(glGetUniformLocation(program, name.as_ptr()))
        };
        // GLES uses a single unit namespace. Pass order gives each sampler a unique unit.
        for (i, t) in p.textures.iter().enumerate() {
            glUniform1i(location(&t.name)?, i as i32);
        }
        let mut blocks = Vec::new();
        for b in &p.blocks {
            blocks.push((location(&b.name)?, b.len))
        }
        Ok(Linked { program, blocks })
    }
}

struct Image {
    texture: u32,
    fbo: u32,
    size: Dimensions,
}

impl Image {
    fn new(t: &Texture, (width, height): Dimensions) -> Result<Self> {
        let (internal, layout, ty) = match t.format {
            Format::R8 => (0x8229, 0x1903, UNSIGNED_BYTE),
            Format::Rg8 => (0x822b, 0x8227, UNSIGNED_BYTE),
            Format::Rgba8 => (0x8058, RGBA, UNSIGNED_BYTE),
            Format::Rg16F => (0x822f, 0x8227, 0x140b),
            Format::Rgba16F => (0x881a, RGBA, 0x140b),
            Format::Rgba32F => (0x8814, RGBA, FLOAT),
        };
        let levels: &[Vec<u8>] = match &t.source {
            Source::Fixed(v) => v,
            _ => &[],
        };
        let mag = if t.filter == Filter::Nearest { 0x2600 } else { 0x2601 };
        let min = if t.filter == Filter::Mipmaps { 0x2703 } else { mag };
        let wrap = match t.wrap {
            Wrap::Clamp => 0x812f,
            Wrap::Mirror => 0x8370,
            Wrap::Repeat => 0x2901,
        };
        let mut texture = 0;
        let mut fbo = 0;
        // SAFETY: Single-name outputs are live. Unpack alignment is one, no PBO
        // is bound, and each level is checked against its exact transfer size.
        unsafe {
            glGenTextures(1, &mut texture);
            glBindTexture(TEXTURE_2D, texture);
            glTexStorage2D(TEXTURE_2D, levels.len().max(1) as i32, internal, width as i32, height as i32);
            let (mut w, mut h) = (width, height);
            for (i, bytes) in levels.iter().enumerate() {
                let length =
                    (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(t.format.bytes_per_pixel()));
                if Some(bytes.len()) != length {
                    return Err("Invalid texture length");
                }
                glTexSubImage2D(TEXTURE_2D, i as i32, 0, 0, w as i32, h as i32, layout, ty, bytes.as_ptr().cast());
                (w, h) = ((w / 2).max(1), (h / 2).max(1));
            }
            for (name, value) in [(0x2800, mag), (0x2801, min), (0x2802, wrap), (0x2803, wrap)] {
                glTexParameteri(TEXTURE_2D, name, value);
            }
            if matches!(t.source, Source::Drawn) {
                glGenFramebuffers(1, &mut fbo);
                glBindFramebuffer(FRAMEBUFFER, fbo);
                glFramebufferTexture2D(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, texture, 0);
                if glCheckFramebufferStatus(FRAMEBUFFER) != FRAMEBUFFER_COMPLETE {
                    // Some ES 3.0 devices can sample half floats but cannot render to them.
                    let coarser = match t.format {
                        Format::Rgba16F => Some(Format::Rgba8),
                        Format::Rg16F => Some(Format::Rg8),
                        _ => None,
                    };
                    if let Some(format) = coarser {
                        glDeleteFramebuffers(1, &fbo);
                        glDeleteTextures(1, &texture);
                        return Self::new(&Texture { format, ..t.clone() }, (width, height));
                    }
                    return Err(t.name);
                }
                // Unlike WebGL, GLES leaves storage undefined until written.
                glClearColor(0., 0., 0., 0.);
                glClear(COLOR_BUFFER_BIT);
            }
            if glGetError() != 0 {
                return Err(t.name);
            }
        }
        Ok(Self { texture, fbo, size: (width, height) })
    }

    fn release(self) {
        // SAFETY: The creating thread still owns this context and both names.
        unsafe {
            glDeleteFramebuffers(1, &self.fbo);
            glDeleteTextures(1, &self.texture);
        }
    }
}

struct Grid {
    buffer: u32,
    size: Dimensions,
    count: i32,
}

impl Grid {
    fn new((columns, rows): Dimensions) -> Result<Self> {
        let indices = passes::grid(columns, rows).ok_or("Invalid grid size")?;
        let mut buffer = 0;
        // SAFETY: The complete index array is copied during the call. The default
        // VAO holds the binding, and no other buffer ever replaces an index buffer.
        unsafe {
            glGenBuffers(1, &mut buffer);
            glBindBuffer(ELEMENT_ARRAY_BUFFER, buffer);
            let length = size_of_val(indices.as_slice()) as isize;
            glBufferData(ELEMENT_ARRAY_BUFFER, length, indices.as_ptr().cast(), 0x88e4);
        }
        Ok(Self { buffer, size: (columns, rows), count: indices.len() as i32 })
    }

    fn draw(grids: &mut Vec<Self>, size: Dimensions) -> Result<()> {
        let index = match grids.iter().position(|grid| grid.size == size) {
            Some(index) => index,
            None => {
                if grids.len() == GRIDS {
                    let oldest = grids.remove(0);
                    // SAFETY: The name belongs to this context and is not used again.
                    unsafe { glDeleteBuffers(1, &oldest.buffer) }
                }
                grids.push(Self::new(size)?);
                grids.len() - 1
            }
        };
        let grid = &grids[index];
        // SAFETY: The default VAO uses only gl_VertexID. Offset zero addresses the
        // bound buffer, which holds exactly this many indices.
        unsafe {
            glBindBuffer(ELEMENT_ARRAY_BUFFER, grid.buffer);
            glDrawElements(TRIANGLES, grid.count, 0x1403, null());
        }
        Ok(())
    }
}

/// OpenGL ES 3.0 only promises 2048 texels for each side, and the widest table of the scene has 4096.
pub const TOO_SMALL: &str = "The largest textures of this GPU are too small for the wave";

pub struct Renderer {
    programs: Vec<Linked>,
    images: Vec<Option<Image>>,
    grids: Vec<Grid>,
    targets: Vec<usize>,
    max: u32,
}

impl Renderer {
    pub fn new(scene: &mut Scene, log: Log) -> Result<Self> {
        let mut max = 0;
        // SAFETY: GL_MAX_TEXTURE_SIZE returns one integer in the current context.
        unsafe {
            glGetIntegerv(0x0d33, &mut max);
            glPixelStorei(0x0cf5, 1);
            glBlendFunc(1, 1);
        }
        let max = max.max(0) as u32;
        if scene.textures().iter().any(|t| matches!(t.size, Size::Fixed(w, h) if w.max(h) > max)) {
            return Err(TOO_SMALL);
        }
        let programs = scene.programs().iter().map(|p| link(p, log)).collect::<Result<_>>()?;
        let mut images = Vec::new();
        let mut targets = Vec::new();
        for (index, t) in scene.textures().iter().enumerate() {
            images.push(match t.size {
                Size::Fixed(w, h) => Some(Image::new(t, (w, h))?),
                _ => {
                    targets.push(index);
                    None
                }
            });
        }
        scene.forget_sources();
        scene.forget_textures();
        Ok(Self { programs, images, grids: Vec::new(), targets, max })
    }

    pub fn release_targets(&mut self) {
        for &i in &self.targets {
            if let Some(image) = self.images[i].take() {
                image.release();
            }
        }
    }

    fn fit(&mut self, scene: &Scene, view: &Viewport, passes: &[Pass]) -> Result<()> {
        for &i in &self.targets {
            let t = scene.textures().get(i).ok_or("Missing target")?;
            if !passes::uses(passes, i) {
                // The scene begins with a dark one when it needs this again.
                if !scene.has_light(0)
                    && let Some(old) = self.images[i].take()
                {
                    old.release();
                }
                continue;
            }
            let (w, h) = view.texture_size(t.size);
            let size = (w.min(self.max), h.min(self.max));
            let slot = &mut self.images[i];
            if slot.as_ref().is_some_and(|image| image.size == size) {
                continue;
            }
            if let Some(old) = slot.take() {
                old.release();
            }
            *slot = Some(Image::new(t, size)?);
        }
        Ok(())
    }

    pub fn draw(&mut self, scene: &mut Scene, view: &Viewport) -> Result<()> {
        self.draw_to(scene, view, 0)
    }

    /// Like [`Self::draw`], into the framebuffer `screen`. On iOS, framebuffer 0 is not a screen.
    pub fn draw_to(&mut self, scene: &mut Scene, view: &Viewport, screen: u32) -> Result<()> {
        let frame = view.frame(scene);
        self.fit(scene, view, &frame.passes)?;
        let image = |i: usize| self.images.get(i).and_then(Option::as_ref).ok_or("Missing texture");
        // SAFETY: No pixel unpack buffer. All dynamic images use contiguous float4
        // rows. Uniform arrays are split into checked slices before GL reads them.
        unsafe {
            glActiveTexture(TEXTURE0);
            for upload in frame.uploads {
                let tex = image(upload.texture)?;
                let (w, h) = tex.size;
                if w == 0
                    || !upload.data.len().is_multiple_of(w as usize)
                    || upload.data.len() > w as usize * h as usize
                {
                    return Err("Invalid upload");
                }
                glBindTexture(TEXTURE_2D, tex.texture);
                glTexSubImage2D(
                    TEXTURE_2D,
                    0,
                    0,
                    0,
                    w as i32,
                    (upload.data.len() / w as usize) as i32,
                    RGBA,
                    FLOAT,
                    upload.data.as_ptr().cast(),
                );
            }
            for pass in frame.passes {
                let (fbo, (w, h)) = match pass.output {
                    Output::Screen => (screen, view.size),
                    Output::Texture(i) => {
                        let tex = image(i)?;
                        (tex.fbo, tex.size)
                    }
                };
                glBindFramebuffer(FRAMEBUFFER, fbo);
                glViewport(0, 0, w as i32, h as i32);
                if let Some([r, g, b, a]) = pass.clear {
                    glClearColor(r, g, b, a);
                    glClear(COLOR_BUFFER_BIT);
                } else if matches!(pass.output, Output::Texture(_))
                    && pass.blend == Blend::Replace
                    && matches!(pass.draw, Draw::FullScreen)
                {
                    // It covers everything. Unless told, the GPU would first fetch what was there before.
                    glInvalidateFramebuffer(FRAMEBUFFER, 1, &COLOR_ATTACHMENT0);
                }
                if pass.blend == Blend::Add {
                    glEnable(BLEND)
                } else {
                    glDisable(BLEND)
                }
                let p = self.programs.get(pass.program).ok_or("Missing program")?;
                glUseProgram(p.program);
                let mut uniforms = pass.uniforms.as_slice();
                for &(loc, len) in &p.blocks {
                    let (data, rest) = uniforms.split_at_checked(len).ok_or("Short uniforms")?;
                    glUniform4fv(loc, len as i32, data.as_ptr().cast());
                    uniforms = rest;
                }
                for (i, tex) in pass.textures.into_iter().enumerate() {
                    glActiveTexture(TEXTURE0 + i as u32);
                    glBindTexture(TEXTURE_2D, image(tex)?.texture);
                }
                match pass.draw {
                    Draw::FullScreen => glDrawArrays(TRIANGLES, 0, 3),
                    Draw::Grid { columns, rows } => Grid::draw(&mut self.grids, (columns, rows))?,
                    Draw::Quads { count } => glDrawArraysInstanced(5, 0, 4, count as i32),
                }
            }
            if glGetError() != 0 {
                return Err("GLES draw failed");
            }
        }
        Ok(())
    }
}

/// Store only the picture ahead. The ordinary picture goes straight to the
/// encoder. Blend after the tone curve in the same RGBA8 space as the wallpaper.
pub struct Overlap {
    ahead: Image,
    program: u32,
    weight: i32,
}

impl Overlap {
    pub fn new(size: Dimensions, log: Log) -> Result<Self> {
        let program = Program {
            name: "Video overlap",
            vertex: include_str!("overlap.vert.glsl").into(),
            fragment: include_str!("overlap.frag.glsl").into(),
            blocks: Vec::new(),
            textures: Vec::new(),
        };
        let program = link(&program, log)?.program;
        // SAFETY: The program is current after link, and both names are C strings.
        let weight = unsafe {
            glUniform1i(glGetUniformLocation(program, c"ahead".as_ptr()), 0);
            glGetUniformLocation(program, c"weight".as_ptr())
        };
        let ahead = Image::new(
            &Texture {
                name: "Video picture",
                format: Format::Rgba8,
                size: Size::Fixed(size.0, size.1),
                wrap: Wrap::Clamp,
                filter: Filter::Nearest,
                source: Source::Drawn,
            },
            size,
        )?;
        Ok(Self { ahead, program, weight })
    }

    pub fn draw(
        &self,
        renderer: &mut Renderer,
        view: &Viewport,
        current: &mut Scene,
        ahead: &mut Scene,
        weight: f32,
    ) -> Result<()> {
        renderer.draw_to(ahead, view, self.ahead.fbo)?;
        renderer.draw(current, view)?;
        // SAFETY: The encoder framebuffer is current, distinct from ahead.
        // This full-screen triangle derives its coordinates from gl_VertexID.
        unsafe {
            glUseProgram(self.program);
            glUniform1f(self.weight, weight);
            glActiveTexture(TEXTURE0);
            glBindTexture(TEXTURE_2D, self.ahead.texture);
            glEnable(BLEND);
            // Source alpha and one minus source alpha. Keep the destination opaque.
            glBlendFuncSeparate(0x0302, 0x0303, 0, 1);
            glDrawArrays(TRIANGLES, 0, 3);
            glBlendFunc(1, 1);
            glDisable(BLEND);
            glBindTexture(TEXTURE_2D, 0);
            if glGetError() != 0 {
                return Err("Video blend failed");
            }
        }
        Ok(())
    }

    pub fn release(self) {
        self.ahead.release();
    }
}
