# From the wave to the screen on firmware 4.93

This page describes what happens around the wave's own draw: the targets and their order, how background and wave are
joined, the tone curve, the glare, the dither, and which way up everything is. The values that go in are on
[render-inputs.md](render-inputs.md), the particles on [particles.md](particles.md), the shader format on
[rsx-shaders.md](rsx-shaders.md).

Addresses are hexadecimal segment-zero offsets in the decrypted `custom_render_plugin.prx`; those marked *lib* are in
`qglbase.prx`, a thin OpenGL-like library. `T` is the tone curve. Names with capitals are keys of `HDR.mnu`. "Step" is
1/255 of the output. Each statement is marked:

- **run**: [trace.py](../../tools/re/frame/trace.py) executed the plug-in's and the library's code and recorded the
  commands, or [verify.py](../../tools/re/frame/verify.py) executed the microcode and compared it with our formula.
- **read**: from the disassembly only.
- **inferred**: not visible in the code. It depends on the graphics chip or on the system's user interface.

The orientation of the month pictures and the tone curve were also compared with two pictures of real consoles, see
[Comparison with a console](#comparison-with-a-console).

## The most important points

1. Order: background, wave, tone curve, glare, particles. The **particles come last**. They get no tone curve and cause
   no glare.
2. The first row of a month picture is at the **bottom** of the screen. Left and right are not mirrored.
3. The glare is added **upside down**. A bright spot near the bottom glows near the top. In the real menu the glare is so
   weak that this cannot be seen.
4. The tone curve starts at a light of **1/16**, not 0. Everything darker is black.
5. There is no automatic exposure, although the code measures the brightness.

## Order of the passes

The frame driver is `0x1b184`. All rows **run** at 1280 × 720 (day) and 1920 × 1080 (night), except the last one.

| # | Pass | Target | Blend | Notes |
| --- | --- | --- | --- | --- |
| 0 | background (`0x52ef0`) | 64 × 32, half float | over the old picture, by `_Alpha` | Before the driver, in the layer update `0x27d64`. Every frame. |
| 1 | tone tables and noise (`0x71794`) | two 128 × 128, one 32 × 32 | written by the CPU | The screen is **not** cleared. |
| 2 | wave (`0x57cf8`) | see below, 8 bits, red and green only | ONE, ONE | Cleared to 0. No multisampling. |
| 3 | composite, `LinesController` | screen | none, replaces | Background + wave, tone curve, dither. Glare strength goes to alpha. |
| 4 | glare source (`0x79818`) | 128 × H/2, then 128 × 64, half float | none | Reads the screen back. |
| 5 | glare (`0x7b0a4`) | six levels from 128 × 64 to 4 × 2, then 128 × 64 | none, then ONE, ONE | |
| 6 | brightness measurement | 32 × 32 | none | The result is not used. |
| 7 | `ToneApplyDisplay` | screen | ONE, ONE | Adds the glare. No second tone curve, despite the name. |
| 8 | particles, two passes | screen | ONE, ONE, alpha > 0 | **Read**: see below. |

**Where the particles come in.** The driver calls the start of the HDR block, the wave layer, the end of the HDR block
(passes 4 to 7), and then the particle layer. The only branch is a switch that leaves the particles out (**read**). Blend
and alpha test are set for the particles at the end of pass 7 (**run**). The switch is off in the traced application, so
the particle draws themselves were not recorded.

## Which way up

The library knows targets with "Y inversion" (its own error text, *lib* `0x1ed58`). For such a target it negates the
vertical viewport scale and counts scissor rows from the other end (*lib* `0x21a1c`, `0x217ec`).

- The plug-in wraps each display buffer itself and marks it as inverted (`0x6268`), then makes it the default target
  before each frame (`0x1463c`). Its own targets are not inverted. **Read**, and **run** with a buffer made by the same
  library calls: viewport scale −360 for the screen, +360 or its equivalent elsewhere.
- Every full-screen quad has position (−1, −1) at texture coordinate (0, 0). **Run.** The composite's grid does the same.
- So v = 0 is the bottom of the screen and the side of the wave's **negative y**. For u, 0 is left.
- The loader of the month pictures keeps the row order (*lib* `0x3ada4`, `0x27fdc`, **read**), and `back_colours0` does
  not turn it (**run**). So the first row of the file is at v = 0: at the **bottom**.

That the display shows the first row of its buffer at the top is **inferred**, but the wave and the background cannot
change places relative to each other. The pictures agree: by night the first row is bright and the last one dark,
which makes a glowing horizon under a dark sky.

**The glare is turned over.** Pass 4 reads the inverted screen into a target that is not inverted, with an unchanged
quad. Pass 7 draws with the same quad onto the inverted screen. Nothing in between turns the picture again: no uniform,
texture state or texture coordinate differs between an inverted and a normal screen, only viewports and scissors
(**run**). Row r of the screen therefore lights row H − 1 − r. This does not depend on how the display shows its buffer.
It is probably an oversight by the authors. The wave lies near the middle and the glare is soft, so it is easy to miss.
Crosswave copies it for the original look only. With the user's own brighter colours it would look like a ghost.

## Wave target

**Run.** Above 720 lines: one target with the size of the screen. At 720 lines: twice the size in both directions, drawn
in two bands (2560 × 736 each) that overlap by four rows on the screen. At 576 lines and fewer there is a second, shifted
wave in the other two channels (**read**).

The composite reads this target with the chip's 3 × 3 convolution filter and a shift of a quarter pixel. Its weights are
1-2-1 in both directions (**inferred** from the filter's name). This is the only antialiasing.

## Composite and tone curve

For each colour channel, with D the wave's light (at most 0.53125 after the split described in
[render-inputs.md](render-inputs.md#wave-draw)), and u, v from the lower left corner:

```text
light = D · mix(colour 3, colour 4, u)  +  picture · mix(colour 2, colour 1, v)
e     = max(0, light − 1/16) · 128/127 · EXPOSURE
T     = e · (1 + e / WHITE²) / (1 + e)
```

Colours 1 to 4 already contain the tint. Colour 1 is at the top, 2 at the bottom, 3 left, 4 right.

The offset of 1/16 comes from the table read: the shader looks up texel coordinate `8 · light`, and the first texel's
centre is at 0.5. Where one channel is below 1/16 and another is not, the read partly leaves the table. What the chip
returns there is **inferred** to fade to black, which would dim the other channel a little.

**Strength for the glare**, in alpha: with `peak` the largest channel of T before clipping,

```text
strength = max(peak, 1) · (peak − GLARE THRESH) / 8          cut to 0…1, stored in 8 bits without dither
```

The table for this is indexed by blue on one axis and the larger of red and green on the other. Between texels this
gives greys a little more than the formula. With `a = 8 · light(blue)` and `b = 8 · max(light(red), light(green))`, taken
relative to texel centres, both in the same cell i, and fractions f and g:

```text
extra = (S[i+1] − S[i]) · min(f, g) · (1 − max(f, g))
```

The grey test picture loses up to 8.9 steps of glare without this term. Saturated colours do not need it.

**Dither**: a new 32 × 32 picture of random steps 0 to 7 each frame, the same for red, green and blue, 0 for alpha. The
composite adds `noise/8` of a step before rounding.

## Glare

**Source, run.** `clip(T) · 8 · strength`, which is `clip(T) · max(peak, 1) · (peak − GLARE THRESH)`. It is averaged from
the screen to 128 × 64 in two reads with 16× anisotropic filtering, close to a box average (**inferred**).

**Levels, run.** Six levels, each a 2 × 2 average of the one before. `TEX SIZE` and `TEX MAX MIP` are read from the file
but have no effect (`0x25c0c`). The glare therefore has the same size relative to the picture at every resolution.

**Blur, run.** On each level, first along rows, then along columns, with one radius σ per colour (`R`, `G`, `B RADIUS`):

```text
n      = trunc(3σ) − 1                                       texels on each side, at most 7
w[k]  ∝ exp(−k² / 2σ²)                                       sum over −n…n is 1
```

**Sum, run.** From the smallest level to the largest, with bilinear enlargement onto 128 × 64:

```text
weight[i] = GLARE LEVEL² · POW^i / (POW^0 + … + POW^5)
```

The level really enters twice. With the presets that Crosswave uses, each level weighs roughly half as much as the one
before it, so most of the glare is narrow.

**Edges.** All glare textures use the clamp mode that mixes with a border colour, and the border is black (**run**). That
this darkens the glare near the edges of the picture is **inferred**.

**Addition, run.**

```text
screen = min(1, screen + max(0, turned glare − noise/8))
```

Where there is glare, this takes the dither's brightening away again. Elsewhere the dither adds 7/16 of a step on average.

For the day preset the synthetic test picture gets about 60 steps of glare at most and 12 on average. The real menu is
much darker: with the month pictures and the wave, the glare adds less than one step on average in every month.

## What exists but does nothing here

- Loaded, but used only with other settings: `ApplyDisplay`, `BloomCone`, `BlurAcc`, `DoubleGaussian`,
  `GaussBloomAndBlur`, `GlareSourceNoTone`, `LinesEdge`, `bg_copy`, `back_colours1`, `back_colours2`, and
  `LinesControllerQuin` (576 lines and fewer).
- In the firmware, but never named by the plug-in or the library: `ApplyGlare`, `BloomDecay`, `BlurOutput`,
  `BlurOutputFG`, `CopyMRT`, `CopyVarAlpha`, `GlareSourceMRT`, `ToneApplyDisplayMRT`, `ToneMap`, `ToneMerge`, `ToneSplit`,
  and the pair called `background`.

## A cheaper frame with the same result

Crosswave draws this frame, except that step 2 reads the wave at its own size.

1. Draw the wave into a two-channel target at output size. Read it with four bilinear samples, half a texel away in each
   diagonal direction: that is the 1-2-1 filter. Multisampling changes only a few stray pixels.
2. Shade it at 1024 × 512 with four bilinear reads per texel and the formulas above. Average to 128 × 64.
3. Blur the six levels, side by side in one texture. Add them up at 128 × 64.
4. One full-screen pass: background, wave, tone curve, glare with **1 − v**, dither.
5. Particles.

Nothing is read back from the screen. To copy the dark edges with ordinary edge clamping, multiply each enlarged or
blurred read by `min(1, s·W + 0.5, (1 − s)·W + 0.5)` per axis, with W the level's size.

Differences from the unquantised console frame for a synthetic picture at 2880 × 1800, in steps:

| Change | Day: rms | 99 % below | largest |
| --- | ---: | ---: | ---: |
| the console's own 8-bit rounding and noise | 0.80 | 2.04 | 3.19 |
| tone curve as a formula instead of the table | 0.03 | 0.08 | 0.10 |
| **the frame above** | **0.18** | **0.78** | **1.80** |
| glare from a 512 × 256 wave | 0.51 | 2.20 | 3.93 |
| glare from a 128 × 64 wave | 1.33 | 5.74 | 10.5 |
| glare from the picture before | 0.11 | 0.48 | 0.77 |
| no dark edges | 0.97 | 4.48 | 20.1 |
| wave at output size without the 3 × 3 filter | 0.73 | 3.69 | 19.5 |
| wave at half size | 0.43 | 2.14 | 14.4 |
| **glare the right way up** | **16.5** | **44.4** | **49.5** |
| no glare | 16.7 | 53.5 | 58.6 |

For the night preset the frame above has 0.21 rms, for the grey picture 0.16. How much the turned glare matters depends
on how different the upper and the lower half are. In the test picture one half is much brighter.

## Corrections to what others wrote

The notes of [ps3waves](https://github.com/aaslam12/ps3waves) describe the same passes. They found the offset of 1/16
before the tone curve. On three points we come to another result:

- There **is** a tone curve. At a `WHITE LEVEL` of 1 the formula is linear, and by night the setting is close to that.
  By day it is not.
- The offset of 1/16 comes with a factor of 128/127.
- The last pass does not remove the dither. It does so only where there is glare.

Two more things are easy to get wrong:

- `GLARE LEVEL` counts squared, and the glare's size does not follow the settings that seem to control it.
- [render-inputs.md](render-inputs.md#exposure-tables) says that direct formulas differ by less than 0.1 %. That holds for
  the table's entries. A shader also needs the offset of 1/16 and, for greys, the extra term.

## Evidence

```text
python -I -B tools/re/frame/trace.py PRX_DIR LINES_DIR 1280x720 day          about 30 s, prints the whole frame
rustc -O --edition 2024 -o refframe tools/re/frame/refframe.rs
python -I -B tools/re/frame/verify.py LINES_DIR ./refframe 2000
./refframe report LINES_DIR                                                  about a minute, prints the error table
```

`PRX_DIR` holds your own decrypted `custom_render_plugin.prx` and `qglbase.prx`, `LINES_DIR` an unpacked `lines.qrc`.
All three read the presets' settings from it. Keep the trace outside the repository.

| Check | Cases | Largest difference in steps |
| --- | ---: | --- |
| composite, day and night | 3,886 | 0.20 in colour, 0.06 in strength |
| glare source | 2,000 | 0.0001 |
| blur, three colours | 200 | 0.16 (the chip's half floats) |
| sum of the levels, final addition | 2,000 | 0.0000 |
| tone tables in emulated memory against the formula | 2 × 16,129 texels | 9e−4 relative |
| noise values in emulated memory | 1,024 | 0…7, alpha 0 |

The first entry of the strength table is 0/0 on the console and holds "not a number". We treat it as the limit, 0.

**Not verified.** Everything marked **inferred** above: the filter weights, the anisotropic average, the mixing with the
border, and what alpha becomes when the table returns "not a number". The pixel format of the display buffer is the one
the plug-in writes into its description (8 bits per channel). The upside-down glare has not been seen on a console. It
would take a file with a much lower `GLARE THRESH` to show it.

## Comparison with a console

Two pictures of real menus with the original background, one green (March) and one blue (August), were reduced to a grid
of 16 × 9 medians and compared with Crosswave's picture for the same month by day.

| March, without the rows that the menu covers | Correlation, red / green / blue |
| --- | --- |
| first row of the month picture at the bottom | 0.96 / 0.95 / 0.91 |
| first row at the top | −0.21 / 0.14 / −0.05 |

Both pictures have video levels (16 to 235). With that converted, the average of each colour in March differs by at most
three steps. Leaving out the offset of 1/16 in the tone curve brightens everything by about 17 steps or more. The pictures themselves are not in this
repository.
