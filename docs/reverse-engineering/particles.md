# Sparkle particles on firmware 4.93

The work is split between two programs. **The PPU plug-in creates every particle. The SPU
program only moves, kills and writes them out.** Port both halves, or the sparkles will have
the right physics in the wrong place.

Each frame, at 60 Hz:

1. Apply the births that were queued for this frame (`0x5cad0`).
2. Swap the particle arrays (`0x60df8`), copy the settings block and start the SPU job (`0x62464`).
3. The job advances every live particle once, including those just born, and writes one
   32-byte vertex record per survivor.
4. The plug-in draws that buffer twice, additively.

Nothing uses the real frame time. `delta time` is a setting, and ageing is per frame. Run the
simulation at a fixed 60 Hz and interpolate if the display is faster.

Addresses are hexadecimal. `SPU` marks local store addresses in `particles.elf`. All others are
segment-zero offsets in the decrypted `custom_render_plugin.prx` (file offset = address + 0xf0).
Names in `code style` with spaces are keys of `PARTICLES.mnu`. The executable model is
[refsim.py](../../tools/re/particles/refsim.py). [How it was checked](#evidence) is at the end.

## Particle and pool

A particle is 48 bytes: position xyz and age, velocity xyz and ageing rate, orientation
quaternion. Age runs from 0 to 1. Age −666 marks a free slot.

The pool has **2048 slots** (`0x2df88`, rounded up to a multiple of 512 at `0x60b14`) and a
last-in first-out list of free slots. A birth without a free slot is lost. A new particle keeps the
orientation that the slot's previous owner had. A slot that was never used has the identity.

## Birth

### Where

Births happen **at vertices of the wave mesh**, a grid of 128 × 128. There is no interpolation
between vertices and **no offset along the normal**. The mesh buffer holds clip positions, so the
plug-in multiplies each vertex by `inverse(clip matrix) × world matrix` (`0x32170`–`0x32244`).
Positions and velocities are in world space.

Two emitters choose vertices (`0x30b80`). `u` is a fresh random number in [0, 1], `r` one in [−1, 1].

* **Batch** (`0x2dde4`). If `u < emit prob`, pick `int(emit per frame)` vertices. The test is made once for
  the whole batch. Each vertex is `i = int(u·127)`, `j = int(u·127)`, so the last row and column
  are practically never used.
* **Streak** (`0x2dbf4`). While idle, start with probability 0.06 at a random vertex with a
  countdown of `int(r·80) + 100`. While running, every second frame pick `(i, j)`, then advance
  `i` by one. It ends when the countdown reaches zero or `i` leaves the grid. This draws a short
  line of sparkles along the cloth.

**A vertex picked in one frame gives birth in the next**, because the launch direction is the
vertex's own movement between those two frames. The birth position is the newer one.

### Velocity

For a picked vertex that moved from `A` to `B` (`0x30cb8`–`0x312e0`):

```text
v     = (B − A) / dt              no birth if |v| < 0.0001
n     = v / |v|                   reversed if u1 < emit neg prob
theta = u2 · emit cone angle      degrees, from n
phi   = u3 · 360°
d     = cos(theta)·n + sin(theta)·(cos(phi)·t + sin(phi)·b)
d     = d + (emit vel zscale − 1) · dot(d, a) · a
speed = max( sqrt(|v| · emit vel mul · (1 + emit vel var · r4)), emit vel min )
rate  = max( aging speed · (1 + aging variance · r5), 0.001 )
```

* `dt` is the `delta time` setting, not 1/60.
* Speed follows the **square root** of the surface speed. Doubling the wave speed makes launches
  about 1.41 times as fast, where they are above the minimum.
* `t` is the longest of `(0, z, −y)`, `(−z, 0, x)`, `(y, −x, 0)` built from `n`, normalised. A tie
  goes to the later one. `b = n × t`.
* `a` is the camera's viewing axis, `normalise(eye − target)`. In nearly all presets
  `emit vel zscale` keeps every launch in the plane of the screen. `d` is **not** normalised again.
* The random numbers are drawn in the order of their index.

### Random numbers

The plug-in calls a counter hash in `qglbase.prx` (`0x5f578` there): `c = c + 1`, `n = c xor (c << 13)`,
`n = n·(n·n·15731 + 789221) + 1376312589`, all modulo 2³², then
`r = 1 − (n & 0x7fffffff) / 2³⁰`. `u = (r + 1)/2`. The rest of the plug-in uses the same counter, so
the birth sequence of a particular console session cannot be reproduced. Its statistics can.

## Update

`SPU 0x6ed0`, for each live slot in order:

```text
acc  = brownian · k  +  wind  +  (0, gravity, 0)  −  friction · vel
vel += dt · acc
pos += dt · vel                   uses the new velocity
age += rate                       not multiplied by dt
x    = 2π · age
axis = (sin 0.37x, cos 0.17x, cos 0.31x)
q    = normalise( q + 0.5 · (spin time scale / 60) · (axis, 0) ⊗ q )
```

* `wind = normalise(wind dir) · (wind scale + 10 · wind scale 10)`, or zero if the direction is
  shorter than 0.0001.
* Friction is a drag force. The velocity loses `dt · friction` of itself per frame, which is far
  weaker than `1 − friction`.
* The SPU rounds single precision toward zero. That only matters for exact comparison: with normal
  rounding the ages drift by 1e-5 in 300 frames and a death can fall one frame later, after which
  the slots no longer correspond.
* `k` has three components in [−1, 1).

**The `k` sequence restarts from the same seeds every frame** (`SPU 0x4978`, `0x30e8`). Each axis has
its own generator, `seed = seed · 16807 mod 2³²`, with seeds `0x98756161`, `0x21324889`, `0x82181158`.
The value is the float with bits `(seed >> 9) | 0x40000000`, minus 3. One step is taken per live
particle. A particle therefore receives **the same kick again until the number of live
particles before it changes**. This is visible. See [the measurements](#steady-state).

### Death

A particle dies when `age ≥ 0.99999` or its position is outside (−10, −10, −12) to (10, 10, 7). Its
slot goes to the end of the free list and it writes no vertex. A birth outside the box dies in the
same frame. The box shrinks to nothing for one frame when the plug-in wants to clear the screen.

### Opacity

```text
fade = 50 · min(age, 0.02) · (1 − max(age − 0.94, 0) / 0.06)
```

That is a rise over the first 2 % of life and a fall over the last 6 %.

### Vertex record

| Offset | Type | Content | Shader input |
| --- | --- | --- | --- |
| 0 | float4 | position, fade | attribute 0 |
| 16 | half4 | quaternion, rounded toward zero | attribute 11 |
| 24 | half4 | zero, not read by either shader | attribute 10 |

Attribute 8 is the quad corner, (0,0), (1,0), (1,1), (0,1). One record serves four corners. Records
are packed, with the survivors in slot order.

## SPU job

The task argument holds two addresses, a control block and a 640-byte descriptor. The job record
starts at descriptor + 0x80, with the job count at + 0x1d0. `0x60a04` fills it every frame. `PS` is the
particle system object.

| Offset | Content | Source |
| --- | --- | --- |
| 0x00 | output particle array | PS+0xa4 |
| 0x04 | input particle array | PS+0xa0 |
| 0x08 | array capacity | 2048 |
| 0x0c | output vertex buffer, two in turn | PS+0x1700 |
| 0x10 | particle count, equal to the capacity | PS+0x54 |
| 0x14 | free-list header: array, count, capacity | PS+0x1310 |
| 0x18 | debug flag | |
| 0x1c | result: word 0 vertex count, word 2 live count | PS+0x1880 |
| 0x20 | settings block, 2304 bytes | PS+0xa00 |
| 0x24, 0x28 | label address and value, signals completion | |
| 0x2c, 0x30 | graphics command buffer and size, 1024 bytes | |

Settings block, filled by `0x31494` every frame:

| Offset | Content |
| --- | --- |
| 0x000 | (0, `gravity`, 0) |
| 0x010 | `friction`, three times |
| 0x080 | touch wind field, 32 × 16 cells of signed bytes |
| 0x700, 0x740 | matrices for the touch field |
| 0x800, 0x810 | life box |
| 0x830–0x880 | rotation from the controller |
| 0x890 | wind acceleration |
| 0x8a0, 0x8a4, 0x8ac | field scale, `brownian scale`, `spin time scale` |
| 0x8b0 | `delta time` three times, 1 |

**Controller input** adds to the brownian scale, wind, rotation and field using `PARTICLES_UI.mnu`
(`0x2c3e0`, `0x2c588`, `0x2c758`, `0x2d02c`). Without input all of those terms are zero, so a wallpaper
can leave them out.

## Drawing

`0x60660` draws all quads with `particles_quads`, then all of them again with `particles_second`. Both
passes use the same uniforms.

State: blend ONE, ONE with ADD. Alpha test GREATER 0. Culling, stencil, depth test and depth writes
are off. Order within a pass does not matter, because the blending is a sum. Nothing is drawn if
Color or Gamma is zero.

| Uniform | Value |
| --- | --- |
| ModelviewProjection, Modelview | current camera matrices |
| ParticleSize | `size middle`, `size near`, `size far` |
| Darkness | `near darkness`, `far darkness` |
| LightPack, column 0 | camera position, 1 |
| LightPack, column 1 | `spot pos` xyz, `specular power` |
| LightPack, column 2 | `spot attn` xyz, 0 |
| LightPack, column 3 | `lambert coeff`, `specular coeff`, `exposure`, `color_control` |
| Transparency | `fresnel`, `global alpha` |
| Focus | `near focus`, `near focus` + `near focus_dist`, `far focus`, `far focus` + `far focus_dist` |
| FocusCurves | `near focus_pow`, `far focus_pow`, camera field of view in radians, 0 |
| NearControl | `size align`, `near fuzziness`, `near align` |
| LifeBoundsMin, LifeBoundsMax | the life box |
| Glare | `glare`, `glare scale`, `glare p1`, `glare p2` |
| FrontFacingQuaternion | rotation of the camera matrix |
| Color | grey level set by the system, starts at 1 (`0x1afdc`) |
| Gamma | visibility set by the system, starts at 1 (`0x1b128`) |
| IridescentExp | `iridescent exp` |
| IridescentTex | `particles/proc_iridescent.tga`, mirrored repeat |

LightPack is a matrix. The plug-in stores it by columns, and the programs' registers `_LightPack[0]` to `[3]` are its
**rows**. With rows and columns swapped, every sparkle is black.

The shaders never read Camera or Motion. `particles_quads` does not read Glare, and
`particles_second` does not read NearControl.

### Adjustments before use

`PARTICLES_SPE.mnu` holds **differences**, not settings. `0x31f44` adds them with two weights.

| Weight | Driven by | Settings changed | Limits |
| --- | --- | --- | --- |
| h | Output height: 0 from 1080 lines, 0.5 from 720, 1 below | `size middle`, `global alpha` | 0–90, 0–1 |
| e | A system event, moving over 2 s. 0 when idle. | `delta time`, `glare`, `specular power` | 1/300–1/12, 0–1, 0–100 |

At 1080 lines or more the values of `PARTICLES.mnu` apply unchanged. Use h = 0 for a modern display.

## Steady state

Measured with the model and the base settings on a synthetic moving sheet, frames 720 to 1200.
"Kick repeat" is the mean cosine between the velocity changes of successive frames. It is 1 for a
constant push and 0 for independent kicks.

| Case | Alive | Median speed | 90th percentile | Kick repeat |
| --- | ---: | ---: | ---: | ---: |
| As on the console | 2033 | 0.242 | 0.422 | 0.28 |
| Independent kicks every frame | 2033 | 0.193 | 0.280 | 0.00 |
| No kicks | 2033 | 0.192 | 0.276 | |
| Double births, same pool | 2037 | 0.266 | 0.501 | 0.32 |
| Double pool, same births | 2934 | 0.201 | 0.304 | 0.15 |
| Double births and pool | 4066 | 0.244 | 0.421 | 0.21 |
| Half births and pool | 1017 | 0.249 | 0.454 | 0.42 |
| Quarter births and pool | 510 | 0.291 | 0.591 | 0.58 |

**The pool is full in normal operation.** With several births per frame and lives of several hundred
frames about 2,900 would be alive at once, as the double pool shows. The pool stops it near 2,040,
and new births can then only replace deaths.

**Keep the seed restart.** Independent kicks nearly cancel out and change almost nothing. The
restarted sequence pushes a particle the same way for many frames, which is what makes some
sparkles fast. The effect is strongest in the low slots, where fewer births and deaths happen
earlier in the sequence: the 90th percentile is 0.55 in the first 512 slots and 0.37 in the last 512.

## Particle count multiplier

For a multiplier `m`:

1. Simulate `ceil(m)` **whole pools** of 2048. Each has its own free list, batch emitter, streak
   emitter and random counter, and each restarts the kick sequence. All use the same wave mesh.
2. Draw every pool completely except the last. Of the last, draw only the share `m − (pools − 1)`.
   Choose the slots evenly over the array, for example where `frac(slot · 0.618034) < share`.

Every sparkle then behaves exactly as on the console, and only the number changes. Drawing 25, 50 or 75 %
of a pool this way kept the median speed within 3 % and the 90th percentile within 2 % of the full pool.

* **Do not shrink the pool** to get fewer sparkles. Kicks then repeat for longer and the survivors
  move faster, as the table shows. Drawing the first N slots has the same fault.
* For `m ≥ 1`, one pool of `2048·m` with batches of `m · emit per frame` and `m` streak emitters is
  also good. At `m = 2` it kept both speed figures within 1 %.
* **Births and pool must change together.** More births alone only replace each other. A larger pool
  alone stops at about 1.4 times the count.
* Do not raise `emit prob` instead of the batch size. It cannot pass 1, and it changes how births
  cluster in time.
* Leave ageing, velocity, size, `brownian scale`, `delta time` and `glare` alone. They set what one
  sparkle looks like.
* The blending is a sum, so total sparkle light grows with `m`. To hold it constant, divide Color by
  `m`, which makes each sparkle dimmer.
* A pool takes about 300 frames to fill. Run that many steps before the first picture if it must
  start full.

A wave speed control also changes launch speeds, by its square root, because launches come from the
movement of the mesh.

## Evidence

[verify.py](../../tools/re/particles/verify.py) runs the firmware's own code in small interpreters and
compares it with the model. It needs your own firmware files.

| Check | Result |
| --- | --- |
| `update`: SPU program, 512 slots, no births | After 1, 10 and 300 frames: same live slots and same free-list order. Ages identical. Largest position error 1.2e-7, 2.4e-7, 3.6e-7. Velocity 3.0e-8, 3.0e-8, 8.9e-8. |
| `chain`: plug-in emission feeding the SPU program, 128 × 128 grid | 600 frames from empty, 4,821 births of which 1,168 found no free slot. At frames 2, 10, 60, 150, 300, 450 and 600: same live slots, same free-list order, same number of random draws, ages identical. Largest error at frame 600: position 9.5e-7, velocity 1.8e-7, quaternion 4.3e-6, fade 1.4e-7. |
| `fill`: settings block | Idle input gives zero wind, field and rotation, and the unchanged brownian scale. Height and event weights give the values above. |
| `grid`: clip position to world position | 200 vertices, largest error 3.8e-5, using the library's own matrix inverse. |
| `rand`: birth generator | 3,000 draws of the library routine, all identical. |
| `draw`: uniforms and state | Every setting set to a different number, then read back from the uniform calls. |

The remaining differences are rounding. The interpreters treat the vector estimate instructions as
exact, so a console may differ in the last bits.

**Read from the code but not executed here**: the resolution thresholds (`0x1acb4`), the
event handler (`0x15330`), and the system setters for Color and Gamma.

**Still inferred**

* The state switched off next to culling and stencil (`0x8036`) is the depth test. The
  code skips it when there is no depth buffer. One more switch, `0x8059`, is unidentified.
* Which system event drives weight `e`.
* Speeds on a real console. They depend on the real wave motion. The sheet used here is synthetic.
* No frame capture was compared. The notes of [ps3waves](https://github.com/aaslam12/ps3waves) report
  2,020 and 2,034 live particles in two captured frames, and 93 % of them at full opacity. That fits
  the full pool (1,995 to 2,044 here) and the fade, which leaves 92 % of a life at full opacity.
