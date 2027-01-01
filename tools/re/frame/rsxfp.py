"""Executor for RSX fragment programs, used to check the formulas in frame-pipeline.md.

    from rsxdis import Shader
    from rsxfp import run
    out = run(Shader(path), inputs={"WPOS": (x, y, 0, 1)}, uniforms={"_Exposure": 1.5}, samplers={0: fn})

`fn(s, t)` returns four floats; coordinates are passed on unchanged, so an unnormalised texture receives texels.
Only straight-line programs are supported, which covers every shader of the frame pipeline.
Numbers are kept in registers as raw bits because H registers are halves of R registers.
Standard library only.
"""

import math
import struct

from rsxdis import CC, FP_IN, SCALE_F

FLT_MAX = 3.4028234663852886e38


def f32(x):
    if x != x or x in (math.inf, -math.inf):
        return x
    return struct.unpack(">f", struct.pack(">f", max(-FLT_MAX, min(FLT_MAX, x))))[0]


def half_bits(x):
    if x != x:
        return 0x7FFF
    if abs(x) >= 65520.0:
        return 0xFC00 if x < 0 else 0x7C00
    return struct.unpack(">H", struct.pack(">e", x))[0]


def half(x):
    return struct.unpack(">e", struct.pack(">H", half_bits(x)))[0]


class Regs:
    def __init__(self):
        self.words = [[0] * 4 for _ in range(48)]

    def get(self, reg, is_half):
        if not is_half:
            return [struct.unpack(">f", struct.pack(">I", w))[0] for w in self.words[reg]]
        base, w = (reg & 1) * 2, self.words[reg >> 1]
        bits = [w[base] & 0xFFFF, w[base] >> 16, w[base + 1] & 0xFFFF, w[base + 1] >> 16]
        return [struct.unpack(">e", struct.pack(">H", b))[0] for b in bits]

    def put(self, reg, is_half, lane, value):
        if not is_half:
            self.words[reg][lane] = struct.unpack(">I", struct.pack(">f", f32(value)))[0]
            return
        w, k = self.words[reg >> 1], (reg & 1) * 2 + (lane >> 1)
        b = half_bits(value)
        w[k] = (w[k] & 0xFFFF0000) | b if lane & 1 == 0 else (w[k] & 0xFFFF) | (b << 16)


def _compare(op, a, b):
    return float({"SLT": a < b, "SGE": a >= b, "SLE": a <= b, "SGT": a > b, "SNE": a != b, "SEQ": a == b}[op])


def _passes(code, value):
    return {"FL": False, "LT": value < 0, "EQ": value == 0, "LE": value <= 0, "GT": value > 0, "NE": value != 0,
            "GE": value >= 0, "TR": True}[code]


def run(shader, inputs, uniforms, samplers):
    """Returns (R0, H0) as two lists of four floats; the container says which one is the colour output."""
    regs, cc = Regs(), [[0.0] * 4, [0.0] * 4]
    patch = {}
    for p in shader.params:
        for off in p.patches:
            v = uniforms[p.name]
            patch[off] = list(v) if isinstance(v, (tuple, list)) else [v]
    for i in shader.ins:
        const = list(i.const) if i.const else None
        if i.const_off in patch:
            v = patch[i.const_off]
            const[: len(v)] = v

        def read(s):
            if s.kind == 0:
                v = regs.get(s.reg, s.half)
            elif s.kind == 1:
                v = list(inputs[FP_IN[i.attr]])
            else:
                v = const
            v = [v[k] for k in s.swz]
            if s.abs:
                v = [abs(x) for x in v]
            return [-x for x in v] if s.neg else v

        a, b, c = ([read(s) for s in i.srcs] + [None] * 3)[:3]
        op = i.op
        if op in ("NOP", "FENCT", "FENCB"):
            continue
        if op == "MOV":
            r = a
        elif op == "MUL":
            r = [x * y for x, y in zip(a, b)]
        elif op == "ADD":
            r = [x + y for x, y in zip(a, b)]
        elif op == "MAD":
            r = [x * y + z for x, y, z in zip(a, b, c)]
        elif op in ("DP2", "DP3", "DP4"):
            r = [sum(a[k] * b[k] for k in range(int(op[2])))] * 4
        elif op == "MIN":
            r = [min(x, y) for x, y in zip(a, b)]
        elif op == "MAX":
            r = [max(x, y) for x, y in zip(a, b)]
        elif op in ("SLT", "SGE", "SLE", "SGT", "SNE", "SEQ"):
            r = [_compare(op, x, y) for x, y in zip(a, b)]
        elif op == "FRC":
            r = [x - math.floor(x) for x in a]
        elif op == "FLR":
            r = [float(math.floor(x)) for x in a]
        elif op == "RCP":
            r = [1.0 / a[0] if a[0] else FLT_MAX] * 4
        elif op == "RSQ":
            r = [1.0 / math.sqrt(abs(a[0])) if a[0] else FLT_MAX] * 4
        elif op == "EX2":
            r = [2.0 ** a[0]] * 4
        elif op == "LG2":
            r = [math.log2(abs(a[0])) if a[0] else -FLT_MAX] * 4
        elif op in ("SIN", "COS"):
            r = [(math.sin if op == "SIN" else math.cos)(a[0])] * 4
        elif op == "POW":
            r = [abs(a[0]) ** b[0] if a[0] else 0.0] * 4
        elif op == "DIVSQ":
            r = [x / math.sqrt(abs(b[0])) if x and b[0] else 0.0 for x in a]
        elif op == "LRP":
            r = [x * y + (1 - x) * z for x, y, z in zip(a, b, c)]
        elif op == "DIV":
            r = [x / b[0] if b[0] else math.copysign(FLT_MAX, x) for x in a]
        elif op == "STR":
            r = [1.0] * 4
        elif op == "SFL":
            r = [0.0] * 4
        elif op == "TEX":
            r = list(samplers[i.unit](a[0], a[1]))
        else:
            raise NotImplementedError(op)
        r = [x * SCALE_F[i.scale] for x in r]
        if i.prec == 1:
            r = [half(x) for x in r]
        elif i.prec == 2:
            r = [max(-2.0, min(2 - 1 / 1024, round(x * 1024) / 1024)) for x in r]
        if i.sat:
            r = [max(0.0, min(1.0, x)) for x in r]
        ok = [_passes(CC[i.cond], cc[i.cond_reg][i.cond_swz[k]]) for k in range(4)]
        for k in range(4):
            if i.mask[k] and ok[k]:
                if not i.no_dst:
                    regs.put(i.dst, i.half, k, r[k])
                if i.set_cc is not None:
                    cc[i.set_cc][k] = r[k]
        if i.end:
            break
    return regs.get(0, False), regs.get(0, True)
