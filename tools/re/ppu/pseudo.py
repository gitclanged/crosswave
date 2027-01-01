"""Block-level expression folder: turns PPC64 functions into readable
pseudo-code (constants, floats, strings and memory operands resolved).

    python -I pseudo.py MODULE.prx START[-END] [START ...]

It is a reading aid, not a decompiler: control flow stays as labels/gotos and
anything it does not model is printed as the raw instruction.
"""

import os
import re
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from listing import Module  # noqa: E402

BIN = {"add": "+", "mullw": "*", "mulld": "*", "and": "&", "or": "|", "xor": "^", "divw": "/", "divwu": "/u",
       "slw": "<<", "srw": ">>", "sld": "<<", "srd": ">>", "sraw": ">>s",
       "fadds": "+", "fadd": "+", "fmuls": "*", "fmul": "*", "fsubs": "-", "fsub": "-", "fdivs": "/", "fdiv": "/",
       "vaddfp": "+v", "vsubfp": "-v", "vand": "&", "vxor": "^", "vor": "|"}
IMM = {"addi": "+", "mulli": "*", "ori": "|", "xori": "^", "andi.": "&", "addic": "+", "addic.": "+", "addis": "+"}
LOAD = {"lwz": "", "lbz": "u8", "lhz": "u16", "lha": "s16", "lfs": "f", "lfd": "d", "ld": "q", "lwa": "s32"}
STORE = {"stw": "", "stb": "u8", "sth": "u16", "stfs": "f", "stfd": "d", "std": "q"}
LOADX = {"lwzx": "", "lbzx": "u8", "lhzx": "u16", "lfsx": "f", "lfdx": "d", "ldx": "q", "lvx": "v", "lwax": "s32", "lvewx": "vw", "lvlx": "vl", "lvrx": "vr"}
STOREX = {"stwx": "", "stbx": "u8", "sthx": "u16", "stfsx": "f", "stfdx": "d", "stdx": "q", "stvx": "v", "stfiwx": "i", "stvewx": "vw"}
ARGS = [f"r{i}" for i in range(3, 11)] + [f"f{i}" for i in range(1, 9)] + ["v2", "v3", "v4"]
VOL = {f"r{i}" for i in (0, *range(3, 13))} | {f"f{i}" for i in range(14)} | {f"v{i}" for i in range(20)}
REG = re.compile(r"\b([rfv]\d+)\b")


def simp(e):
    e = re.sub(r"\((-?0x[0-9a-f]+|-?\d+)\)", r"\1", e)
    return e


class Fn:
    def __init__(self, mod, start, end):
        self.m, self.s, self.e = mod, start, end
        self.out = []

    def const(self, v):
        m = self.m
        d = m.describe(v)
        if d.startswith("["):
            return f"&{v:#x}"
        if d.startswith("'"):
            return d
        if d.startswith("opd->"):
            return "&fn_" + d[7:]
        return f"&{v:#x}" + (f"<{d}>" if d and d != "bss" else "")

    def run(self):
        m = self.m
        labels = {int(o.split(", ")[-1], 16) for a in range(self.s, self.e, 4)
                  for w, n, o in [m.ins[a]] if n.startswith("b") and n != "bl" and "0x" in o}
        live_end = self.liveness(labels)
        env = {}
        self.env = env
        for a in range(self.s, self.e, 4):
            if a in labels:
                self.flush(a, live_end.get(a - 4))
                self.out.append(f"L_{a:x}:")
            self.step(a, live_end)
        return self.out

    def uses_defs(self, a):
        w, n, o = self.m.ins[a]
        regs = REG.findall(o)
        if n == "bl" or n.startswith("bctrl"):
            return set(ARGS), set(VOL)
        if n.endswith("lr") and n.startswith("b"):
            return {"r3", "f1", "v2"} | {f"r{i}" for i in range(14, 32)}, set()
        if n.startswith(("st", "cmp", "fcmp", "mt", "b", "dcb", "tw", "td")):
            return set(regs), set()
        if not regs:
            return set(), set()
        return set(regs[1:]) | ({regs[0]} if n in ("rlwimi", "rldimi") else set()), {regs[0]}

    def liveness(self, labels):
        A = range(self.s, self.e, 4)
        succ = {}
        for a in A:
            w, n, o = self.m.ins[a]
            s = []
            if n.startswith("b") and n not in ("bl", "bctrl") and "0x" in o:
                t = int(o.split(", ")[-1], 16)
                if self.s <= t < self.e:
                    s.append(t)
            if n not in ("b", "blr", "bctr"):
                s.append(a + 4)
            succ[a] = [x for x in s if x < self.e]
        ud = {a: self.uses_defs(a) for a in A}
        livein = {a: set() for a in A}
        ch = True
        while ch:
            ch = False
            for a in reversed(A):
                out = set()
                for s in succ[a]:
                    out |= livein[s]
                u, d = ud[a]
                n = u | (out - d)
                if n != livein[a]:
                    livein[a] = n
                    ch = True
        self.livein = livein
        return {a: set().union(*[livein[s] for s in succ[a]]) if succ[a] else set() for a in A}

    def val(self, r):
        return self.env.get(r, r)

    def emit(self, s):
        self.out.append("  " + s)

    def setr(self, r, e, a):
        # a compare that has not been branched on yet keeps the old value
        crs = getattr(self, "cr", {})
        for k, c in crs.items():
            if any(re.search(rf"\b{r}\b", x) for x in c[:2]):
                crs[k] = tuple(re.sub(rf"\b{r}\b", f"old({r})", x) for x in c[:2]) + (c[2],)
        # anything pending that mentions r must be materialised first
        for k, v in list(self.env.items()):
            if k != r and re.search(rf"\b{r}\b", v):
                self.emit(f"{k} = {v}")
                del self.env[k]
        if e == r:
            self.env.pop(r, None)
            return
        self.env[r] = e
        if len(e) > 110 or re.search(rf"\b{r}\b", e):
            if r in self.live[a]:
                self.emit(f"{r} = {e}")
            del self.env[r]

    def mat(self, a, live, loads_only=True):
        for k, v in list(self.env.items()):
            if loads_only and "[" not in v:
                continue
            if k in live:
                self.emit(f"{k} = {v}")
            del self.env[k]

    def flush(self, a, live):
        live = self.livein.get(a, set()) | (live or set())
        for k, v in list(self.env.items()):
            if k in live:
                self.emit(f"{k} = {v}")
        self.env.clear()

    def addr(self, base, off):
        b = self.val(base)
        mm = re.match(r"^&(0x[0-9a-f]+)(<.*>)?$", b)
        if mm:
            return self.mem(int(mm.group(1), 16) + off)
        mm = re.match(r"^\((.*) \+ (-?0x[0-9a-f]+|-?\d+)\)$", b)
        if mm and mm.group(1).count("(") == mm.group(1).count(")"):
            b, off = mm.group(1), off + int(mm.group(2), 0)
        return f"{b}+{off:#x}" if off >= 0 else f"{b}-{-off:#x}"

    def mem(self, v):
        return f"@{v:#x}"

    def load(self, ty, ad):
        mm = re.match(r"^@(0x[0-9a-f]+)$", ad)
        if mm and ty in ("f", "d"):
            v = int(mm.group(1), 16)
            if self.m.text_end <= v < self.m.p.segs[0].vaddr + self.m.p.segs[0].filesz:
                x = self.m.p.f32(v) if ty == "f" else struct.unpack_from(">d", self.m.p.mem, v)[0]
                return f"{x:.9g}" if "." in f"{x:.9g}" or "e" in f"{x:.9g}" else f"{x:.9g}.0"
        return f"{ty}[{ad}]"

    def step(self, a, live):
        self.live = live
        m = self.m
        w, n, o = m.ins[a]
        ops = [x.strip() for x in o.split(",")] if o else []
        r = m.p.relocs.get(a + 2)
        base = n.rstrip(".")
        val = self.val
        dot = n.endswith(".") and n not in ("andi.", "addic.", "stwcx.", "stdcx.")
        res = None
        if n in ("nop", "mflr", "mtlr", "sync"):
            return
        if n == "lis":
            self.env[ops[0]] = f"&HA{r[1]:#x}" if r and r[0] == 6 else f"{(int(ops[1], 0) << 16) & 0xffffffff:#x}"
            return
        if r and r[0] in (4, 57) and n in ("addi", *LOAD, *STORE):
            mem = re.match(r"^(-?\w+)\((r\d+)\)$", ops[1]) if n != "addi" else None
            if n == "addi":
                self.setr(ops[0], self.const(r[1]), a)
            elif n in LOAD:
                self.setr(ops[0], self.load(LOAD[n], self.mem(r[1])), a)
            else:
                self.emit(f"{STORE[n]}[{self.mem(r[1])}] = {val(ops[0])}")
                self.mat(a, live[a])
            return
        if n in LOAD or n in STORE or n in ("stdu", "stwu", "lwzu", "lbzu", "stbu", "lfsu", "stfsu"):
            mem = re.match(r"^(-?\w+)\((r\d+)\)$", ops[1])
            off, b = int(mem.group(1), 0), mem.group(2)
            if b == "r1" and n in ("std", "ld", "stfd", "lfd", "stdu") and (n == "stdu" or int(ops[0][1:]) >= 14 and ops[0][0] in "rf" or ops[0] == "r0"):
                if n == "stdu" or (n[0] == "s" and ops[0] not in self.env) or n[0] == "l":
                    if not (n == "lfd" and ops[0] == "f0") and ops[0] != "r0" or n == "stdu":
                        return
                    if ops[0] == "r0" and off >= 0x80:
                        return
            if b == "r2":
                self.setr(ops[0], f"toc:{m.p.u32(m.p.toc + off):#x}", a)
                return
            ad = f"sp+{off:#x}" if b == "r1" else self.addr(b, off)
            if n in LOAD:
                self.setr(ops[0], self.load(LOAD[n], ad), a)
            elif n in STORE:
                self.emit(f"{STORE[n]}[{ad}] = {val(ops[0])}")
                self.mat(a, live[a])
            else:
                if n.startswith("st"):
                    self.emit(f"{n}[{ad}] = {val(ops[0])}")
                    self.mat(a, live[a])
                    self.setr(b, f"({val(b)} + {hex(off)})", a)
                else:
                    self.setr(ops[0], self.load(LOAD.get(n[:-1], ""), ad), a)
                    self.setr(b, f"({val(b)} + {hex(off)})", a)
            return
        if n in LOADX or n in STOREX:
            x, y = ops[1], ops[2]
            vx, vy = ("sp" if x == "r1" else val(x)), val(y)
            if x == "0":
                ad = self.addr(y, 0)
            elif re.match(r"^-?(0x[0-9a-f]+|\d+)$", vy):
                ad = f"sp+{vy}" if x == "r1" else self.addr(x, int(vy, 0))
            elif re.match(r"^-?(0x[0-9a-f]+|\d+)$", vx):
                ad = self.addr(y, int(vx, 0))
            else:
                ad = f"{vx} + {vy}"
            if n in LOADX:
                self.setr(ops[0], self.load(LOADX[n], ad), a)
            else:
                self.emit(f"{STOREX[n]}[{ad}] = {val(ops[0])}")
                self.mat(a, live[a])
            return
        if n in ("bl", "bctrl", "sc"):
            t = ""
            if n == "bl":
                tv = int(o, 16)
                t = m.names.get(tv, f"fn_{tv:x}")
            else:
                t = "(*ctr)()" if n == "bctrl" else "syscall"
            args = [f"{r_}={self.env[r_]}" for r_ in ARGS if r_ in self.env]
            self.emit(f"{a:05x}: {t}({', '.join(args)})")
            for k in list(self.env):
                if k in VOL:
                    del self.env[k]
            self.mat(a, live[a])
            return
        if n.startswith(("cmp", "fcmp")):
            self.cr = getattr(self, "cr", {})
            self.cr[ops[0]] = (val(ops[1]), val(ops[2]), "u" if n.startswith("cmpl") else "")
            return
        if n == "cror" and int(ops[0]) % 4 == 2 and ops[2] == ops[0]:
            # fcmpu + cror eq,gt,eq (or eq,lt,eq) is how >= (or <=) is tested without NaN
            f = f"cr{int(ops[0]) // 4}"
            c = getattr(self, "cr", {}).get(f)
            k = int(ops[1]) % 4
            if c and k < 2:
                self.cr[f] = (c[0], c[1], ("<=", ">=")[k])
                return
        if n in ("b", "blr", "bctr") or n.startswith("b") and ops and "0x" in ops[-1]:
            lv = live[a]
            cond = ""
            if n not in ("b", "blr", "bctr"):
                cr = ops[0] if ops[0].startswith("cr") else "cr0"
                c = getattr(self, "cr", {}).get(cr)
                sym = {"beq": "==", "bne": "!=", "blt": "<", "bge": ">=", "bgt": ">", "ble": "<="}.get(n)
                if c and c[2] in ("<=", ">=") and n in ("beq", "bne"):
                    cond = f"if ({'not ' * (n == 'bne')}{c[0]} {c[2]} {c[1]}) "
                else:
                    cond = f"if ({c[0]} {sym}{c[2]} {c[1]}) " if c and sym else f"{n} {o} "
            self.flush_keep({"r3", "f1", "v2"} if n.endswith("lr") else lv, n)
            self.emit(f"{cond}{'return' if n == 'blr' else 'goto L_' + ops[-1][2:] if ops else n}")
            return
        d = ops[0] if ops else None
        if n == "li":
            res = ops[1]
        elif n in IMM:
            b = val(ops[1])
            imm = ops[2] if n != "addis" else hex(int(ops[2], 0) << 16)
            if ops[1] == "r1":
                res = f"(sp + {imm})"
            else:
                mm = re.match(r"^\((.*) \+ (-?0x[0-9a-f]+|-?\d+)\)$", b)
                mc = re.match(r"^-?(0x[0-9a-f]+|\d+)$", b)
                mk = re.match(r"^&(0x[0-9a-f]+)(<.*>)?$", b)
                if IMM[n] == "+" and mc:
                    res = hex((int(b, 0) + int(imm, 0)) & 0xFFFFFFFF)
                elif n == "ori" and mc:
                    res = hex(int(b, 0) | int(imm, 0))
                elif IMM[n] == "+" and mk:
                    res = self.const(int(mk.group(1), 16) + int(imm, 0))
                elif IMM[n] == "+" and mm and mm.group(1).count("(") == mm.group(1).count(")"):
                    res = f"({mm.group(1)} + {hex(int(mm.group(2), 0) + int(imm, 0))})"
                else:
                    res = f"({b} {IMM[n]} {imm})"
        elif base in BIN:
            res = f"({val(ops[1])} {BIN[base]} {val(ops[2])})"
        elif base == "subf":
            res = f"({val(ops[2])} - {val(ops[1])})"
        elif n == "subfic":
            res = f"({ops[2]} - {val(ops[1])})"
        elif base in ("mr", "extsw", "fmr", "vmr", "frsp") or (base in ("clrldi",) and ops[2] in ("32",)):
            res = val(ops[1])
        elif base == "fcfid":
            res = f"int2f({val(ops[1])})"
        elif n in ("fctiwz",):
            res = f"trunc({val(ops[1])})"
        elif base in ("clrlwi", "clrldi"):
            k = (32 if base == "clrlwi" else 64) - int(ops[2])
            res = f"({val(ops[1])} & {(1 << k) - 1:#x})"
        elif base in ("slwi", "sldi"):
            res = f"({val(ops[1])} << {ops[2]})"
        elif base in ("srwi", "srawi", "sradi"):
            res = f"({val(ops[1])} >> {ops[2]})"
        elif n in ("fmadds", "fmadd"):
            res = f"({val(ops[1])} * {val(ops[2])} + {val(ops[3])})"
        elif n in ("fmsubs", "fmsub"):
            res = f"({val(ops[1])} * {val(ops[2])} - {val(ops[3])})"
        elif n in ("fnmsubs", "fnmsub"):
            res = f"({val(ops[3])} - {val(ops[1])} * {val(ops[2])})"
        elif n == "vmaddfp":
            res = f"({val(ops[1])} *v {val(ops[2])} +v {val(ops[3])})"
        elif n == "vnmsubfp":
            res = f"({val(ops[3])} -v {val(ops[1])} *v {val(ops[2])})"
        elif base in ("neg", "fneg"):
            res = f"(-{val(ops[1])})"
        elif base in ("fabs", "fsqrts", "fsqrt", "frsqrte", "fres", "vrefp", "vrsqrtefp", "extsh", "extsb", "cntlzw", "not"):
            res = f"{base}({val(ops[1])})"
        elif n in ("vspltw", "vsldoi", "vperm", "vsel", "vspltisw", "vslw", "rlwinm", "fsel", "vmrghw", "vmrglw", "nor", "andc", "divd"):
            res = f"{n}({', '.join(val(x) if x[0] in 'rfv' else x for x in ops[1:])})"
        if res is None:
            used, df = self.uses_defs(a)
            for k in sorted(used | df):
                if k in self.env and (k in used):
                    self.emit(f"{k} = {self.env.pop(k)}")
            for k in df:
                self.env.pop(k, None)
            self.emit(f"{a:05x}: {n} {o}")
            return
        if d == "r1":
            return
        self.setr(d, res, a)
        if dot:
            self.cr = getattr(self, "cr", {})
            self.cr["cr0"] = (val(d), "0", "")

    def flush_keep(self, live, n):
        for k, v in list(self.env.items()):
            if k in live and not (n == "blr" and k not in ("r3", "f1", "v2")):
                self.emit(f"{k} = {v}")
        self.env.clear()


def function(mod, start, end=None):
    if end is None:
        i = mod.funcs.index(start) if start in mod.funcs else None
        end = mod.funcs[i + 1] if i is not None and i + 1 < len(mod.funcs) else start + 0x400
    end = min(end, mod.text_end)
    return Fn(mod, start, end).run()


if __name__ == "__main__":
    mod = Module(sys.argv[1])
    for spec in sys.argv[2:]:
        s, _, e = spec.partition("-")
        s = int(s, 16)
        todo = [(f, None) for f in mod.funcs if s <= f < int(e, 16)] if e else [(s, None)]
        if e and (not todo or todo[0][0] != s):
            todo.insert(0, (s, todo[0][0] if todo else int(e, 16)))
        for f, x in todo:
            c = mod.calls.get(f, [])
            own = [f"{k:#x}" for k, v in mod.opd.items() if v == f]
            print(f"\n== fn_{f:x} {mod.names.get(f, '')} callers={[f'{x_:x}' for x_ in c[:10]]} {'opd=' + ','.join(own) if own else ''}")
            print("\n".join(function(mod, f, x)))
