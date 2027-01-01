# 0003: Translate the original shaders, reimplement the CPU programs

Date: 2026-12-31. Status: accepted.

## Context

The console draws the background with small RSX shaders stored in `lines.qrc`, driven by PowerPC and SPU programs that
simulate the cloth and the sparkles. An approximation by eye looks close but never right.

## Decision

- **Shaders** are translated from RSX microcode to HLSL or GLSL by `crosswave-rsx`, on the user's PC, from the user's
  file. The look is therefore the original's, and no shader code is redistributed. The lattice, the tone curve, the
  glare and the final composite are the exception: like the CPU programs, they are reimplemented from their formulas.
- **CPU programs** are reimplemented in `crosswave-core` from documented behaviour. Running them in an emulator would
  be slow and would prevent customisation. Each reimplementation was checked against the original program running in an
  emulator; `docs/reverse-engineering/` records the formulas and the measured differences.

## Consequences

- Defaults reproduce the console. User settings are multipliers and overrides on top of the original values.
- Shaders are compiled once, on first start, and cached.
