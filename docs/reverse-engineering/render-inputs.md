# Settings, clock and shader inputs on firmware 4.93

This page lists everything the PPU plug-in gives to the wave's draws and to the surface job: matrices, uniforms,
generated textures, and how the settings files, the clock and the console's modes decide their values. The cloth and the
lattice have their own page, [wave-cloth.md](wave-cloth.md). The passes that follow (glare, tone mapping) belong to the
frame document.

Addresses are hexadecimal segment-zero offsets in the decrypted `custom_render_plugin.prx` (file offset = address +
0xf0). `C` is the controller (application object + 0x80), `W = *(C+0x320)` the lines object, `F = *W` the lattice,
`H` the HDR object. `ss(x)` is `x²(3 − 2x)` with x clamped to 0…1. Names in `code style` with capitals are keys of the
`.mnu` files. Uniform names start with an underscore. Formulas are marked **run** when
[inputcheck.py](../../tools/re/ppu/inputcheck.py) executed the plug-in's code and compared it with ours, and **read**
when they come from the disassembly only.

## Order of one frame

1. Once per second a timer applies the clock (see [Clock](#clock)).
2. Setting transitions advance by `dt` and copy changed values into `C`, `W`, `F` and `H`.
3. Camera (`0x255a4`), tint fades (`0x5334c`), background target with its fade (`0x52ef0`).
4. Cloth, control points and lattice (`0x4f814`), then the surface job starts.
5. Draws. The vertex buffer shown is the one from the **previous** job, so the mesh is one frame late.

## Matrices

**Camera, run.** Eye (0, 0, 2), target (0, 0, −7), up (0, 1, 0). Near 0.1, far 1000. Vertical field of view 0.9250245
rad (53°). Aspect is set from the output. The view matrix is a translation by (0, 0, −2). The projection is the usual
OpenGL one (clip z from −w to w), with `s = 1/tan(0.9250245/2) = 2.00569`:

```text
clip = (s/aspect · x,  s · y,  −1.0002 · z − 0.20002,  −z)               x, y, z in view space
```

`FOVY` in `BACKGROUND.mnu` has **no effect**: its setter `0x23ed4` is empty.

**World, run.** `0x29cc8` builds `world = translate(POS) · rotate(normalize(ANG X,Y,Z), ANG ROT degrees)`.

**Surface job, run.** `0x50cd0` stores `M = P · V · world` at W+0x230. The job also gets `F+0x60` (`FFD SCALE1`),
`F+0x70` (`FFD SCALE2`), `F+0x80` (`FFD OFFSET`), each with w = 1, the padded lattice and the control points. The record
layout is in [wave-surface.md](wave-surface.md). There is no further offset.

## Wave draw

`SHADER` selects `lines0` to `2`. Every preset selects `lines1`. Blending is ONE, ONE. `STATE` 0 skips the draw, 4 draws
lines.

| Uniform | Value | Where |
| --- | --- | --- |
| `_Fresnel`, `_Brightness`, `_Falloff`, `_MipmapBias` | `FRESNEL`, `BRIGHTNESS`, `FALLOFF`, `MIPMAP BIAS` | W+0x28c, 0x288, 0x290, 0x29c |
| `_Spacing`, `_Thinness` | `SPACING`, `THINNESS` | W+0x280, 0x284 |
| eye position, model-view and its inverse | from the same camera | `0x4c94c` |
| `_Stripes`, `_Encode`, `_FresLUT` | two generated textures and `freslut1.tga` | W+0x14, 0x28, 0x20 |

All of these are copied without conversion.

**`_Stripes`, run**, 16 × 4 bytes, the same value in all channels (`0x4bad0`). With `y = row/3`, `d = x/15 − 0.5`:

```text
value = trunc(255 · min(1, (0.5y + 0.5) · (1.01 − 4d²)^(20y³)))
```

**`_Encode`, run**, 4096 × 1 (`0x4b928`). It splits the wave's brightness I (the texture coordinate) into a fine and a
coarse part, so that an 8-bit target can add up many faint layers. `a = 128 · I`:

```text
fine   (bytes 0 and 2) = trunc(255 · fract(a)/4)
coarse (bytes 1 and 3) = trunc(255 · min(1, floor(a)/64))
```

The composite joins them as `8 · (coarse/2 + fine/32)`, which is `8 · I`. The coarse part is full at 4, so the wave's
light ends there. A port with a float target can skip the split and use `min(8 · sum of I, about 4)` (**read**, from the
microcode).

The edge ramp in the second texture coordinate and the index buffer are described in
[wave-surface.md](wave-surface.md).

**Target size, read** (`0x50dd0`). Native size when the screen is higher than 720 lines, otherwise twice the size in
both directions. At 576 lines or fewer the wave is also drawn a second time with a small offset into another colour
channel (flag C+0x1b4).

## Background target

A 64 × 32 picture at C+0x2c, drawn by `back_colours0`, `1` or `2` (`COLOUR SHADER`). `t` is the day fraction 0…1
(C+0x1d0), `m` the month position 0…12 (C+0x1d4). **Run** (`0x52ad8`).

| Uniform | `COLOUR SHADER` 0 | 1 |
| --- | --- | --- |
| `_DayTime` | `2400 · hermite(t)` | `41.6667 · t` |
| `_NightTime` | `2400 · fract(t + 0.5)` | `fract(t + 0.5)` |
| `_MonthTime` | `30 · fract(m)` | same |
| `_NightDayBlend` | `1 + NIGHT BLEND · (day − 1)` | same |
| `_NightBrightness` | `NIGHT WHIT BIAS` | same |
| `_Alpha` | weight of the fade below | same |
| month textures | day and night picture of month `int(m)` and of the next one | same |

```text
hermite(t) = DAYSPREAD · (t(1−t)² − t²(1−t)) + t²(3 − 2t)
day        = ss((t − N2D begin)/(N2D end − N2D begin)) · (1 − ss((t − D2N begin)/(D2N end − D2N begin)))
```

The four times are `NIGHT2DAY` and `DAY2NIGHT` `BEGIN` and `END`, divided by 24. `_Exposure` and `_WhiteSqrRcp` exist in
these programs but are not used.

**Fade, read** (`0x52ef0`). A change of time, month or `COLOUR SHADER` restarts it. The current picture is copied, then
each frame draws the copy and, over it, the new picture with `_Alpha = ss(elapsed/duration)`. `COLOUR SHADER` uses 2 s.

**Month textures.** They are not switched once a month. `m` slides, so each day shows a mix of two months' pictures.

## Composite

`LinesController` puts the background and the wave together (`0x57cf8`, **read**). `tint` is described under
[Modes](#modes).

| Uniform | Value |
| --- | --- |
| `_Colour1` | colour **2** of `BACKGROUND.mnu` · tint (C+0x230): background, at v = 0 |
| `_Colour2` | colour **1** · tint (C+0x220): background, at v = 1 |
| `_Colour3`, `_Colour4` | colours 3 and 4 · tint (C+0x240, C+0x250): wave, at u = 0 and u = 1 |
| `_Tex0` (and 1, 2) | wave target |
| `_Back` | background target |
| `_Noise`, `_NoiseJitter` | 32 × 32 random bytes made once (`0x84e8c`), and two random numbers in 0…1 per draw |
| `_Dither` | 1/255 |
| `_HDRParams` | `(EXPOSURE, 1/WHITE LEVEL², screen fade, GLARE THRESH)`, **run** (`0x70c44`) |

The numbers of colours 1 and 2 really are swapped. The result before tone mapping is

```text
background · mix(_Colour1, _Colour2, v)  +  wave · mix(_Colour3, _Colour4, u)            u, v: screen position 0…1
```

## Exposure tables

Rebuilt every frame (`0x71794`, **run**). They let the composite do tone mapping with two texture reads. With
`x = i/127 · 16 · EXPOSURE` for i = 0…127:

```text
tone[i]  = x · (1 + x/WHITE LEVEL²) / (1 + x) · fade
glare[i] = (f / clamp(f, 0, 1)) · (f − GLARE THRESH) / 8              f = tone[i] before the fade
```

| Texture | Texel (column c, row r) | Used for |
| --- | --- | --- |
| `preexpose_ExposeTex0`, 128 × 128, two half floats | tone[r], tone[c] | red and green |
| `preexpose_ExposeTex1`, 128 × 128, two half floats | glare[max(r, c)], tone[c] | glare strength in alpha, blue |
| `preexpose_Noise`, 32 × 32, new every frame | trunc(255 · min(1, 8 · `DITHER` · (0.5 + 0.5·noise))) | the shader divides it by 8 |

Coordinates are texels, `8 · colour`. The half floats are cut off, not rounded. `glare[0]` is 0/0 on the console; we did
not check that single texel. `DITHER` is 1/255 unless a file sets it. Evaluating the formulas directly in the shader is
simpler. It needs the table's offset of 1/16, see [frame-pipeline.md](frame-pipeline.md#composite-and-tone-curve). `H`
takes these values from `HDR.mnu` in `0x25c0c`. `screen fade` is 1 except when the system dims the whole picture.

## Settings files

A file has the line `#MNU_1.0` and then one `LABEL:type:value` line per setting. The plug-in looks keys up by label. A key
that is missing keeps its value. Top-level files hold start values. `override\<preset>\` holds one file per menu.

Each setting is a 0x60-byte object: current value at +0x38, target +0x3c, start of the transition +0x40, minimum +0x48,
maximum +0x4c, changed flag +0x30. `LINE1` field k starts at 0xc0 + 0x60·k of its menu object, `BACKGROUND` field k at
0xb0 + 0x60·k.

**`LINE1` (`0x29cc8`), run**, all values arrive unchanged.

| k | Key | Goes to |
| --- | --- | --- |
| 0, 1 | `STATE`, `SHADER` | W+0x270, 0x2b8 |
| 2–4 | `DAMPING`, `LENGTH`, `TENSION` | W+0x274, 0x278, 0x27c |
| 5, 6 | `SPACING`, `THINNESS` | W+0x280, 0x284 (a new `THINNESS` also rebuilds `_Stripes`, with the same content) |
| 7–10 | `BRIGHTNESS`, `MIPMAP BIAS`, `FRESNEL`, `FALLOFF` | W+0x288, 0x29c, 0x28c, 0x290 |
| 11, 12 | `TIMESTEP`, `PERTURBATION` | W+0x294, 0x298 |
| 13–19 | `POS X Y Z`, `ANG X Y Z`, `ANG ROT` | world matrix W+0x1f0 |
| 20–22 | `END X Y Z` | W+0x2a0 |
| 23–31 | `FFD SCALE1`, `FFD SCALE2`, `FFD OFFSET`, each X Y Z | F+0x60, 0x70, 0x80 |
| 32–34 | `FFD PARAM 1`, `SHOW FFD`, `FFD SHADER` | F+0xac, W+0x2d8, `0x480ec` |

**`BACKGROUND` (`0x216cc`), read.**

| k | Key | Goes to |
| --- | --- | --- |
| 0–11 | `1 RED` … `4 BLUE` | C+0x220, 0x230, 0x240, 0x250 |
| 12 | `FOVY` | nowhere |
| 13 | `COLOUR SHADER` | C+0x1c8, starts a 2 s fade |
| 14, 20 | `NIGHT BLEND`, `NIGHT WHIT BIAS` | C+0x2d4, 0x2d8 |
| 15–18 | `NIGHT2DAY BEGIN`, `END`, `DAY2NIGHT BEGIN`, `END` | C+0x2dc … 0x2e8, divided by 24 |
| 19 | `DAYSPREAD` | C+0x2ec |

### Transitions

Loading a preset with duration 0 sets the values at once. Otherwise every setting moves from its current value to the
target. A global blend mode decides how (`0x1e8c8`, **run**):

| Mode | Value during the transition | Used |
| --- | --- | --- |
| 0 | linear | not used by the wave |
| 2 | `from + (target − from) · ss(elapsed/duration)` | default |
| 1 | `value = value + 0.01 · (target − value)` **every frame**, duration ignored | console boot |

## Clock

**Run** (`0x10900`, `0x11600`).

```text
t = (hour·3600 + minute·60 + second) / 86400
m = (month − 1) + (day − 1)/days in the month
```

February counts as 28 days. 29 February gives the same value as the 28th.

The preset follows a schedule (`0x9c98c`): `night` until 1:00, `yoake` (dawn) from 5:00 to 7:00, `day` from 11:00 to
13:00, `higure` (dusk) from 17:00 to 19:00, `night` again from 23:00. Between these spans the two neighbouring presets
are mixed with `ss(position in the gap)`, all menus together.

A timer does this **once per second**, with a transition of 1 s for the settings and the background. Mixing and fading
therefore never stop, and there is no visible step at any hour. It pauses while a special mode is active.

The plug-in also computes the colour of the XMB's own interface from the month and the hour and sends it to the system.
It does not tint the wave.

## Modes

**Read**, except the easing curves.

| Situation | Preset | Time |
| --- | --- | --- |
| start of the plug-in | `black`, then the clock | 0 s, then 5 s |
| console boot (`0x110dc`) | `coldboot1`, then `coldboot2`; cloth back to its start state; clock fixed at 10:00 | 0 s, then mode 1 |
| boot finished (`0x11b20`) | the clock | 7.5 s, mode 2 |
| music playing | `music_1` | 2 s or 5.5 s |
| starting a game | `gameboot1` to `5` | 0 to 1.25 s each |

`initial_setting`, `welcome_1`, `welcome_2` and `bright` are loaded with the others (`0x388b8`), but we found no code that
requests them by name. Their use and duration are unknown.

`coldboot2` is requested with 3 s, but mode 1 ignores that: each frame removes 1 % of the distance. Half of the way takes
69 frames (1.15 s), 95 % takes 298 frames (5 s).

**Tint** multiplies the four colours (C+0x260). It is 1 normally. The system's background brightness level n (0…5) sets
it to `1 − 0.15·n` over 1 s. The fade curve is `ss` or, in its second form, `1 − exp(−10 · elapsed/duration)`. **Run**
(`0x5334c`).

## What a user may change while it runs

All of these only replace one number in the chain and can change every frame.

| Control | Act on | Notes |
| --- | --- | --- |
| Speed | frame time before the cloth's accumulator | Keeps the shape. See [wave-cloth.md](wave-cloth.md#settings-that-are-safe-to-change) for all cloth and lattice values. |
| Height, depth | `FFD SCALE2` Y, Z | |
| Thickness | `END Y`, `END Z` at the anchor, `FFD SCALE2` for the whole band | Not `THINNESS`: that is the width of the stripes, and the presets' value is a special case (0/0) in the shader. |
| Position, tilt | `POS`, `ANG ROT` | World matrix. |
| Brightness of the wave | `BRIGHTNESS` and `FRESNEL` together | Light is added before tone mapping, so high values turn white. |
| Contrast of the folds | `FALLOFF`, `MIPMAP BIAS` | |
| Background colour | colours 1 and 2 | They multiply the month picture, as a vertical gradient. For a free choice of colour, replace the background target. |
| Wave colour | colours 3 and 4 | Horizontal gradient. The wave's light itself has no colour, so this sets it exactly. |
| Overall dimming | tint, or `EXPOSURE` | The tint covers background and wave, not the particles. `EXPOSURE` also changes the glare. |
| Time of day, season | `t` and `m` | Any value is valid. The preset schedule can use another time than the background. |
| Night look | `NIGHT BLEND`, `NIGHT WHIT BIAS`, the four times, `DAYSPREAD` | Keep each `BEGIN` below its `END`. |

Set user values **after** the preset transitions. Otherwise the next one-second update overwrites them.

## Evidence

```text
python -I tools/re/ppu/inputcheck.py custom_render_plugin.prx vsh.elf qglbase.prx
```

| Check | Values | Largest difference |
| --- | ---: | --- |
| `LINE1` keys to fields | 26 | 0 |
| world matrix, 40 random settings | 640 | 1.1e−7 |
| projection, view, combined matrix | 80 | 1.9e−7 |
| background uniforms, 300 random states | 2,400 | below 5e−4 on day and night time (range 0…2400), 9.5e−7 on the others |
| choice of month textures | 1,200 | 0 |
| tint fade, both curves | 122 | 1.7e−7 |
| setting transitions, modes 0, 1, 2 | 222 | 0, 0, 3.5e−7 |
| `_Stripes`, `_Encode` | 16,640 bytes | 0 |
| exposure tables | 65,026 | below 1e−3 relative (cut-off half floats) |
| dither noise | 1,024 bytes | 0 |
| clock: day fraction, month, position in the schedule | 1,200 | 8e−6 |
| clock: pair of presets | 400 | no wrong pair |

Independent signs: the camera gives the projection that [ps3waves](https://github.com/aaslam12/ps3waves) read from a
captured frame (2.00569 and 1.1282), and the emulated frame sets `_Exposure` and `_WhiteSqrRcp` to what the formulas
here predict from the preset's settings.

**Not verified.** Which system event starts each mode, and the durations of the music and game modes in practice. How
settings behave that a preset leaves out (we read: they keep their value). Nothing on this page was compared with a
capture of our own.
