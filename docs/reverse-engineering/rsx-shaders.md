# RSX shader programs in lines.qrc

`crosswave-rsx` reads the user's revision 6 Cg binaries at installation time.
Its normal dependency tree contains only the crate itself. Keep the inputs, the
dump output and all translated programs outside version control.

## Using the crate

Parse one exact file with `CgProgram::parse(bytes)`. The program owns its data.
Accessors expose the kind, control fields, parameters, native words, uniform
bindings, colour mask and samplers. Pass it to `translate(&program, target, &opts)`
with `Target::Hlsl` or `Target::GlslEs300`. The returned source contains
declarations and a callable function. Supply a unique, non-reserved identifier
in `Options::name`. The default is `rsx_main`.

* For a function named `wave`, the fragment signature is `wave_out wave(wave_in v)`.
  Fill vector fields `wpos`, `col0`, `col1`, `fogc`, `tex0` through `tex9`,
  `reserved14` and `facing` in that order. The last two can be zero for this
  corpus. Use `colour_mask` to select the returned `col0` through `col3`.
  The wrapper can export `depth` if the control block requests it.
* The vertex signature is `wave_out wave(float4 v[16])` or its `vec4`
  equivalent. Inputs are indexed by the hardware attribute number. The raw
  output slots are `hpos`, `col0`, `col1`, `bcol0`, `bcol1`, `fog`, `psz`,
  then `tex0` through `tex8`. Slot 6 also supplies `tex9`. The caller chooses
  front/back colours, clip conversion, interpolation and point-size policy.
  The function leaves clip position unchanged.
* Allocate one vector per `Uniform` in `wave_u`, using the returned zero-based
  index. Copy the first `components` lanes starting at x. Initialise any
  padding, and apply defaults in the host if needed. Matrix rows have separate
  bindings such as `_LightPack[2]`. Matrix parents and unused declarations
  remain in `parameters()`. HLSL uses the selected constant-buffer slot
  (0 through 13). No constant buffer is emitted for an empty binding list.
* Bind the texture and sampler at the reported unit. In HLSL, unit 2 means
  `wave_t2` at t2 and `wave_s2` at s2. In GLSL, set `wave_t2` to that unit.
  Provide `#version 300 es` and highp defaults for float and int before the
  GLSL source. A 1D texture uses a single-row 2D texture in WebGL2 with the
  vertical coordinate fixed at 0.5. RECT coordinates and gradients are divided
  by the level-zero dimensions. Bind RECT textures with the intended address
  and filter modes.
* `interp::run` takes the program, the same options, sixteen input vectors,
  the uniform slice and a mutable sampling callback. The callback receives
  projected coordinates, the unit and an implicit, biased, explicit-level or
  gradient lookup. RECT coordinates here are still in texels. The output
  includes raw registers, a kill flag and optional depth.

For inspection, run `cargo run -j 4 -p crosswave-rsx --example rsxdump -- FILE glsl`
or replace `glsl` with `hlsl`. Append `fast` to inspect the renderer variant,
or `exact` for the default. Metadata goes to stderr and generated text to stdout.

### Precision and output selection

`Options::default()` uses `Precision::Exact` so existing shader wrappers keep
their fields, samplers and binary16 storage behaviour. `interp::run` always
evaluates the original instructions with exact storage and all outputs. It
honours the division policy and branch bits in either mode.

For a pass that needs just clip position and two texture coordinates, use

```rust
let opts = Options {
    precision: Precision::Fast,
    outputs: Some(outputs::HPOS | outputs::tex(0) | outputs::tex(1)),
    ..Options::default()
};
let t = translate(&program, Target::Hlsl, &opts)?;
```

For a fragment pass use `outputs::colour(i)` for i = 0 through 3, optionally
combined with `outputs::DEPTH`. A nonempty mask selects the returned fields in
either mode. A requested unwritten field reads as zero. With no explicit mask,
Fast returns the VP fields written by the program (including both names for
slot 6) or the declared fragment exports. `Translated::outputs` gives the actual
field mask. `Translated::colour_mask` is restricted to selected live colours.
Include HPOS explicitly if the vertex wrapper consumes it. Empty masks and
bits outside the stage's field range are errors.

The emitter removes unused producers, lanes and texture bindings. The uniform
indices and array length stay stable across filters. HLSL declares a cbuffer
at the chosen slot and GLSL declares `uniform vec4 NAME_u[N]`. Skip uniforms
that the GLSL linker reports inactive. Read sampler bindings from the
translation when using a filter.

Fast keeps the live H and R values in separate float vectors. The backwards
pass tracks the two kinds of reads separately at each physical halfword.
Unconditional definitions end demand only on the written halves. Predicated
writes keep both possibilities alive. Both pipes see the pre-instruction
values. At joins the pass unions incoming demands and iterates to a fixed
point with a 256-pass limit. Only a store reaching an opposite-width read
needs to populate the other view. This includes exports and partial overlaps.
`Translated::reinterprets` reports those cases. None of the 58 private files
needed a crossing. Explicit pack/unpack opcodes retain their own semantics.

Fast normally drops binary16 rounding and its range clamp. It keeps fixed
limits, saturation and the zero-divisor policy. Two exceptions matter here.

* A second walk follows dependencies of live normalized texture lookups.
  Only the H lanes on those paths are rounded to the binary16 grid with
  float arithmetic and ties to even. This affects `lines1.fpo` and
  `bg_copy.fpo`. In a trial without that rounding a 4096-wide procedural
  lookup changed 8 random and 20 scene components in `lines1.fpo` out of
  256 compared components. The largest difference was 0.703125. With the
  correction all 256 matched. The float formula assumes finite inputs in
  half range. SM5's direct half conversion truncates on the tested path.
* With `Division::Zero`, Fast guards colours of programs losing a half store
  or half range limit, replacing non-finite components with zero before
  blending. This includes the line, controller and particle fragments. Pure
  float programs, raw H/R reinterpretation and `Division::Native` keep their
  exceptional values. The guard does not bound accumulation or protect
  against overflow in a narrower render target.

## Container observations

All offsets below are bytes from the start of the file unless stated otherwise.
The eight big-endian words in the 32-byte header have these meanings.

| Offset | Field |
|---|---|
| 0x00 | Profile 7003 for VP or 7004 for FP |
| 0x04 | Binary revision 6 |
| 0x08 | Complete file length |
| 0x0c | Parameter count |
| 0x10 | Parameter table offset |
| 0x14 | Stage control block offset |
| 0x18 | Microcode byte length |
| 0x1c | Microcode start |

Each parameter occupies 48 bytes. Its twelve words give the Cg type, resource,
variability, signed register, name offset, default offset, patch-list offset,
semantic offset, direction, signed parameter number, referenced flag and shared
flag. Optional offsets use zero for absence. Strings end at a NUL. Numeric
defaults in the observed files are big-endian float vectors. An embedded patch
list starts with a count followed by **microcode-relative byte offsets**.
A site must identify a whole inline constant, even when only x is used.
The offsets need not be sorted. For example, the two `_Thinness` sites in
`lines1.fpo` are at 0xb0 and 0x20. Both read the same uniform.

VP constants use resource 2178. The observed internal constants use variability
4103 and their own defaults. Ordinary matrix and vector bindings are compacted
without changing the original Cg register recorded on the parameter.
Texture resources start at 2048 and colour outputs at 2757.

The control block starts with a 16-byte slot count. FP includes constant slots
in that count. VP continues with instruction slot, register count, input mask,
output mask and clip mask. FP has the input mask at +4 and texture type bits at
+8. The three halfwords starting at +12 hold the active, 2D and centroid masks.
The bytes at +18 through +21 specify register count, half export, depth and kill.
The export flag is inverted for the public `export_32_bit` field. Depth and
kill flag interpretations have no positive example in this private set.

The parser limits files to 16 MiB, names to 1024 bytes, parameters and FP slots
to 4096 each, and VP slots to 512. Patch entries are bounded in aggregate by the
slot count. Invalid ranges, ambiguous patches, unsupported opcodes, missing
constants and malformed instruction boundaries return errors.

## Reading the instruction stream

Bit zero denotes the least significant bit of each decoded word. VP words are
big-endian. **Rotate each FP word by 16 after the big-endian load**, including
literal data. An FP source of type 2 consumes a single additional slot shared
by all such sources in that instruction. Only sites present in the Cg patch map
are uniforms. A literal with identical contents can have a different meaning.

FP word 0 holds END at bit 0, destination at 1–6, half selection at 7, condition
update at 8, xyzw mask at 9–12, interpolant at 13–16, texture unit at 17–20,
precision at 22–23, opcode at 24–29, destination suppression at 30 and
saturation at 31. Word 2 bit 31 extends the opcode for control flow.
FP source words use the low two bits for type, bits 2–7 for the register,
bit 8 for H, bits 9–16 for swizzle with x first in the low bits, and bit 17
for negation. Absolute value uses bit 29 on source zero and bit 18 otherwise.
Word 1 bits 18–20 select negative, zero and positive outcomes, with the
component permutation at 21–28. Compute the predicate before modifying any
condition bits. Suppressing the data destination still allows a masked condition
write.

Word 2 bits 28–30 select the output scale. Codes 1, 2 and 3 multiply by 2,
4 and 8. Codes 5, 6 and 7 divide by 2, 4 and 8. Code 0 preserves the value.
This matters for the displacement amplitudes in `ffd_shader1.fpo`. FP
precision limits and saturation are applied after scale. The fixed12 range is
modelled as −2 through 2 − 1/1024. Rounding of intermediate fixed arithmetic
has not been measured.

R and H share physical bits. H0.xy occupy the low and high halves of R0.x,
H0.zw occupy R0.y, and H1 occupies R0.zw. Partial stores must retain all
untouched bits. In Exact, unsigned storage avoids losing a low half when the combined
word would be a floating-point subnormal. H writes round to nearest with ties
to even. The HLSL helper implements this explicitly. The FP colour export
sequence is R0, R2, R3, R4 or H0, H4, H6, H8. A depth write uses R1.z.

VP word 1 holds vector and scalar opcodes at bits 22–26 and 27–31, a shared
input at 8–11 and a shared constant at 12–21. The three 17-bit operands span
words 1 through 3. VP masks and swizzles put x at the high end. ADD uses
sources 0 and 2. The scalar unit reads source 2. Both units read before either
writes. VP conditions, addresses and relative constants use the same snapshot.
Relative reads of an unbound constant return zero in this model.

Straight-line emission walks backward from exports and tracks liveness per
physical halfword. Control flow uses a bounded program counter, explicit
fallthrough edges and a 16-entry return stack. Empty return exits. The reference
machine reports fuel or stack exhaustion, while generated functions stop and
return the current outputs. The fuel limit is 65,536 steps.

## Behaviour and evidence

The private set had 47 FP and 11 VP files, 714 parameters and 221 patch
entries. The 1,903 FP slots contained 1,325 instructions and 578 constants.
Eight programs selected H export. Of the 485 VP instructions, 57 issued on
both units. The observed texture op was TEX. Branch and advanced sampling
cases require synthetic programs for coverage.

For `lines1.vpo`, a position of (3,4,0,1) yielded an eye direction of
(0.6,0.8,0) and preserved clip position in the independent interface test.
For `lines1.fpo`, a thinness of one gives both a zero numerator and a zero
denominator at the stripe lookup. The default `Division::Zero` supplies a
deterministic zero coordinate. `Division::Native` preserves ordinary DIV,
including NaN for 0/0 in the interpreter. DIVSQ uses the square root of the
absolute denominator and maps a zero numerator over a zero root to zero.
A texture lookup at a NaN coordinate is implementation dependent.

The [NVIDIA fragment program specification](https://registry.khronos.org/OpenGL/extensions/NV/NV_fragment_program.txt)
describes the packing conventions. The
[fragment program 2 extension](https://registry.khronos.org/OpenGL/extensions/NV/NV_fragment_program2.txt)
describes vector-by-scalar division and structured flow. The
[vertex program](https://registry.khronos.org/OpenGL/extensions/NV/NV_vertex_program.txt)
and [vertex program 2](https://registry.khronos.org/OpenGL/extensions/NV/NV_vertex_program2.txt)
specifications distinguish LOG and LG2. The
[RSX opcode reference](https://github.com/AlexAltea/nucleus/blob/master/docs/technical/ps3/gpu.md)
informs the opcode assignments. The
[published PS3 special-value observations](https://github.com/FirebirdTA01/PS3DK/blob/main/docs/tools/rsx-cg-compiler.md#special-values-on-the-hardware)
inform the model for negative logarithms, NaNs and division. These are
external references. No PS3 hardware comparison was performed here.

## Reproducing the checks

Set `CROSSWAVE_LINES_DIR` to the extracted directory. On Windows, set
`CROSSWAVE_WEBGL_BROWSER` to a Chromium executable and make Node available
for the optional WebGL2 check. Run
`cargo test -j 4 -p crosswave-rsx -- --nocapture --test-threads=1`.
Private cases print a skip message when the folder is unset. Synthetic tests
are independent of firmware. The WebGL test serves generated sources in memory
over loopback to a headless temporary profile, then compiles and links each pair.

### D3D11 instruction counts

Run `cargo test -p crosswave-rsx -j 4 --test warp o3_statistics -- --nocapture`
with the private directory set. On Windows ARM64, d3dcompiler_47 compiled
direct ps_5_0 and vs_5_0 wrappers using strict language checking and O3 in
both modes. The table shows **instructions / temporary registers** from
`D3DReflect` (`InstructionCount` and `TempRegisterCount`). The direct wrappers
have no test point selection or readback instructions. Both primary columns
use the same live stage interface. The counts describe DXBC, with no timing
or battery measurements on an integrated GPU.

| Program | Exact | Fast | Fast selected |
|---|---:|---:|---:|
| `glutils/ApplyGlare.fpo` | 6/2 | 6/2 | 6/2 |
| `glutils/DoubleGaussian.fpo` | 75/11 | 75/11 | 45/5 |
| `glutils/Gaussian.fpo` | 929/11 | 34/3 | 34/3 |
| `glutils/Gaussian.vpo` | 23/1 | 23/1 | 23/1 |
| `glutils/GlareSourcePre.fpo` | 21/4 | 21/4 | 21/4 |
| `glutils/ToneApplyDisplay.fpo` | 9/2 | 9/2 | 9/2 |
| `moyou/LinesController.fpo` | 160/5 | 26/3 | 26/3 |
| `moyou/LinesController.vpo` | 13/1 | 13/1 | 11/1 |
| `moyou/back_colours0.fpo` | 492/9 | 277/9 | 277/9 |
| `moyou/ffd_shader1.fpo` | 107/5 | 39/2 | 39/2 |
| `moyou/lines1.fpo` | 512/9 | 97/2 | 97/2 |
| `moyou/lines1.vpo` | 26/2 | 26/2 | 21/2 |
| `particles/particles_quads.fpo` | 203/5 | 85/3 | 85/3 |
| `particles/particles_quads.vpo` | 152/10 | 141/10 | 141/10 |
| `particles/particles_second.fpo` | 174/4 | 73/3 | 73/3 |
| `particles/particles_second.vpo` | 161/8 | 150/7 | 148/7 |

The selected column requests HPOS plus TEX0 and TEX1 for `lines1.vpo`,
HPOS plus TEX0, TEX2 and TEX3 for `LinesController.vpo`, and drops TEX2
from `particles_second.vpo`. It requests only colour 0 in `DoubleGaussian.fpo`.
These are example wrapper choices. Other rows keep the full live interface.

### Interpreter comparisons

Both modes ran on D3D11 WARP at feature level 11_0. The readback wrappers
were compiled at O3, with IEEE strictness additionally enabled for Exact.
The harness compares RGBA32F points for each declared colour or the 16
physical vertex slots against `interp::run`. Each file used 32 deterministic
random cases in [0.05, 0.95) and 32 scene-scale cases. Scene inputs include
3840×2160 pixel centres, positions and normals, projected coordinates,
camera matrices, particle bounds, blur offsets, stripe spacing in [16, 256)
and thinness alternating between one and [0.7, 0.98). These ranges are
procedural approximations. Textures use one mip, point filtering and clamp
addressing. Synthetic patterns use 4096×1 for the encode lookup, 16×4 for
stripes, 256×1 for the bicubic table, 64×32 for `_Tex` and mainly 4×4 elsewhere.

The per-component limit is `abs(gpu - ref) / max(1, abs(ref)) <= 2^-10`.
Binary16 has ten stored fraction bits, so adjacent normal values near one
differ by 2^-10. Below unit scale use that absolute tolerance to handle
cancellation near zero. Above one use a relative tolerance. This tests the
entire chain against one spacing at unit scale, with no allowance added per
instruction. This empirical criterion gives no worst-case bound.
Non-finite pairs must both be NaN or equal signed infinities.

Each mode passed 3,712 private and 2,112 synthetic cases, with zero tolerance
violations. The largest Fast scaled errors were 0.00079589 in random
`Gaussian.fpo` and 0.00075150 in scene `bg_copy.fpo`. The two synthetic
half-storage cases with an absolute error of 0.5 use pixel coordinates in
the thousands, where a binary16 step can reach two. The following special
values were compared separately in both modes.

* Eleven random `particles_second.vpo` invocations had matching NaN in
  TEX3.w. Arbitrary uniforms are outside the scene constraints. There were
  no non-finite private fragment outputs or non-finite private scene outputs.
* Synthetic `pow.fpo` raises the horizontal input to itself. All 128 scene
  components overflowed to positive infinity in both implementations.
  The random inputs exercise its finite range.

An additional Fast test drove all inputs and uniforms to each of zero, −1,
maximum float, NaN, and both infinities. All 36 draws across the line,
controller, controller variant and three particle fragments returned finite
colours. Separate tests exercise the division policy before a texture lookup,
check exact raw payloads across partial writes, and compare eight MRT colours
and 52 physical vertex slots in isolation. Edge WebGL2 linked 182 wrappers across
the two precision modes.

### Per-file maximum errors

The four range columns report absolute errors over finite pairs. The last
column is the maximum scaled Fast error across both ranges. A dash denotes
no finite pairs. These are numerical test results, with no firmware data.

| Program | Exact random | Exact scene | Fast random | Fast scene | Fast scaled |
|---|---:|---:|---:|---:|---:|
| `devgui/DebugGui.fpo` | 0 | 0 | 0 | 0 | 0 |
| `devgui/DebugGui.vpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/AccGlare.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/ApplyDisplay.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/ApplyGlare.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/BloomCone.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/BloomDecay.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/BlurAcc.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/BlurOutput.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/BlurOutputFG.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/ConeFilter.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/CookieCutter.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/CookieCutter.vpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/Copy.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/CopyMRT.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/CopyVarAlpha.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/DoubleGaussian.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/GaussBloomAndBlur.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/Gaussian.fpo` | 0 | 0 | 3.73363e-3 | 4.22776e-4 | 7.9589e-4 |
| `glutils/Gaussian.vpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/GlareSource.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/GlareSourceMRT.fpo` | 0 | 0 | 4.95255e-4 | 4.25518e-4 | 4.9525e-4 |
| `glutils/GlareSourceNoTone.fpo` | 0 | 0 | 1.83642e-4 | 2.13563e-4 | 2.1356e-4 |
| `glutils/GlareSourcePre.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/ScreenCopy.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/ToneApplyDisplay.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/ToneApplyDisplayMRT.fpo` | 0 | 0 | 6.4975e-4 | 5.30899e-4 | 6.4975e-4 |
| `glutils/ToneMap.fpo` | 0 | 0 | 5.28872e-4 | 7.16865e-4 | 7.1687e-4 |
| `glutils/ToneMerge.fpo` | 0 | 0 | 0 | 0 | 0 |
| `glutils/ToneSplit.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/LinesController.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/LinesController.vpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/LinesControllerQuin.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/LinesEdge.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/back_colours0.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/back_colours1.fpo` | 5.96046e-8 | 1.19209e-7 | 5.96046e-8 | 1.19209e-7 | 1.1921e-7 |
| `moyou/back_colours2.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/back_colours_cpy.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/background.fpo` | 0 | 0 | 2.9856e-4 | 2.77698e-4 | 2.9856e-4 |
| `moyou/background.vpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/bg_copy.fpo` | 0 | 0 | 7.51495e-4 | 7.51495e-4 | 7.515e-4 |
| `moyou/ffd_alpha_blend.fpo` | 0 | 0 | 2.13742e-4 | 0 | 2.1374e-4 |
| `moyou/ffd_shader0.fpo` | 1.2207e-4 | 3.05176e-5 | 4.42266e-4 | 4.42266e-4 | 3.9831e-4 |
| `moyou/ffd_shader1.fpo` | 9.53674e-7 | 6.10352e-5 | 4.83394e-4 | 4.24266e-4 | 3.8915e-4 |
| `moyou/ffd_shader2.fpo` | 0 | 7.62939e-6 | 4.59194e-4 | 4.59194e-4 | 4.4612e-4 |
| `moyou/ffd_shader3.fpo` | 6.10352e-5 | 0 | 2.31981e-4 | 1.2207e-4 | 2.3198e-4 |
| `moyou/lines0.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/lines0.vpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/lines1.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/lines1.vpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/lines2.fpo` | 0 | 0 | 0 | 0 | 0 |
| `moyou/lines2.vpo` | 2.38419e-7 | 2.98023e-8 | 2.38419e-7 | 2.98023e-8 | 1.518e-7 |
| `particles/particles_quads.fpo` | 2.23517e-8 | 5.96046e-8 | 9.72822e-5 | 3.29316e-4 | 3.2932e-4 |
| `particles/particles_quads.vpo` | 5.96046e-8 | 8.9407e-8 | 1.19209e-7 | 1.43051e-6 | 1.4305e-6 |
| `particles/particles_quads_debug.fpo` | 1.49012e-8 | 0 | 1.25907e-4 | 5.09679e-4 | 5.0968e-4 |
| `particles/particles_quads_debug.vpo` | 1.49012e-7 | 5.96046e-8 | 1.19209e-7 | 1.43051e-6 | 1.4305e-6 |
| `particles/particles_second.fpo` | 2.98023e-8 | 5.96046e-8 | 9.0152e-7 | 2.85357e-6 | 2.8536e-6 |
| `particles/particles_second.vpo` | 5.96046e-8 | 5.96046e-8 | 1.19209e-7 | 1.43051e-6 | 1.4305e-6 |

### Synthetic maximum errors

| Program | Exact random | Exact scene | Fast random | Fast scene | Fast scaled |
|---|---:|---:|---:|---:|---:|
| `masked.fpo` | 0 | 0 | 0 | 0 | 0 |
| `alias.fpo` | 0 | 0 | 2.2769e-4 | 5e-1 | 4.6468e-4 |
| `repeat.fpo` | 0 | 0 | 0 | 0 | 0 |
| `if.fpo` | 0 | 0 | 0 | 0 | 0 |
| `nested.fpo` | 0 | 0 | 0 | 0 | 0 |
| `call.fpo` | 0 | 0 | 0 | 0 | 0 |
| `kill.fpo` | 0 | 0 | 0 | 0 | 0 |
| `pack19.fpo` | 0 | 0 | 5.96046e-8 | 2.98023e-8 | 5.9605e-8 |
| `pack36.fpo` | 0 | 0 | 0 | 0 | 0 |
| `pack39.fpo` | 0 | 0 | 5.96046e-8 | 5.96046e-8 | 5.9605e-8 |
| `pack41.fpo` | 0 | 0 | 0 | 0 | 0 |
| `dp2a.fpo` | 0 | 0 | 0 | 0 | 0 |
| `lrp.fpo` | 0 | 0 | 0 | 0 | 0 |
| `nrm.fpo` | 5.96046e-8 | 5.96046e-8 | 5.96046e-8 | 5.96046e-8 | 5.9605e-8 |
| `lit.fpo` | 5.96046e-8 | 6.10352e-4 | 5.96046e-8 | 6.10352e-4 | 3.6341e-7 |
| `divsq.fpo` | 0 | 0 | 0 | 0 | 0 |
| `pow.fpo` | 5.96046e-8 | — | 5.96046e-8 | — | 5.9605e-8 |
| `project.fpo` | 0 | 0 | 0 | 0 | 0 |
| `grad.fpo` | 0 | 0 | 0 | 0 | 0 |
| `level.fpo` | 0 | 0 | 0 | 0 | 0 |
| `bias.fpo` | 0 | 0 | 0 | 0 | 0 |
| `line.fpo` | 0 | 0 | 0 | 0 | 0 |
| `cube.fpo` | 0 | 0 | 0 | 0 | 0 |
| `fetch.vpo` | 0 | 0 | 0 | 0 | 0 |
| `indexed.vpo` | 0 | 0 | 0 | 0 | 0 |
| `branch.vpo` | 0 | 0 | 0 | 0 | 0 |
| `exp.vpo` | 1.19209e-7 | 5.96046e-8 | 1.19209e-7 | 5.96046e-8 | 1.0108e-7 |
| `log.vpo` | 2.38419e-7 | 2.38419e-7 | 2.38419e-7 | 2.38419e-7 | 1.0541e-7 |
| `lit.vpo` | 5.96046e-8 | 2.98023e-8 | 5.96046e-8 | 2.98023e-8 | 5.9605e-8 |
| `half_to_word.fpo` | 0 | 0 | 0 | 0 | 0 |
| `reuse.fpo` | 0 | 0 | 2.42054e-4 | 5e-1 | 4.8733e-4 |
| `predicated_alias.fpo` | 0 | 0 | 0 | 0 | 0 |
| `dependent.fpo` | 0 | 0 | 0 | 0 | 0 |

### Limits of the evidence

The interpreter and emitter share decoding. Agreement tests the generated
arithmetic and data movement against the reference model. It cannot establish
the physical encoding of instructions absent from the binaries. In particular
the control-flow offsets, texture level operands, vertex fetch and branch
fields, precise operation rounding and exceptional values remain hardware
assumptions. The interpreter cannot evaluate screen derivatives without
neighbouring invocations. Indexed FP interpolants, uncommon bump/gamma
instructions and VP push/pop are unsupported. No capture or image comparison,
mip filtering comparison, or GLSL numerical readback is part of this test.
