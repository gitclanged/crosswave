"""RSX shader container reader and disassembler (fragment and vertex programs).

    python -I rsxdis.py SHADER.fpo|SHADER.vpo [...]

Reads the Cg binary container, prints the parameter table and the microcode.
The output is the vendor's code: keep it outside the repository. `rsxfp.py`
next to this file executes fragment programs decoded here.
Standard library only.
"""

import struct
import sys
from dataclasses import dataclass, field

FP_OPS = {
    0x00: "NOP", 0x01: "MOV", 0x02: "MUL", 0x03: "ADD", 0x04: "MAD", 0x05: "DP3", 0x06: "DP4", 0x07: "DST",
    0x08: "MIN", 0x09: "MAX", 0x0A: "SLT", 0x0B: "SGE", 0x0C: "SLE", 0x0D: "SGT", 0x0E: "SNE", 0x0F: "SEQ",
    0x10: "FRC", 0x11: "FLR", 0x12: "KIL", 0x13: "PK4", 0x14: "UP4", 0x15: "DDX", 0x16: "DDY", 0x17: "TEX",
    0x18: "TXP", 0x19: "TXD", 0x1A: "RCP", 0x1B: "RSQ", 0x1C: "EX2", 0x1D: "LG2", 0x1E: "LIT", 0x1F: "LRP",
    0x20: "STR", 0x21: "SFL", 0x22: "COS", 0x23: "SIN", 0x24: "PK2", 0x25: "UP2", 0x26: "POW", 0x27: "PKB",
    0x28: "UPB", 0x29: "PK16", 0x2A: "UP16", 0x2B: "BEM", 0x2C: "PKG", 0x2D: "UPG", 0x2E: "DP2A", 0x2F: "TXL",
    0x31: "TXB", 0x33: "TEXBEM", 0x36: "REFL", 0x38: "DP2", 0x39: "NRM", 0x3A: "DIV", 0x3B: "DIVSQ", 0x3C: "LIF",
    0x3D: "FENCT", 0x3E: "FENCB", 0x40: "BRK", 0x41: "CAL", 0x42: "IFE", 0x43: "LOOP", 0x44: "REP", 0x45: "RET",
}
FP_NSRC = {"NOP": 0, "MOV": 1, "MUL": 2, "ADD": 2, "MAD": 3, "DP3": 2, "DP4": 2, "DST": 2, "MIN": 2, "MAX": 2,
           "SLT": 2, "SGE": 2, "SLE": 2, "SGT": 2, "SNE": 2, "SEQ": 2, "FRC": 1, "FLR": 1, "KIL": 0, "PK4": 1,
           "UP4": 1, "DDX": 1, "DDY": 1, "TEX": 1, "TXP": 1, "TXD": 3, "RCP": 1, "RSQ": 1, "EX2": 1, "LG2": 1,
           "LIT": 1, "LRP": 3, "STR": 0, "SFL": 0, "COS": 1, "SIN": 1, "PK2": 1, "UP2": 1, "POW": 2, "PKB": 1,
           "UPB": 1, "PK16": 1, "UP16": 1, "BEM": 3, "PKG": 1, "UPG": 1, "DP2A": 3, "TXL": 2, "TXB": 2, "REFL": 2,
           "DP2": 2, "NRM": 1, "DIV": 2, "DIVSQ": 2, "LIF": 1, "FENCT": 0, "FENCB": 0}
FP_IN = ["WPOS", "COL0", "COL1", "FOGC"] + [f"TC{i}" for i in range(10)] + ["FACE", "?"]
SCALE = ["", "*2", "*4", "*8", "?4", "/2", "/4", "/8"]
SCALE_F = [1.0, 2.0, 4.0, 8.0, 1.0, 0.5, 0.25, 0.125]
PREC = ["", "h", "x", "x9"]
CC = ["FL", "LT", "EQ", "LE", "GT", "NE", "GE", "TR"]
TYPES = {1043: "half?", 1045: "float", 1046: "float2", 1047: "float3", 1048: "float4", 1066: "sampler2D",
         1065: "sampler1D", 1068: "samplerRECT", 1069: "samplerCUBE", 1064: "float4x4"}


@dataclass
class Param:
    name: str
    semantic: str
    type: int
    res: int
    res_index: int
    referenced: bool
    direction: int
    patches: list = field(default_factory=list)  # microcode byte offsets (fragment)
    default: tuple | None = None

    @property
    def unit(self):
        return self.res - 2048 if 2048 <= self.res < 2048 + 16 else None


@dataclass
class Src:
    kind: int  # 0 temp, 1 input, 2 constant
    reg: int
    half: bool
    swz: tuple
    neg: bool
    abs: bool


@dataclass
class Ins:
    off: int
    op: str
    dst: int
    half: bool
    no_dst: bool
    mask: tuple
    sat: bool
    set_cc: int | None
    prec: int
    scale: int
    srcs: list
    attr: int
    unit: int
    bx2: bool
    cond: int
    cond_swz: tuple
    cond_reg: int
    const: tuple | None
    const_off: int | None
    end: bool
    raw: tuple


class Shader:
    def __init__(self, path):
        self.path = path
        d = self.data = open(path, "rb").read()
        prof, _rev, self.total, n, pa, prog, self.usize, self.uoff = struct.unpack_from(">8I", d, 0)
        self.fragment = prof == 0x1B5C
        self.params = []
        for i in range(n):
            t, res, _var, ri, nm, dflt, emb, sem, direc, _pno, ref, _sh = struct.unpack_from(">IIIiIIIIIiII", d, pa + 48 * i)
            p = Param(self._s(nm), self._s(sem) if sem else "", t, res, ri, bool(ref), direc & 0xF)
            if emb:
                c = struct.unpack_from(">I", d, emb)[0]
                p.patches = list(struct.unpack_from(f">{c}I", d, emb + 4))
            if dflt:
                p.default = struct.unpack_from(">4f", d, dflt)
            self.params.append(p)
        self.prog = struct.unpack_from(">5I3H4B", d, prog) if self.fragment else struct.unpack_from(">6I", d, prog)
        self.ins = self._decode_fp() if self.fragment else None

    def _s(self, a):
        return self.data[a : self.data.find(b"\0", a)].decode("latin-1")

    def sampler(self, name):
        return next(p.unit for p in self.params if p.name == name)

    def _fw(self, off):
        ws = struct.unpack_from(">4I", self.data, self.uoff + off)
        return tuple(((w << 16) | (w >> 16)) & 0xFFFFFFFF for w in ws)

    def _decode_fp(self):
        out, off = [], 0
        while off < self.usize:
            w = self._fw(off)
            start = off
            off += 16
            d, s0, s1, s2 = w
            branch = bool(s1 >> 31)
            opn = ((d >> 24) & 0x3F) | (0x40 if branch else 0)
            op = FP_OPS.get(opn, f"OP{opn:02x}")
            srcs = []
            for k, s in enumerate((s0, s1, s2)):
                srcs.append(Src(s & 3, (s >> 2) & 0x3F, bool(s >> 8 & 1),
                                tuple((s >> (9 + 2 * i)) & 3 for i in range(4)), bool(s >> 17 & 1),
                                bool(s >> (29 if k == 0 else 18) & 1)))
            srcs = srcs[: FP_NSRC.get(op, 3)]
            const, coff = None, None
            if any(s.kind == 2 for s in srcs):
                const = struct.unpack(">4f", struct.pack(">4I", *self._fw(off)))
                coff = off
                off += 16
            out.append(Ins(start, op, (d >> 1) & 0x3F, bool(d >> 7 & 1), bool(d >> 30 & 1),
                           tuple(bool(d >> (9 + i) & 1) for i in range(4)), bool(d >> 31),
                           (s0 >> 30 & 1) if d >> 8 & 1 else None, (d >> 22) & 3, (s1 >> 28) & 7, srcs,
                           (d >> 13) & 15, (d >> 17) & 15, bool(d >> 21 & 1), (s0 >> 18) & 7,
                           tuple((s0 >> (21 + 2 * i)) & 3 for i in range(4)), s0 >> 31, const, coff, bool(d & 1), w))
            if d & 1:
                break
        return out

    def const_names(self):
        m = {}
        for p in self.params:
            for o in p.patches:
                m[o] = p.name
        return m

    def text_fp(self):
        names = self.const_names()
        units = {p.unit: p.name for p in self.params if p.unit is not None}
        out = []
        for i in self.ins:
            dst = ("H" if i.half else "R") + str(i.dst) if not i.no_dst else "-"
            m = "".join(c for c, b in zip("xyzw", i.mask) if b)
            args = []
            for s in i.srcs:
                sw = "".join("xyzw"[c] for c in s.swz)
                sw = "" if sw == "xyzw" else "." + (sw[0] if len(set(sw)) == 1 else sw)
                if s.kind == 0:
                    b = ("H" if s.half else "R") + str(s.reg)
                elif s.kind == 1:
                    b = f"f[{FP_IN[i.attr]}]"
                else:
                    nm = names.get(i.const_off)
                    b = f"{nm}" if nm else "{" + ", ".join(f"{c:.7g}" for c in i.const) + "}"
                t = b + sw
                t = f"|{t}|" if s.abs else t
                args.append(("-" if s.neg else "") + t)
            if i.op in ("TEX", "TXP", "TXL", "TXB", "TXD"):
                args.append(f"tex{i.unit}<{units.get(i.unit, '?')}>" + (" bx2" if i.bx2 else ""))
            c = ""
            if i.cond != 7:
                sw = "".join("xyzw"[c] for c in i.cond_swz)
                c = f" ({CC[i.cond]}{i.cond_reg}.{sw})"
            out.append(f"  {i.off:04x} {i.op}{PREC[i.prec]}{'_sat' if i.sat else ''}{f'C{i.set_cc}' if i.set_cc is not None else ''} "
                       f"{dst}.{m}{c}, {', '.join(args)}{('  ' + SCALE[i.scale]) if i.scale else ''}{'  END' if i.end else ''}")
        return "\n".join(out)

    def text_vp(self):
        VEC = ["NOP", "MOV", "MUL", "ADD", "MAD", "DP3", "DPH", "DP4", "DST", "MIN", "MAX", "SLT", "SGE", "ARL", "FRC",
               "FLR", "SEQ", "SFL", "SGT", "SLE", "SNE", "STR", "SSG", "?17", "?18", "TXL"]
        SCA = ["NOP", "MOV", "RCP", "RCC", "RSQ", "EXP", "LOG", "LIT", "BRA", "BRI", "CAL", "CLI", "RET", "LG2", "EX2",
               "SIN", "COS", "BRB", "CLB", "PSH", "POP"]
        NV = {"NOP": "", "MOV": "0", "MUL": "01", "ADD": "02", "MAD": "012", "ARL": "0", "FRC": "0", "FLR": "0",
              "SSG": "0", "SFL": "", "STR": "", "TXL": "0"}
        OUT = ["HPOS", "COL0", "COL1", "BFC0", "BFC1", "FOG", "PSZ"] + [f"TC{i}" for i in range(8)] + ["TC8"]
        cn = {}
        for p in self.params:
            if p.res_index >= 0 and p.res != 2178 or (p.res == 2178 and p.res_index >= 0):
                if p.type != 1064:
                    cn[p.res_index] = p.name
        o = []
        for a in range(0, self.usize, 16):
            d0, d1, d2, d3 = struct.unpack_from(">4I", self.data, self.uoff + a)
            s = [((d1 & 0xFF) << 9) | (d2 >> 23), (d2 >> 6) & 0x1FFFF, ((d2 & 0x3F) << 11) | (d3 >> 21)]
            inp, cst = (d1 >> 8) & 15, (d1 >> 12) & 0x3FF
            v, sc = VEC[(d1 >> 22) & 31], SCA[(d1 >> 27) & 31]

            def f(k):
                x = s[k]
                t, r = x & 3, (x >> 2) & 63
                sw = "".join("xyzw"[(x >> (14 - 2 * i)) & 3] for i in range(4))
                sw = "" if sw == "xyzw" else "." + (sw[0] if len(set(sw)) == 1 else sw)
                b = {1: f"R{r}", 2: f"v{inp}", 3: f"c{cst}" + (f"<{cn[cst]}>" if cst in cn else "")}.get(t, "?")
                if d3 & 2 and t == 3:
                    b += "[A]"
                b += sw
                if d0 >> (21 + k) & 1:
                    b = f"|{b}|"
                return ("-" if x >> 16 & 1 else "") + b

            dst, vt, st = (d3 >> 2) & 31, (d0 >> 15) & 63, (d3 >> 7) & 63
            vm = "".join(c for c, b in zip("xyzw", (16, 15, 14, 13)) if d3 >> b & 1)
            sm = "".join(c for c, b in zip("xyzw", (20, 19, 18, 17)) if d3 >> b & 1)
            vres = d0 >> 30 & 1
            sat = "_sat" if d0 >> 26 & 1 else ""
            cond = "" if (d0 >> 10) & 7 == 7 else f" ({CC[(d0 >> 10) & 7]})"
            parts = []
            if v != "NOP":
                ds = []
                if vres and dst != 31:
                    ds.append("o." + OUT[dst])
                if vt != 63:
                    ds.append(f"R{vt}")
                parts.append(f"{v}{sat} {'+'.join(ds) or '-'}.{vm}{cond}, " + ", ".join(f(int(c)) for c in NV.get(v, "01")))
            if sc != "NOP":
                ds = []
                if not vres and dst != 31:
                    ds.append("o." + OUT[dst])
                if st != 63:
                    ds.append(f"R{st}")
                parts.append(f"{sc}{sat} {'+'.join(ds) or '-'}.{sm}{cond}, {f(2)}")
            o.append(f"  {a:04x} " + " | ".join(parts) + ("  END" if d3 & 1 else ""))
        return "\n".join(o)

    def header(self):
        o = [f"== {self.path} {'fragment' if self.fragment else 'vertex'} ucode {self.usize} bytes"]
        for p in self.params:
            loc = f"unit{p.unit}" if p.unit is not None else f"res{p.res}" + (f"[{p.res_index}]" if p.res_index >= 0 else "")
            o.append(f"  param {p.name:28s} {TYPES.get(p.type, p.type)!s:11s} {loc:12s} {'in' if p.direction == 1 else 'out'} "
                     f"{'used' if p.referenced else 'UNUSED'} {p.semantic} "
                     f"{'@' + ','.join(hex(x) for x in p.patches) if p.patches else ''}{' =' + str(p.default) if p.default else ''}")
        if self.fragment:
            q = self.prog
            o.append(f"  prog insns={q[0]} attrmask={q[1]:#x} tc2d={q[5]:#x} centroid={q[6]:#x} regs={q[7] >> 8 if False else q[8]} "
                     f"h0={q[9]} depth={q[10]} kil={q[11]}" if len(q) > 11 else f"  prog {q}")
        return "\n".join(o)


if __name__ == "__main__":
    for path in sys.argv[1:]:
        s = Shader(path)
        print(s.header())
        print(s.text_fp() if s.fragment else s.text_vp())
