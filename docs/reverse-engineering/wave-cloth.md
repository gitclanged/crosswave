# Wave cloth and lattice on firmware 4.93

The wave starts as a small spring net of 19 × 19 points. The PPU plug-in moves it in fixed 60 Hz steps, blends
between the last two steps, flattens it near its anchored end and hands it to the surface job. A second, much coarser
motion comes from a lattice of 8 × 4 × 4 points that a fragment program animates. The job bends the net with that
lattice ([wave-surface.md](wave-surface.md)).

Two facts to get right first:

- **The cloth supplies the fine ripple. The lattice supplies the travelling wave**, the slow bob and most of the length.
- **Neither clock jumps visibly.** The cloth clock returns to 0 after 10 units, but the lattice then crossfades from
  the old clock to the new one over 201 frames.

Addresses are hexadecimal segment-zero offsets in the decrypted `custom_render_plugin.prx` (file offset = address +
0xf0). `W` is the lines object and `F = *W` the lattice object. Names in `code style` with capitals are keys of
`LINE1.mnu`. The executable model is [cloth.py](../../tools/re/ppu/cloth.py). What was run and what was only read is
listed under [evidence](#evidence).

## Net

A point has the index `strand · 19 + point`. Point 0 is the free end, point 18 is anchored. All vectors are float4. The
w lane is 1 for positions and 0 for velocities, and every operation below also runs on w without changing it.

| Field | Content |
| --- | --- |
| W+0x2c, +0x30 | points per strand, strands (both 19) |
| W+0x44 | control points for the surface job (361 float4) |
| W+0xa4, +0xd4 | positions of the previous and the current step |
| W+0x164 | velocities |
| W+0x2c0, +0x2c4 | cloth clock `t`, anchor phase |
| W+0x2cc, +0x2d4 | step accumulator, noise counter |

### Start state

The plug-in contains three stored states of 361 positions and 361 velocities (xyz triples). The loader `0x4e624` takes a
variant number. **Only variant 1 is ever requested**, by the single caller `0x50da8`.

| Variant | Positions | Velocities | Used |
| --- | --- | --- | --- |
| 0 | `0x95a40` | `0x96b2c` | no |
| 1 | `0x97c18` | `0x98d04` | at start-up and when a console or game boot animation begins |
| 2 | `0x99df0` | `0x9aedc` | no |

Loading copies the state to the previous, current and control arrays and sets the clock, phase, accumulator, noise
counter and lattice crossfade to 0. The clock values that the loader passes first are overwritten.

**A port does not need these tables.** Start with straight strands, `x = 0.29 · (18 − point)`, y and z on the anchor
curve below, no velocity, and run 1000 steps with `DAMPING` at 0.02. With the daytime settings, the mean free end then
stays between 5.0 and 5.5 and the spread of y and z is 0.32–0.36 and 0.26–0.29. The stored state gives 4.6–5.1,
0.22–0.42 and 0.21–0.29 over its first 6000 steps. Starting with velocities at 0 and no extra damping is not good
enough: the net folds back on itself for more than a minute.

## One step

`0x4bed0`. Everything is single precision. `h = TIMESTEP · 0.0001`.

1. Copy current to previous.
2. `t = t + h`. If `t > 10`, set `t = 0` and start a lattice crossfade (see below).
3. For each strand `s`, for each point `p` (positions do not change in this loop, velocities do):
   1. if `p > 0`: spring to the neighbour `p − 1`;
   2. if `p > 1`: stiff spring to `p − 2`;
   3. if `s > 0`: spring to the same point of strand `s − 1`;
   4. if `s > 1`: stiff spring to strand `s − 2`;
   5. add `PERTURBATION · (noise(), noise(), noise())` to the velocity, x then y then z.
4. For each point: `P = P + V · h`, then `V = V − V · (DAMPING · TIMESTEP)`.
5. Ends (`0x4bce0`).

The springs, with `d = P[j] − P[i]` and `n = d / |d|`:

```text
spring        f = n · ((|d| − LENGTH) · TENSION)            V[i] += f    V[j] −= f
stiff spring  f = (n · (|d| − 2·LENGTH)) · (10 · TENSION)   V[i] += f    V[j] −= f
```

Forces are not multiplied by the time step. That is why `TIMESTEP` changes the character of the motion and not only its
speed (see [settings](#settings-that-are-safe-to-change)).

The ends, for each strand `s`:

```text
phase  = phase + 0.1 · (t − phase)                          once per step
a      = s/19 + phase
V[free end].x    += 0.02 · TIMESTEP                         steady pull along +x
P[anchored end]   = (0,  END Y · (0.5 + 0.5·sin 11a),  END Z · 0.5 · (1 + cos 15a))
V[anchored end]   = 0
```

`END X` is stored but no code reads it. After a clock wrap the phase catches up from about 10 to 0 within roughly a
second, so the anchored ends race backwards along their curve. They only move inside a box of `END Y` × `END Z`.

### Noise

A counter is incremented before every call. It restarts only when a state is loaded.

```text
n = counter · 8192 xor counter                               32-bit unsigned
n = (n · (n·n·15731 + 789221) + 1376312589) and 0x7fffffff
noise = 1 − n / 2^30                                         −1 … 1
```

The graphics library uses the same hash with its own counter for its other random numbers.

## Time

Each frame (`0x4f814`) gets `dt` in seconds from the system:

```text
acc = acc + 60·dt
while acc > 1:  step;  acc = acc − 1
```

The test is "greater than 1", so an exact 1.0 waits for the next frame. The plug-in has no step limit of its own. The
limit comes from `dt` (vsh.elf, `0x3981d4` and `0x3721f8`–`0x372454`): it is the average of the last six frame times,
each cut to 0.1 s, rounded to whole display periods when it is within a tenth of one. So at most 6 or 7 steps run in one
frame, and after a long stall the wave continues where it was.

A full clock cycle takes `10 / (0.006 · TIMESTEP)` seconds. With the time-of-day presets that is roughly a quarter of an
hour.

## Control points

Every frame, also when no step ran, `0x4f8a0` writes 361 points:

```text
q = previous · (1 − acc) + current · acc
d = q.x − FFD PARAM 1
g = 0.3                                                      if d < 0
g = 1.3 − cos(d·π/2) · r²·(3 − 2r),   r = 1 − min(d/5, 1)    otherwise
point = (q.x,  q.y · g,  q.z · g)
```

`FFD PARAM 1` is negative in every preset and `q.x` is rarely below 0, so the first case is almost never used. With the
presets' values the factor **widens the anchored end**, at most to about twice its size. A waist follows near the
middle, where the factor is only a little above 1. At the free end it is 1.3.

## Lattice

### Texture

The lattice has 8 × 4 × 4 points, stored in one row of 128 float4 texels, x fastest. The input texture `_UVW` holds
`(i/8, j/4, k/4, 0)`, so its largest values are 0.875 and 0.75, not 1. A fragment program writes one displacement per
texel, the PPU reads the row back and computes

```text
D = texel · FFD SCALE1 + FFD OFFSET
```

Then `0x47b1c` repeats the border points to 11 × 7 × 7 (indices −1 to 9, −1 to 5, −1 to 5, clamped). The job receives
`D`, never the raw texels. `FFD OFFSET` has w = 1 and the programs write w = 0, so the bent point ends up with w = 1.

### Programs

`FFD SHADER` selects `ffd_shader0` to `3`. All presets use shader 1. The uniforms are `_Time = T` and
`_Param1 = FFD PARAM 1` (no program reads the second one). With `(u, v, w)` from `_UVW`, and
`G(k, c) = exp(−k · (u − c)²)`:

```text
gain(u)     = 0.24 · (1 + tanh(u − 1/2))                     larger towards the free end
swell(T)    = (3 + sin 2T) · exp(−T/10000)
travel(u,T) = gain(u) · swell(T) · sin(7.85u − 2.5T − 1.25)

shader 1   x = 0.2u + 1.3u² − 0.15
           y = travel(u,T) + 0.5·sin(0.25T) + G(50, (sin 0.1T + 0.2)/1.2) + 0.125·sin(T − 6.28w)
           z = 0
```

Shaders 0, 2 and 3 are variants that no preset selects. They bend the cloth in the same manner with other numbers.

The notes of [ps3waves](https://github.com/aaslam12/ps3waves) publish the formula of shader 1 too. Our reading of the
microcode agrees with it.

### Time and wrap

`T = 10 · t`, set every frame from the cloth clock (`0x4c4e4`). It changes only when a step runs, and is not
interpolated. It runs from 0 to 100.

When the clock returns to 0, `0x47af0` keeps the old value as a second clock `T'` and sets a weight `w = 1`. While
`w > 0`, every frame (`0x4a220`)

```text
T' advances by the same amount as T
lattice = mix(lattice(T), lattice(T'), w²·(3 − 2w))
w = max(0, w − 0.005)                                        per frame, not per second
```

So the old lattice is drawn for 201 frames and fades with a smooth curve. Changing `FFD SHADER` starts the same kind of
fade (`0x480ec`); if one is still running, its current result becomes the new starting picture.

## Where the fitted corrections of ps3waves come from

[ps3waves](https://github.com/aaslam12/ps3waves) placed the wave with a chain read from the firmware and corrected it
with values fitted to captured frames. The names in brackets are its switches.

The job computes `L = (p − OFFSET)/SCALE1` and returns `(L + ΣB·D) · SCALE2`. Insert `D` from above. The B-spline weights
add up to 1, so for each axis

```text
result = p · SCALE2/SCALE1  +  (texel · SCALE1) · SCALE2  +  OFFSET · SCALE2 · (1 − 1/SCALE1)
```

- **An extra factor `SCALE1` on the whole sum is wrong.** It belongs to the lattice part only. Applied to everything it
  stretches the free end by about 13 units.
- **Dropping the cloth's own x ("bend-x") is wrong.** The first term is real. At the free end it is 2.6 to 3 units.
- **The shift of 0.048 ("lat-shift") does not exist.** It replaced the missing first term: the slope of the x curve
  times 0.048 is close to that term over most of the length.
- **`OFFSET` is not added at the end ("add-off").** It is subtracted from the cloth point, where it also decides which
  lattice cell is used, and added to the lattice. With `SCALE1` Y close to 1 the two nearly cancel in the result.

There is no other offset on the PPU side. With the exact chain, 5000 steps of the daytime preset give a right edge
between 8.0 and 11.7, a left edge between −10.6 and −10.4 and a mean depth between −6.6 and −6.2 in view space. The
notes of ps3waves report 8.2 to 10.7 for the right edge and −6.6 to −6.0 for the mean depth in captured frames. We have
not compared with a capture of our own.

## Settings that are safe to change

Measured with the formulas above in double precision: 600 steps (10 seconds) from the stored state with the daytime
settings, one setting changed at a time. Longer runs were not made for most values.

**Keep `DAMPING · TIMESTEP` below 2.** At 4 the velocities grow without limit and the positions become NaN. At exactly 2
the net still moved normally for 600 steps, but its velocities no longer died down. The menu allows much higher products.

| Setting | Effect | Advice |
| --- | --- | --- |
| speed | multiply `dt` before the accumulator | **Best way to change the speed.** The shape stays the same. Allow as many steps per frame as the speed needs. |
| `TIMESTEP` | speed of both clocks, but also pull and effective stiffness | The presets stay well below 8. From 8 upwards the net gets longer (free end 5.5, at 32 already 6.6). |
| `PERTURBATION` | roughness of the ripple | 0 to 0.3 changes little within 10 s. At 1 the net trembles. |
| `DAMPING` | how long ripples live | Very small in most presets. From 0.01 the cloth is calm and only the lattice moves. |
| `LENGTH`, `TENSION` | size and stiffness | Not useful for users. They fold or shorten the net (`TENSION` 4: free end 3.8, `LENGTH` 0.2: 1.9). |
| `END Y`, `END Z` | thickness at the anchor | Free to change. |
| `FFD PARAM 1` | where the anchored end is widened | Free to change. Above 0 it pinches the band at that x. |
| `FFD SCALE2` Y, Z | height and depth of the whole shape | **Best amplitude control.** Also scales the ripple. |
| `FFD SCALE1` Y | height of the lattice motion only | Also divides the cloth's y, so the ripple gets weaker as the wave gets higher. |
| `FFD SCALE1` X, `SCALE2` X | length | Change `SCALE2` only, and move `POS X` with it. |

To change only the lattice motion, multiply the texel's y before `D` is computed. This has no side effect, but it is not
a setting of the console.

## Evidence

**Run.** [clothcheck.py](../../tools/re/ppu/clothcheck.py) executes the plug-in's own code in a small PowerPC interpreter
next to `cloth.py` and compares every float of the previous, current and velocity arrays, both clocks and the counter.
Sine and cosine come from the console's own library in `vsh.elf`, also interpreted.

| Case | Instructions | Result |
| --- | ---: | --- |
| stored state 1, 60 steps, daytime settings | 39,758,940 | bit-exact |
| state 1, 4 steps across the clock wrap | 2,650,622 | bit-exact |
| states 0 and 2, 2 steps each, other settings | – | bit-exact |
| 6 frames of different length (11 steps), control points included | 7,856,321 | bit-exact |
| 2 steps, host sine instead of the console's | 1,325,298 | 5 of 4,332 floats differ, at most 3e−8 |

[inputcheck.py](../../tools/re/ppu/inputcheck.py) `lattice` runs the lattice update for 260 frames after a wrap: clocks and
blend weight agree within 2.2e−4 (at clock values near 100), the scaled points and the padding exactly. The state loader
was run for all three variants.

Our placement formula was compared with control points that the emulated SPU program produced from the
stored state: at most 3.8e−4 apart in clip space. Without the cloth's own x the error is 2.95.

**Read only.** The source of `dt` in `vsh.elf`, and the fragment programs of the lattice (read from their microcode, not
executed here).

**Not known.** The PPU's reciprocal square root estimate is a hardware table. The interpreter uses the correctly rounded
value, followed by the same refinement step as the console. With an estimate of only 12 bits, velocities differ by up to
1.4e−6 after two steps, so a real console's net will drift away from ours slowly. Statistics, not single frames, are the
right way to compare with a capture.
