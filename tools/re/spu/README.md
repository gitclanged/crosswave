# Offline SPU tasks

Python 3.14 stdlib and rustc (2024 edition). First use builds the adjacent
native library with rustc -O. No Cargo workspace or downloaded packages.
Use a writable copy. Run scripts with python -I.

```python
import sys
from pathlib import Path
sys.path.insert(0, str(Path('tools/re/spu').resolve()))  # or the private copy
from spu import SPU
cpu = SPU(Path(sys.argv[1])/'lines/spurs/particles/particles/particles.elf')
control = cpu.map(0x10000, 128)
jobs = cpu.map(0x20000, 640)  # 256 for spline
# Populate here. Batch count at jobs+464, 56 byte records from +128.
# All zeros runs one frame with no jobs. map(ea, bytes_or_size) returns bytearray.
cpu.task(0x10000, 0x20000, frames=1)
print(cpu.run(), cpu.count, cpu.events, cpu.dma)
```

For a function call, run constructors first with a hook at main
(0x80e8 particles, 0x5ec8 spline) that returns 'ready'. Then set cpu.pc,
cpu.set(0,0x1000) for a STOP return, cpu.set(3,arg0,arg1,arg2,arg3) etc.
Word 0 is the scalar slot. cpu.r[n] contains four writable u32 lanes.
cpu.ls and cpu.mem(ea,size) are writable big-endian byte views.
cpu.hook(pc, fn) runs fn(cpu) before the instruction. Return None to
execute it, change cpu.pc or cpu.ret(*words) to skip it, return a string to
pause, cpu.hook(pc,None) to remove. cpu.run(budget) counts instructions.
python -I disasm.py path/to/task.elf 3070 30e8 prints a hex address range.
DMA log tuples are (PC, GET/PUT, tag, LS, EA, bytes).

For a full example see `verify.py`. From this directory run
`python -I verify.py "<research>"`, with unpacked files under
`<research>/lines` and the decrypted plugin under `<research>/prx`.
Run `python -I test_spu.py "<research>" -v` for the six lower-level tests.
The optional `--vectors <private-dir>` writes test inputs and selected
outputs. Keep these, the firmware and all disassembler output out of git.

Scope is the two firmware 4.93 images. The device model has synchronous
transfers and one SPU. Tags complete in issue order. The decrementer counts
instructions. No contention, timing, interrupts, FPSCR, or list stalls.
Event wait/clear/set and policy exit are hooks. The pending event queue is
`cpu.pending` and outbound mail is recorded in `cpu.mailbox`.
Arithmetic uses truncation, extended finite exponents and flushed denormals.
FREST and FRSQEST use generated base/step approximations. FI performs
interpolation, so results can differ slightly from a hardware estimate.
Unmapped DMA and unimplemented instructions raise.

The reference and validation details are in
[wave-surface.md](../../../docs/reverse-engineering/wave-surface.md).
