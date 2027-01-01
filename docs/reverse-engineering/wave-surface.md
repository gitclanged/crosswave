# Wave surface on firmware 4.93

The SPU gets a **prepared displacement lattice**. The PPU multiplies each
readback sample by SCALE1 and adds OFFSET **before** padding the lattice.
The SPU adds the interpolated value to the **unclamped normalized cloth**
and multiplies the sum by SCALE2. This distinction matters most on x.

In real arithmetic, for an input column vector `p`, scale vectors `S1, S2`,
offset `O`, raw RGBA readback `R`, and the supplied clip matrix `M`,

```text
L     = (p - O) / S1
D     = pad(R * S1 + O)
cell  = (8,4,4) * clamp(L.xyz, 0, 0.9989999532699585)
q     = (L + cubic3(D, cell)) * S2
net   = M q
mesh  = bicubic(net)
```

The equations are componentwise except for the matrix product and spline
reductions. Keep all four lanes until the normal calculation. For exact
operation order see [the scalar reference](../../tools/re/spu/surface_ref.py).
The formulas below distinguish what ran in the interpreter from what was
traced statically. All addresses are hexadecimal. SPU addresses are local
store addresses in `spline.elf`. PPU addresses are segment-zero offsets in
the decrypted `custom_render_plugin.prx` (file offset = address + 0xf0).
All buffers use big-endian words. A float4 is 16 bytes.

## Dispatch and memory

**PPU disassembly.** Let `C` be the controller, `W = *(C+0x320)` the wave,
`F = *W` the lattice object, and `T = *(C+0x334)` the task wrapper.
`0x54c7c` selects the spline task. `0x53e28` and `0x53cd0` initialize the
task, with two event objects and a 16-byte task argument at `0x53d7c–0x53dec`.
The four u32 words are `T+0x180, T+0x200, 0, 0`. They arrive in SPU r3.
The second register r4 is saved by startup but the initializer overwrites
its forwarded value. The task reads two blocks.

| EA | Size | Content |
| --- | ---: | --- |
| r3 word 0 | 128 | +0 context buffer pointer (zero if absent), +4 completion event EA T+0x100, +8 request event EA T+0x80. Remaining bytes unused by the wave path. PPU stores at 0x53d40–0x53d4c. |
| r3 word 1 | 256 | +0 C+0x380 (unused by the kernel), +4 u32 job count, +8 through +15 unused, then up to three 80-byte records. PPU header at 0x53618–0x5361c, append at 0x4fbd0–0x4fc28. |

`0x53778` sets one selector to 1 and count to 1, updates the wave, then
calls `0x535bc`. It sets request bit 0x10 at `0x53590`, waits for completion
bit 8 in `0x534a4` and flips the buffer selector at `0x53520–0x5353c`.
The following offsets are **relative to each record**, not the header.

| Offset | Type | Source and purpose | PPU site |
| --- | --- | --- | --- |
| 0x00 | u32 EA | Destination vertex buffer. The other of the two 12-byte handles at W+0x194 and W+0x1a0, selected using W+0x190. | 0x53638–0x5367c, 0x50090 |
| 0x04 | u32 EA | W+0x44 points to 361 interpolated cloth float4s. | 0x53630, 0x536a0 |
| 0x08 | u32 | Selector from the caller's list. 0, 1 and 2 all invoke the same kernel. Other values skip that record. | 0x53628, 0x536ac, 0x53798–0x537bc |
| 0x0c | u32 EA | Matrix at W+0x230 returned by 0x50cd0. | 0x53634, 0x5369c |
| 0x10 | u32 EA | F+0x54 points to the expanded lattice. | 0x536bc–0x536c0 |
| 0x14–0x1f | 12 bytes | Alignment gap, no field read. | 0x536c0–0x536d4 |
| 0x20 | float4 | F+0x60, FFD SCALE1 xyz, w = 1 | 0x2a014–0x2a048, 0x5368c, 0x536d4 |
| 0x30 | float4 | F+0x70, FFD SCALE2 xyz, w = 1 | 0x2a05c–0x2a090, 0x536a4, 0x536cc |
| 0x40 | float4 | F+0x80, FFD OFFSET xyz, w = 1 | 0x2a0a4–0x2a0d8, 0x536b4, 0x536c4 |

**SPU execution.** Entry 0x3070 runs constructors, then 0x5ec8 enters
the task loop. Initialization at 0x3718 reads both blocks. The loop at
0x5f04 waits for request 0x10 or exit 0x20, refreshes the second block,
and dispatches at 0x5f2c–0x5f90. The kernel at 0x53e0 gets 0x1690 bytes
to LS 0x9c00, 0x40 to 0xb300 and 0x2200 to 0xb380. The three parameter
vectors go to 0xd590, 0xd5a0, 0xd5b0. With one work event and one job,
the emulator logged six GETs and 2,048 individual 256-byte writes from
PUT lists, covering each byte of the 0x80000-byte vertex buffer once.
The original runtime wrappers for wait, clear and signal are intercepted,
and the policy callback through LS 0x2fb8, table offset 0xc4, ends the run.

## Inputs and lattice expansion

**Cloth and matrix, PPU disassembly.** Mode 1 at 0x4e7bc builds the 19×19
cloth from the xyz triples at 0x97c18 with w = 1. The adjacent point in
memory is along the strand, in this seed from free end toward the anchor.
A step of 19 points goes across strands. Use the final interpolated buffer,
not just a physics state. The loop at 0x4f8a0–0x4fa5c mixes W+0xa4 and
W+0xd4 buffers using 1−phase and phase (W+0x2cc), then scales y and z by
a factor depending on x. This happens before lattice evaluation. The
0x4c4e4 update supplies ten times W+0x2c0 to 0x4a220.

The PPU builds W+0x1f0 at 0x29e00–0x29ff0 with the normalized axis,
ANG ROT in degrees, and POS translation. Its fixed xyz basis is identity.
0x50cd0 obtains two current graphics matrices (stack offsets 0x30 and
0x18), multiplies them at 0x50d50, then postmultiplies the world matrix
at 0x50d74. The intended interpretation is projection × view × world.
0x3f290 transforms the right operand's four columns. The SPU uses the
four contiguous float4s as columns directly. The test camera is synthetic.

**Readback and expansion, independently executed PPU loops.** The PPU
sets dimensions 8, 4, 4 at 0x4a1e8–0x4a1fc. The input coordinate texture
loop at 0x494b4–0x4956c supplies `(x/8, y/4, z/4, 0)` in x-fastest
order. The readback is a single row of 128 float4s (viewport at 0x4a360,
readback call at 0x4a850). No half-texel correction belongs in this step.

* At 0x4a854–0x4a8c0 the PPU performs one vector multiply-add per point.
  `P[x + 8*(y + 4*z)] = fma(R[x + 8*(y + 4*z)], S1, O)` goes to the
  buffer pointed to by F+0x24, rounded to binary32.
* At 0x47b1c–0x47c08 it expands this to a separate 11×7×7 array.
  For coordinates starting at zero, set `e(i,n) = clamp(i−1,0,n−1)`.
  Then `D[x+11*(y+7*z)] = P[e(x,8)+8*(e(y,4)+4*e(z,4))]`.
  This duplicates one low and two high control layers on each axis.
* The block contains 539 float4s (0x21b0 bytes), then count 539
  (store at 0x49424) and 76 bytes of padding. DMA copies all 0x2200
  bytes. The evaluator uses fixed strides of 16, 176 and 1,232 bytes.
  It does not look up the count. A raw zero alpha gives prepared w = 1.

## SPU control-point deformation

The SPU transforms 361 points in place at 0x5498–0x54b4, then applies
the matrix to all of them in a second pass at 0x54bc–0x54dc. Each
multiply and add below truncates separately unless explicitly fused.
The single-precision model uses exponent 255 as finite, flushes exponent
zero and saturates overflow. The [SPU ISA, sections 3–11](https://arcb.csc.ncsu.edu/~mueller/cluster/ps3/SDK3.0/docs/arch/SPU_ISA_v1.2_27Jan2007_pub.pdf)
defines the formats and operations.

1. 0x3c68–0x3cbc computes `p−O` then calls 0x3440. The divisor goes
   through FREST followed by FI. Multiply by that estimate, with **no
   Newton step**. Keep this four-lane value L for the final addition.
2. 0x3cc0–0x3d50 clamps a copy to [0, 0x3f7fbe76 as float], scales
   xyz by (8,4,4), floors each component to get i,j,k and subtracts
   those integers to obtain fractions. Thus i lies in 0…7 and j,k in
   0…3. The first tap is at i,j,k in the **padded** array.
3. The cubic basis in ordinary arithmetic is

   ```text
   B(t) = ((1−t)^3, 4−6t²+3t³, 1+3t+3t²−3t³, t³) / 6
   ```

   For the actual weights, 0x6018–0x604c scales the cubic coefficients
   by the truncated sixth 0x3e2aaaaa. Compute t² then t²·t. Multiply
   coefficient columns by t³, t², t, 1 in that order, summing left to
   right (0x3bf0). The resulting three vectors are Bx, By, Bz.
4. 0x3db8–0x4438 forms xy product weights and evaluates the 64-tap
   volume. Use the following order to reproduce cancellation and rounding.

   ```text
   delta = float4(0)
   for a in (3,0,1,2):
       for b in (3,0,1,2):
           zsum = sum_left(D[i+a + 11*(j+b + 7*(k+c))] * Bz[c] for c in 0..3)
           delta += zsum * (Bx[a] * By[b])
   ```

   The four-term sum uses separate multiplies and additions. All four
   output lanes use the same weights, including w.
5. 0x4460 and 0x446c compute `q = (L+delta)*S2`. At 0x54c8, matrix
   multiplication also uses left-to-right sums of separate products,
   `M[0]*q.x + M[1]*q.y + M[2]*q.z + M[3]*q.w`. Do not replace w by 1
   or perform a perspective divide.

### Why fitted switches appeared to help

[ps3waves](https://github.com/aaslam12/ps3waves) has three switches for this
step, with values that were fitted to captured frames.

* **bend-x.** Only the displacement receives the extra S1 factor. The
  x component includes L.x at full strength. In the presets S1.x is
  several times larger than 1, so scaling the whole sum by S1 greatly
  exaggerates this term. Dropping L.x entirely compensates too far.
* **lat-shift.** There is no shift instruction. In a region with a rising
  x profile d(u), a small shift of the displacement can imitate the missing
  linear term locally, with `shift ≈ L.x / (S1.x * d′(L.x))`. Its value
  varies along the strand, and the repeated boundary controls flatten the
  response. This is an explanation of the fit, not a firmware constant.
* **add-off.** The PPU adds O to the scaled readback before interpolation.
  The SPU subtracts O from p before normalization. In real arithmetic
  the net result is `(L + S1*cubic3(pad(R),cell) + O) * S2` because
  spline weights sum to one. Adding O after S2 gives a different result.
  Preserve the earlier multiply-add when matching floating-point output.

For a numerical check, the mode-1 fixture uses the menu S1.x and S2.x,
a raw x profile `0.2u + 1.3u² − 0.15`, and the 361 initializer positions.
Compared with emulated pre-matrix x, scaling both terms gives RMS 7.2
in object units. Dropping L.x gives 1.5. Dropping it and shifting the
sample by 0.048 gives 0.9. The full reference has zero RMS. These
numbers describe this fixture, not a fit to captured frames.

## Surface, normals and vertex order

The SPU visits 256 patches (counter at 0xe640), each covering 8×8
vertices. For output row `r`, column `c`, let **u be across** the cloth
(the slow row coordinate), **v along** it (the fast column coordinate).
Index the output by `128*r + c`. The 4×4 control neighborhood starts at
`19*floor(r/8)+floor(c/8)` and uses row stride 19. All 19 controls on
each axis are available with no extra padding or wrap. The first sample
blends controls 0…3. The final sample uses 15…18.

* At 0x4830–0x48b0 and 0x49b8–0x4a58 the two basis lookups use
  `tu = 16*(r%8)/127`, `tv = 16*(c%8)/127`. Only eight entries per
  direction are used from the 128-entry position and derivative arrays
  initialized at LS 0xd600 and 0xde00. Each patch begins again at zero.
  Its last sample is **112/127**. Sampling a continuous 0…16 interval
  across all 128 vertices would give different results.
* Generate B above and
  `B′(t) = (−(1−t)²/2, −2t+1.5t², 0.5+t−1.5t², t²/2)`.
  Round each coefficient to six decimal places, then truncate to single
  precision. All 64 scalar values used by the task match this rule.
* 0x48c8–0x4944 reduces along v first, then 0x4a60–0x4b1c reduces
  across u. For **both** directions, multiply tap 1 by weight 1, then
  accumulate taps 0, 2, 3 with fused multiply-adds. Use B on both axes
  for clip position, substituting B′ on just the differentiating axis
  for the two tangents. Compute derivatives of the transformed xyz
  coordinates, without dividing by w.
* 0x4b30–0x4b88 forms `N = dP/du × dP/dv` in **segment units**. Each
  component uses a rounded second product and a fused first-product
  subtraction. No normalization or extra scale. Relative to derivatives
  taken on a full unit square the cross product is smaller by 16².
  The fourth normal lane is explicitly zero.
* The list DMA issued at 0x5824 writes eight runs of eight consecutive
  vertices per patch, separated by 4096 bytes between rows. There are
  no UV or index writes from this task.

| Vertex input | Storage | Cg input in lines1.vpo |
| --- | --- | --- |
| Clip position | float4 at +0, stride 32 | oldpos, POSITION0 |
| Normal | float4 at +16, stride 32 | oldnrm, TEXCOORD1 |
| crd | separate float2, stride 8 | oldcrd, TEXCOORD0 |

The PPU initializes the dimensions to 128×128 at 0x570b8–0x570c8 and
stores them at 0x4ed18. It creates the UV stream at W+0x1ac and two
dynamic vertex buffers at W+0x194 and W+0x1a0. Binding and drawing are
at 0x4cbfc–0x4cc80. The inputs above are the SPU bytes, PPU stream and
vertex program declarations. RSX state was not captured for this check.

## PPU-only streams

0x4d1f4–0x4d2ec computes binary32 `u = r/127`, `v = c/127` independently
of the patch fractions. Use binary32 after each operation, including
both subtractions. The second coordinate is an edge fade.

```text
ramp(x) = min(1, 10 * (0.5 − abs(0.5 − x)))
crd     = (u, ramp(u)*ramp(v))
```

The full-resolution strip generation at 0x4d450–0x4d5a4 uses u32
indices. For each start column 0,16,…,112, visit row pairs (r,r+1)
for r = 0…126. Emit alternating top and bottom indices for columns
start through min(start+16,127) inclusive, then 0xffffffff. There are
seven 17-column bands and one 16-column band, hence
`127*(7*35+33) = 35,306` entries including 1,016 restarts. There is
also a reduced grid at 0x4d5a8–0x4d680 using every eighth vertex, 15
row pairs and 16 columns per pair (495 entries). Only the full stream
was compared by execution.

## Validation and limits

See [the emulator README](../../tools/re/spu/README.md). Run the following
from `tools/re/spu` with a local research directory containing the two
ELFs under `lines/spurs`, the menu, and the decrypted PRX.

```text
python -I test_spu.py "<research>" -v
python -I verify.py "<research>" --vectors "<private-output-directory>"
```

The test harness executes the ELF from entry to the stubbed SPURS exit.
It checks the intermediate FFD and projected nets and compares vertex
bytes. A separate small PowerPC interpreter runs the readback and padding
loops, UV loop (intercepting the append helper), and full strip loop from
the PRX. The PPU static streams took 1,177,600 interpreted instructions,
and each expansion took 20,176. All 35,306 index words agreed.

Each spline case executed 3,850,154 SPU instructions, selector 1.
The random seed is 493. One case uses independent controls and the
other starts with random RGBA samples. Mode 1 uses the actual initial
cloth and LINE1 menu, a representative projection and a synthetic smooth
RGBA profile. All three output buffers matched byte for byte. Relative
error here uses the absolute difference divided by the larger of the
absolute emulated value and 1e−30.

| Comparison | Scalars per case | Max absolute | Max relative |
| --- | ---: | ---: | ---: |
| PPU expanded lattice, padded random and mode 1 | 2,156 | 0 | 0 |
| SPU FFD net, all three cases | 1,444 | 0 | 0 |
| SPU projected net, all three cases | 1,444 | 0 | 0 |
| SPU position, all three cases | 65,536 | 0 | 0 |
| SPU normal including padding, all three cases | 65,536 | 0 | 0 |
| PPU crd, shared by all cases | 32,768 | 0 | 0 |

The particle smoke test supplies a synthetic 512-slot batch. It exits
after 1,432,905 instructions and 33 DMA transfers with completion word
0x1234. All 5,586 spline and 7,798 particle instruction words in the
code sections decoded and passed a single-step dispatcher check.
This tests opcode coverage, not every branch with live inputs.

**Unverified.** The SPU estimate ROM is not specified by the ISA. The
interpreter constructs base and step coefficients from shifted secants
and implements FI using the 19-bit fraction. The Python model independently
implements that approximation. Equality to this execution does not prove
bit equality to Cell or RPCS3. Timing, contention, list stalls, interrupts,
and OS services are outside this synchronous model. The complete physics
update, live camera, shader execution, runtime RSX bindings and capture
agreement were not tested here. The PPU fields outside the independently
executed loops are disassembly evidence. No live particle behavior or
particle render accuracy is claimed.
