// Replays the pass list of crosswave-scene with WebGL 2. Every decision about the picture is made in the WebAssembly
// module. A page opened from a file cannot fetch other files, so data.js holds the module, the user's presets and the asset
// pack, which only opens in the folder that it was made for.
'use strict';

const canvas = document.querySelector('canvas');
const bytes = (base64) => {
  if (Uint8Array.fromBase64) return Uint8Array.fromBase64(base64);
  const text = atob(base64);
  const out = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) out[i] = text.charCodeAt(i);
  return out;
};

let core; // the module's exports
let renderer;
let paused = false;
let fpsLimit = 0; // Wallpaper Engine's own limit, 0 for none
let followLimit = false; // whether the user wants that limit
let problem = '';
let stale = false; // the canvas needs a new image even if the wallpaper is paused

const text = () => new TextDecoder().decode(new Uint8Array(core.memory.buffer, core.text(), core.text_len()));

function input(data) {
  const source = typeof data === 'string' ? new TextEncoder().encode(data) : data;
  // The memory may move while the buffer grows, so this comes first.
  const address = core.buffer(source.length);
  new Uint8Array(core.memory.buffer, address, source.length).set(source);
}

/** Counts calls of `set`, because some textures depend on the settings. */
let changes = 0;

function set(key, value) {
  changes++;
  input(`${key}=${value}`);
  return Boolean(core.set());
}

function get(key) {
  input(key);
  return core.get() ? text() : undefined;
}

// Forgets an earlier problem, because what has just changed may have solved it.
function retry() {
  if (!renderer) return;
  problem = '';
  stale = true;
  document.getElementById('problem').hidden = true;
  schedule();
}

function say(text) {
  problem = text;
  const note = document.getElementById('problem');
  note.textContent = text;
  note.hidden = false;
}

function report(error) {
  console.error(error);
  say(`Crosswave cannot draw the wave. ${error?.message ?? error}`);
}

function describe(what) {
  core[what]();
  return JSON.parse(text());
}

class Renderer {
  constructor() {
    const gl = canvas.getContext('webgl2', {
      alpha: false, antialias: false, depth: false, stencil: false, powerPreference: 'low-power',
    });
    if (!gl) throw new Error('WebGL 2 is not available.');
    this.gl = gl;
    gl.getExtension('EXT_color_buffer_float');
    gl.getExtension('EXT_color_buffer_half_float');
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.blendFunc(gl.ONE, gl.ONE);
    gl.bindVertexArray(gl.createVertexArray());
    this.most = gl.getParameter(gl.MAX_TEXTURE_SIZE);
    this.grids = new Map();
    this.programs = describe('programs').map((p) => this.program(p));
    this.descriptions = describe('textures');
    this.textures = this.descriptions.map((t) => (t.size ? this.texture(t, t.size) : null));
    this.fitted = ''; // size of the textures that follow the canvas
    core.forget_textures();
  }

  program({ name, vertex, fragment, blocks, textures }) {
    const { gl } = this;
    const program = gl.createProgram();
    const shaders = [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]].map(([type, source]) => {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
      return shader;
    });
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS) && !gl.isContextLost()) {
      const details = [gl.getProgramInfoLog(program), ...shaders.map((s) => gl.getShaderInfoLog(s))];
      throw new Error(`Shader ${name}: ${details.filter(Boolean).join('\n')}`);
    }
    shaders.forEach((shader) => gl.deleteShader(shader));
    gl.useProgram(program);
    for (const [uniform, unit] of textures) gl.uniform1i(gl.getUniformLocation(program, uniform), unit);
    return {
      program,
      blocks: blocks.map(([uniform, length]) => [gl.getUniformLocation(program, uniform), length * 4]),
      units: textures.map(([, unit]) => unit),
    };
  }

  texture({ name, format, filter, wrap, levels, drawn }, [width, height]) {
    const { gl } = this;
    const [layout, type] = {
      R8: [gl.RED, gl.UNSIGNED_BYTE],
      RG8: [gl.RG, gl.UNSIGNED_BYTE],
      RGBA8: [gl.RGBA, gl.UNSIGNED_BYTE],
      RG16F: [gl.RG, gl.HALF_FLOAT],
      RGBA16F: [gl.RGBA, gl.HALF_FLOAT],
      RGBA32F: [gl.RGBA, gl.FLOAT],
    }[format];
    const image = { texture: gl.createTexture(), width, height, layout, type };
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, image.texture);
    gl.texStorage2D(gl.TEXTURE_2D, Math.max(levels.length, 1), gl[format], width, height);
    levels.forEach(([address, length], level) => {
      const data = new Uint8Array(core.memory.buffer, address, length);
      gl.texSubImage2D(gl.TEXTURE_2D, level, 0, 0, Math.max(width >> level, 1), Math.max(height >> level, 1), layout, type, data);
    });
    const smooth = filter === 'nearest' ? gl.NEAREST : gl.LINEAR;
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, smooth);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter === 'mipmaps' ? gl.LINEAR_MIPMAP_LINEAR : smooth);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl[wrap]);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl[wrap]);
    if (!drawn) return image;

    image.framebuffer = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, image.framebuffer);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, image.texture, 0);
    if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE && !gl.isContextLost()) {
      throw new Error(`The graphics driver cannot draw into ${name} (${format}).`);
    }
    return image;
  }

  fit(width, height) {
    const { gl } = this;
    const wanted = `${width}x${height}/${changes}`;
    if (this.fitted === wanted) return;
    this.descriptions.forEach((t, i) => {
      if (t.size) return;
      const size = [core.texture_width(i, width, height), core.texture_height(i, width, height)]
        .map((s) => Math.min(s, this.most));
      const old = this.textures[i];
      if (old?.width === size[0] && old.height === size[1]) return;
      if (old) {
        gl.deleteTexture(old.texture);
        gl.deleteFramebuffer(old.framebuffer ?? null);
        this.textures[i] = null;
      }
      this.textures[i] = this.texture(t, size);
    });
    this.fitted = wanted;
  }

  grid(columns, rows) {
    const { gl } = this;
    const key = `${columns}x${rows}`;
    let grid = this.grids.get(key);
    if (!grid) {
      const indices = [];
      for (let row = 0; row < rows - 1; row++) {
        for (let column = 0; column < columns - 1; column++) {
          const a = row * columns + column;
          indices.push(a, a + columns, a + 1, a + 1, a + columns, a + columns + 1);
        }
      }
      grid = { buffer: gl.createBuffer(), count: indices.length };
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, grid.buffer);
      gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array(indices), gl.STATIC_DRAW);
      this.grids.set(key, grid);
    }
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, grid.buffer);
    return grid.count;
  }

  draw(width, height) {
    const { gl } = this;
    this.fit(width, height);
    let at = core.frame(width, height) >>> 2;
    const ints = new Int32Array(core.memory.buffer);
    const floats = new Float32Array(core.memory.buffer);
    gl.activeTexture(gl.TEXTURE0);
    for (let uploads = ints[at++]; uploads > 0; uploads--) {
      const image = this.textures[ints[at++]];
      const start = ints[at++] >>> 2;
      const texels = ints[at++];
      gl.bindTexture(gl.TEXTURE_2D, image.texture);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, image.width, texels / image.width, image.layout, image.type,
        floats.subarray(start, start + texels * 4));
    }
    for (let passes = ints[at++]; passes > 0; passes--) {
      const program = this.programs[ints[at]];
      const output = this.textures[ints[at + 1]];
      gl.bindFramebuffer(gl.FRAMEBUFFER, output ? output.framebuffer : null);
      gl.viewport(0, 0, output?.width ?? width, output?.height ?? height);
      if (ints[at + 2]) {
        gl.clearColor(floats[at + 3], floats[at + 4], floats[at + 5], floats[at + 6]);
        gl.clear(gl.COLOR_BUFFER_BIT);
      }
      if (ints[at + 7]) gl.enable(gl.BLEND);
      else gl.disable(gl.BLEND);
      const [shape, a, b] = ints.subarray(at + 8, at + 11);
      let uniforms = ints[at + 11] >>> 2;
      at += 12;
      gl.useProgram(program.program);
      for (const [location, length] of program.blocks) {
        gl.uniform4fv(location, floats, uniforms, length);
        uniforms += length;
      }
      for (const unit of program.units) {
        gl.activeTexture(gl.TEXTURE0 + unit);
        gl.bindTexture(gl.TEXTURE_2D, this.textures[ints[at++]].texture);
      }
      if (shape === 0) gl.drawArrays(gl.TRIANGLES, 0, a);
      else if (shape === 1) gl.drawElements(gl.TRIANGLES, this.grid(a, b), gl.UNSIGNED_SHORT, 0);
      else gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, a);
      for (const unit of program.units) {
        gl.activeTexture(gl.TEXTURE0 + unit);
        gl.bindTexture(gl.TEXTURE_2D, null);
      }
    }
  }
}

function advance(seconds) {
  const now = new Date();
  const hour = now.getHours() + now.getMinutes() / 60 + now.getSeconds() / 3600;
  core.advance(seconds, now.getFullYear(), now.getMonth() + 1, now.getDate(), hour);
}

function fitCanvas() {
  const width = Math.max(Math.round(innerWidth * devicePixelRatio), 1);
  const height = Math.max(Math.round(innerHeight * devicePixelRatio), 1);
  if (canvas.width === width && canvas.height === height) return;
  Object.assign(canvas, { width, height }); // this also clears it
  retry();
}

let last; // time of the last image
let due = 0; // when the next one may be drawn
let scheduled = false;

// Nothing runs while there is nothing to draw.
function schedule() {
  if (scheduled || (paused && !stale) || problem || !renderer) return;
  scheduled = true;
  requestAnimationFrame(tick);
}

function tick(time) {
  scheduled = false;
  schedule();
  if (paused) last = undefined;
  if ((paused && !stale) || problem || !renderer) return;
  const period = fpsLimit && followLimit ? 1000 / fpsLimit : 0;
  // A display interval is rarely an exact fraction of the period, so images may come slightly early.
  if (time < due - 2 && !stale) return;
  stale = false;
  // Images out of turn, such as while a colour is being chosen, must not add up to a long wait.
  due = Math.min(Math.max(due + period, time), time + period);
  const seconds = last === undefined ? 0 : (time - last) / 1000;
  last = time;
  try {
    advance(seconds);
    renderer.draw(canvas.width, canvas.height);
  } catch (error) {
    report(error);
  }
}

canvas.addEventListener('webglcontextlost', (event) => {
  event.preventDefault();
  renderer = undefined;
});
canvas.addEventListener('webglcontextrestored', () => {
  try {
    renderer = new Renderer();
    retry();
  } catch (error) {
    report(error);
  }
});
addEventListener('resize', () => core && fitCanvas());

const early = {}; // properties that arrive before the module is ready

let music = false;
let listening = false;
let bands;
let lastAudio;

// These notifications can arrive before the module or even before the initial properties.
let coverSide;
let earlyCover;
let currentColours;
const tellsPlayback = typeof window.wallpaperRegisterMediaPlaybackListener === 'function';
let playing = !tellsPlayback;
let revision = 0;

function thumbnail({ thumbnail: url, primaryColor, secondaryColor, tertiaryColor }) {
  const id = ++revision;
  const prefix = 'data:image/png;base64,';
  const empty = url === '' || url === prefix;
  // If the user switches on album colours halfway through a song the player may not send the
  // thumbnail again. Keep just the three colours Wallpaper Engine has already picked.
  currentColours = empty ? undefined : { primaryColor, secondaryColor, tertiaryColor };
  if (coverSide === undefined) {
    earlyCover = { thumbnail: url, ...currentColours };
    return;
  }
  if (!coverSide) return;
  const send = (pixels, width, height) => {
    if (id !== revision) return; // An older Image may finish after a track change.
    input(pixels);
    core.thumbnail(width, height, playing);
  };
  const clear = () => send([], 0, 0);
  const fallback = () => {
    const colours = [primaryColor, secondaryColor, tertiaryColor].filter(c => /^#[0-9a-f]{6}$/i.test(c));
    if (!colours.some(c => c !== '#000000')) return clear();
    const pixels = colours.flatMap(c => [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)).concat(255));
    send(pixels, colours.length, 1);
  };
  if (empty) return clear();
  if (typeof url !== 'string') return fallback();
  // Check the PNG header before handing the browser a possibly enormous image. Never fetch a URL.
  const maxEncoded = 4 * Math.ceil(8 * 1024 * 1024 / 3);
  if (!url.startsWith(prefix) || url.length > prefix.length + maxEncoded) return fallback();
  try {
    const header = bytes(url.slice(prefix.length, prefix.length + 32));
    const view = new DataView(header.buffer, header.byteOffset, header.byteLength);
    if (view.getUint32(0) !== 0x89504e47 || view.getUint32(4) !== 0x0d0a1a0a ||
        view.getUint32(8) !== 13 || view.getUint32(12) !== 0x49484452 ||
        ![view.getUint32(16), view.getUint32(20)].every(n => n > 0 && n <= 4096)) return fallback();
    const image = new Image();
    image.onerror = fallback;
    image.onload = () => {
      if (id !== revision) return;
      try {
        const small = document.createElement('canvas');
        small.width = small.height = coverSide;
        const context = small.getContext('2d');
        context.drawImage(image, 0, 0, coverSide, coverSide);
        send(context.getImageData(0, 0, coverSide, coverSide).data, coverSide, coverSide);
      } catch {
        fallback();
      }
    };
    image.src = url;
  } catch {
    fallback();
  }
}

if (typeof window.wallpaperRegisterMediaThumbnailListener === 'function') {
  window.wallpaperRegisterMediaThumbnailListener(thumbnail);
}
if (tellsPlayback) {
  window.wallpaperRegisterMediaPlaybackListener(({ state }) => {
    playing = state === (window.wallpaperMediaIntegration?.PLAYBACK_PLAYING ?? 1);
    if (core) core.plays(playing);
    if (coverSide) core.playback(playing);
  });
}

function audio(samples) {
  if (!music || paused || !renderer || problem || samples?.length !== 128) return;
  // Growing Wasm memory detaches all previous views.
  if (bands?.buffer !== core.memory.buffer) {
    const address = core.audio_buffer();
    bands = new Float32Array(core.memory.buffer, address, 128);
  }
  bands.set(samples);
  const now = performance.now();
  core.audio(lastAudio === undefined ? 1 / 30 : (now - lastAudio) / 1000);
  lastAudio = now;
}

function updateAudio() {
  music = Boolean(core.music_enabled());
  const wasEnabled = Boolean(coverSide);
  coverSide = core.cover_side();
  if (!coverSide) revision++;
  if (earlyCover) {
    thumbnail(earlyCover);
    earlyCover = undefined;
  } else if (coverSide && !wasEnabled && currentColours) {
    thumbnail(currentColours);
  }
  if (!music) lastAudio = undefined;
  if (music && !listening && typeof window.wallpaperRegisterAudioListener === 'function') {
    window.wallpaperRegisterAudioListener(audio);
    listening = true;
  }
}

function applyUserProperties(properties) {
  for (const [key, { value }] of Object.entries(properties)) {
    if (value === undefined) continue;
    if (core) set(key, value);
    else early[key] = value;
  }
  if (!core) return;
  followLimit = get('follow_engine_limit') === 'true';
  updateAudio();
  if (renderer) retry();
}

// Wallpaper Engine looks for this object as soon as the page has loaded.
window.wallpaperPropertyListener = {
  applyUserProperties,
  applyGeneralProperties({ fps }) {
    if (fps !== undefined) fpsLimit = fps;
  },
  setPaused(state) {
    paused = state;
    schedule();
    if (state) last = undefined;
    if (state && music) {
      lastAudio = undefined;
      core.pause_audio();
    }
  },
};

(async () => {
  const { instance } = await WebAssembly.instantiate(bytes(CROSSWAVE.module), {});
  core = instance.exports;
  input(CROSSWAVE.presets);
  core.presets();
  for (const [key, value] of Object.entries(early)) set(key, value);
  core.plays(tellsPlayback && playing);
  input(location.href);
  core.place();
  input(bytes(CROSSWAVE.pack));
  if (!core.start()) return say(text());
  renderer = new Renderer();
  followLimit = get('follow_engine_limit') === 'true';
  updateAudio();
  fitCanvas();
  retry();
})().catch(report);
