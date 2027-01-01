"""Block-compiling PowerPC64 + VMX interpreter that loads several PRX modules,
links them to each other and lets Python replace every other import.

Own code, written from the public ISA manuals. Blocks are translated to Python
source on first use, which makes it roughly ten times faster than a plain
decode loop. VMX estimate instructions return correctly rounded results.
Standard library only.

    e = Emu()
    lib = e.load("qglbase.prx", 0x400000)
    mod = e.load("custom_render_plugin.prx", 0)
    e.link()
    e.hle["allocator"][0x83b2cc6f] = lambda e: e.alloc(e.r[3])
    e.call(mod.base + 0x71cc4, obj)
"""

import math
import os
import struct
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "ppu"))

M64 = (1 << 64) - 1
M32 = 0xFFFFFFFF
RET = 0x0FFFFFF0
HLE = 0x0F000000


def sx(v, n):
    return v - (1 << n) if v >> (n - 1) & 1 else v


def s64(x):
    return x - (1 << 64) if x >> 63 else x


def s32(x):
    x &= M32
    return x - (1 << 32) if x >> 31 else x


_pf, _uf = struct.Struct(">f"), struct.Struct(">I")
_4f, _4I, _4i = struct.Struct(">4f"), struct.Struct(">4I"), struct.Struct(">4i")
_d, _Q, _q = struct.Struct(">d"), struct.Struct(">Q"), struct.Struct(">q")


def sgl(x):
    try:
        return _pf.unpack(_pf.pack(x))[0]
    except OverflowError:
        return math.copysign(math.inf, x)


def p4(xs):
    try:
        return _4f.pack(*xs)
    except OverflowError:
        return _4f.pack(*(sgl(x) for x in xs))


def mask64(b, e):
    a, z = M64 >> b, (M64 << (63 - e)) & M64
    return a & z if b <= e else a | z


def fdiv(a, b):
    if b:
        return a / b
    return math.nan if a == 0 or a != a else math.copysign(math.inf, a) * math.copysign(1, b)


def d2u(x):
    return _Q.unpack(_d.pack(x))[0]


def u2d(x):
    return _d.unpack(_Q.pack(x & M64))[0]


def clampi(x, bits, rnd):
    if x != x:
        return -(1 << (bits - 1))
    if math.isinf(x):
        return (1 << (bits - 1)) - 1 if x > 0 else -(1 << (bits - 1))
    x = math.trunc(x) if rnd == 0 else round(x)
    return max(-(1 << (bits - 1)), min((1 << (bits - 1)) - 1, x))


class Module:
    def __init__(self, name, base, toc, exports, vexports, imports, vimports, size):
        self.__dict__.update(locals())


class Emu:
    def __init__(self, size=0x8000000, heap=0x1000000, stack=0x7F00000):
        self.m = bytearray(size)
        self.r = [0] * 32
        self.f = [0.0] * 32
        self.v = [bytes(16)] * 32
        self.s = [0, 0, 0, 0]  # lr, ctr, ca, vrsave
        self.cr = [0] * 32
        self.brk = heap
        self.stack = stack
        self.mods = {}
        self.hle = {}
        self.hooks = {}
        self.blocks = {}
        self.unresolved = {}
        self.count = 0
        self.names = {}
        self.r[1] = stack
        self._env = {k: v for k, v in globals().items() if not k.startswith("__")}
        self._env.update(m=self.m, r=self.r, f=self.f, v=self.v, s=self.s, cr=self.cr, E=self, math=math)
        self.nhle = 0
        self.trap_null = False
        self.trail = None  # set to a deque to record executed blocks

    # ---- memory helpers
    def u32(self, a):
        return int.from_bytes(self.m[a : a + 4], "big")

    def u16(self, a):
        return int.from_bytes(self.m[a : a + 2], "big")

    def u64(self, a):
        return int.from_bytes(self.m[a : a + 8], "big")

    def w32(self, a, v):
        self.m[a : a + 4] = (v & M32).to_bytes(4, "big")

    def f32(self, a, n=None):
        return _pf.unpack_from(self.m, a)[0] if n is None else struct.unpack_from(f">{n}f", self.m, a)

    def wf32(self, a, *v):
        struct.pack_into(f">{len(v)}f", self.m, a, *v)

    def cstr(self, a):
        return bytes(self.m[a : self.m.find(b"\0", a)]).decode("latin-1")

    def alloc(self, n, align=128):
        self.brk = (self.brk + align - 1) & -align
        a = self.brk
        self.brk += max(n, 16)
        if self.brk > self.stack - 0x100000:
            raise MemoryError("guest heap exhausted")
        return a

    def put(self, data, align=16):
        if isinstance(data, str):
            data = data.encode() + b"\0"
        a = self.alloc(len(data), align)
        self.m[a : a + len(data)] = data
        return a

    # ---- loading
    def load(self, path, base):
        data = open(path, "rb").read()
        phoff = struct.unpack_from(">Q", data, 32)[0]
        phnum = struct.unpack_from(">H", data, 56)[0]
        segs, rel, info = [], [], None
        for i in range(phnum):
            t, _fl, off, va, pa, fs, ms, _ = struct.unpack_from(">IIQQQQQQ", data, phoff + 56 * i)
            if t == 1:
                if not segs:
                    info = base + va + pa - off
                segs.append((base + va, ms))
                self.m[base + va : base + va + fs] = data[off : off + fs]
            elif t == 0x700000A4:
                rel.append((off, fs))
        for off, fs in rel:
            for o in range(off, off + fs, 24):
                roff, _u, iv, ia, rt, ptr = struct.unpack_from(">QHBBIQ", data, o)
                self._reloc(segs[ia][0] + roff, rt, ptr if iv == 0xFF else segs[iv][0] + ptr)
        u = self.u32
        name = self.cstr(info + 4)
        toc, es, ee, is_, ie = (u(info + 32 + 4 * i) for i in range(5))
        ex, vex, im, vim = {}, {}, [], []
        a = es
        while a < ee:
            n = self.m[a] or 0x1C
            nf, nv = self.u16(a + 6), self.u16(a + 8)
            lib = self.cstr(u(a + 16)) if u(a + 16) else ""
            for i in range(nf + nv):
                (ex if i < nf else vex)[(lib, u(u(a + 20) + 4 * i))] = u(u(a + 24) + 4 * i)
            a += n
        a = is_
        while a < ie:
            n = self.m[a] or 0x2C
            nf, nv = self.u16(a + 6), self.u16(a + 8)
            lib = self.cstr(u(a + 16))
            for i in range(nf):
                im.append((lib, u(u(a + 20) + 4 * i), u(a + 24) + 4 * i))
            for i in range(nv):
                vim.append((lib, u(u(a + 28) + 4 * i), u(u(a + 32) + 4 * i)))
            a += n
        mod = Module(name, base, toc, ex, vex, im, vim, max(x + y for x, y in segs) - base)
        self.mods[name] = mod
        return mod

    def _reloc(self, a, t, v):
        p = struct.pack_into
        if t == 1:
            p(">I", self.m, a, v & M32)
        elif t == 4:
            p(">H", self.m, a, v & 0xFFFF)
        elif t == 5:
            p(">H", self.m, a, v >> 16 & 0xFFFF)
        elif t == 6:
            p(">H", self.m, a, (v + 0x8000) >> 16 & 0xFFFF)
        elif t == 10:
            w = self.u32(a)
            p(">I", self.m, a, (w & ~0x3FFFFFC) | ((v - a) & 0x3FFFFFC))
        elif t == 11:
            w = self.u32(a)
            p(">I", self.m, a, (w & ~0xFFFC) | ((v - a) & 0xFFFC))
        elif t == 38:
            p(">Q", self.m, a, v)
        elif t == 44:
            p(">Q", self.m, a, (v - a) & M64)
        elif t == 57:
            p(">H", self.m, a, (self.u16(a) & 3) | (v & 0xFFFC))
        else:
            raise ValueError(t)

    def link(self):
        for mod in self.mods.values():
            for lib, nid, slot in mod.imports:
                t = next((m.exports[(lib, nid)] for m in self.mods.values() if (lib, nid) in m.exports), None)
                if t is None:
                    t = self.hle_opd(lib, nid)
                self.w32(slot, t)
            for lib, nid, tab in mod.vimports:
                v = next((m.vexports[(lib, nid)] for m in self.mods.values() if (lib, nid) in m.vexports), None)
                if v is None:
                    v = self.alloc(0x100)
                    self.names[v] = f"var {lib}:{nid:08x}"
                while self.u32(tab):
                    self._reloc(self.u32(tab + 4), self.u32(tab), v + self.u32(tab + 8))
                    tab += 12

    def hle_opd(self, lib, nid):
        code = HLE + 16 * self.nhle
        self.nhle += 1
        opd = self.alloc(8, 8)
        self.w32(opd, code)
        name = self.names.get(nid) or f"{lib}:{nid:08x}"

        def go(_e, lib=lib, nid=nid, name=name):
            fn = self.hle.get(nid) or self.hle.get(name) or self.hle.get(lib)
            if fn is None:
                self.unresolved[name] = self.unresolved.get(name, 0) + 1
                self.r[3] = 0
                return
            x = fn(self) if nid in self.hle or name in self.hle else fn(self, name)
            if x is not None:
                self.r[3] = x & M64

        self.hooks[code] = go
        return opd

    # ---- running
    def call_opd(self, opd, *args, **k):
        return self.call(self.u32(opd), *args, toc=self.u32(opd + 4), **k)

    def call(self, pc, *args, f=(), toc=None, budget=200_000_000):
        r = self.r
        keep = (list(r), list(self.f), self.s[0], self.s[1], list(self.cr))
        r[1] = (r[1] - 0x1000) & ~0xF
        if toc is None:
            toc = next(m.toc for m in self.mods.values() if m.base <= pc < m.base + m.size)
        r[2] = toc
        for i, a in enumerate(args):
            r[3 + i] = a & M64
        for i, a in enumerate(f):
            self.f[1 + i] = float(a)
        self.s[0] = RET
        end = self.count + budget
        blocks, hooks, s = self.blocks, self.hooks, self.s
        tr = self.trail
        while pc != RET:
            h = hooks.get(pc)
            if h:
                lr = s[0]
                if h(self) != "continue":
                    pc = lr & M32
                    continue
            b = blocks.get(pc)
            if b is None:
                b = blocks[pc] = self.compile(pc)
            self.pc = pc
            if tr is not None:
                tr.append((pc, self.r[1]))
            self.count += b[1]
            last, pc = pc, b[0]() & M32
            if pc < 0x100 and self.trap_null and last > 0x100:
                raise RuntimeError(f"jump to {pc:#x} from block {last:#x}")
            if self.count > end:
                raise TimeoutError(hex(pc))
        ret = (r[3], self.f[1])
        r[:] = keep[0]
        self.s[0], self.s[1] = keep[2], keep[3]
        self.f[14:] = keep[1][14:]
        self.cr[:] = keep[4]
        self.fret = ret[1]
        return ret[0]

    def backtrace(self, n=12):
        sp, out = self.r[1], [hex(self.pc), "lr=" + hex(self.s[0])]
        for _ in range(n):
            nsp = self.u64(sp) & M32
            if not nsp or nsp <= sp or nsp > len(self.m) - 32:
                break
            out.append(hex(self.u64(nsp + 16) & M32))
            sp = nsp
        return out

    def compile(self, pc):
        start, src, n = pc, [], 0
        while True:
            i = self.u32(pc)
            lines, end = self.gen(i, pc)
            src += lines
            n += 1
            pc += 4
            if end:
                break
            if pc in self.hooks or n > 200:
                src.append(f"return {pc}")
                break
        code = "def b():\n " + "\n ".join(src)
        env = self._env
        try:
            exec(compile(code, f"<{start:#x}>", "exec"), env)
        except SyntaxError:
            raise SyntaxError(code)
        return env.pop("b"), n

    # ---- translation; returns (source lines, ends block)
    def gen(self, i, pc):
        op, d, a, b = i >> 26, i >> 21 & 31, i >> 16 & 31, i >> 11 & 31
        im = sx(i & 0xFFFF, 16)
        ra0 = f"r[{a}]" if a else "0"
        M = "0xffffffffffffffff"

        def rec(x):
            return [f"_x=s64({x}); cr[0:4]=[_x<0,_x>0,_x==0,0]"]

        def cmp(bf, x, y):
            k = 4 * bf
            return [f"_x={x}; _y={y}; cr[{k}:{k + 4}]=[_x<_y,_x>_y,_x==_y,0]"]

        def ld(ea, n, upd=False, sign=0):
            o = [f"_a=({ea})&0xffffffff"]
            e = f"int.from_bytes(m[_a:_a+{n}],'big')"
            if sign:
                e = f"sx({e},{sign})&{M}"
            o.append(f"r[{d}]={e}")
            return o + ([f"r[{a}]=_a"] if upd else [])

        def st(ea, n, upd=False):
            o = [f"_a=({ea})&0xffffffff", f"m[_a:_a+{n}]=(r[{d}]&{(1 << 8 * n) - 1}).to_bytes({n},'big')"]
            return o + ([f"r[{a}]=_a"] if upd else [])

        def cond(target, lk):
            o = []
            c = []
            if not d & 4:
                o.append(f"s[1]=(s[1]-1)&{M}")
                c.append(f"(s[1]&0xffffffff){'==' if d & 2 else '!='}0")
            if not d & 16:
                c.append(f"cr[{a}]" if d & 8 else f"not cr[{a}]")
            o.append(f"_t={target}")
            if lk:
                o.append(f"s[0]={pc + 4}")
            o.append(f"return _t if {' and '.join(c)} else {pc + 4}" if c else "return _t")
            return o, True

        if op == 14:
            return [f"r[{d}]=({ra0}+{im})&{M}"], False
        if op == 15:
            return [f"r[{d}]=({ra0}+{im << 16})&{M}"], False
        if op == 18:
            t = (sx(i & 0x3FFFFFC, 26) + (0 if i & 2 else pc)) & M32
            return ([f"s[0]={pc + 4}"] if i & 1 else []) + [f"return {t}"], True
        if op == 16:
            return cond((sx(i & 0xFFFC, 16) + (0 if i & 2 else pc)) & M32, i & 1)
        if op == 19:
            xo = i >> 1 & 1023
            if xo in (16, 528):
                return cond(f"s[{0 if xo == 16 else 1}]&0xfffffffc", i & 1)
            if xo == 0:
                x, y = 4 * (d >> 2), 4 * (a >> 2)
                return [f"cr[{x}:{x + 4}]=cr[{y}:{y + 4}]"], False
            if xo == 150:
                return [], False
            e = {449: "{0} or {1}", 257: "{0} and {1}", 33: "not ({0} or {1})", 289: "bool({0})==bool({1})",
                 193: "bool({0})!=bool({1})", 225: "not ({0} and {1})", 129: "{0} and not {1}", 417: "{0} or not {1}"}[xo]
            return [f"cr[{d}]=int(bool({e.format(f'cr[{a}]', f'cr[{b}]')}))"], False
        if op == 11:
            return cmp(d >> 2, f"s64(r[{a}])" if d & 1 else f"s32(r[{a}])", im), False
        if op == 10:
            return cmp(d >> 2, f"r[{a}]" if d & 1 else f"r[{a}]&0xffffffff", i & 0xFFFF), False
        if op == 7:
            return [f"r[{d}]=(s64(r[{a}])*{im})&{M}"], False
        if op == 8:
            return [f"_x=(r[{a}]^{M})+{(im & M64) + 1}; r[{d}]=_x&{M}; s[2]=_x>>64"], False
        if op in (12, 13):
            return [f"_x=r[{a}]+{im & M64}; r[{d}]=_x&{M}; s[2]=_x>>64"] + (rec(f"r[{d}]") if op == 13 else []), False
        if op in (24, 25, 26, 27):
            k = (i & 0xFFFF) << (16 if op & 1 else 0)
            return [f"r[{a}]=r[{d}]{'|' if op < 26 else '^'}{k}"], False
        if op in (28, 29):
            return [f"r[{a}]=r[{d}]&{(i & 0xFFFF) << (16 if op == 29 else 0)}"] + rec(f"r[{a}]"), False
        if op in (20, 21, 23):
            mb, me = (i >> 6 & 31) + 32, (i >> 1 & 31) + 32
            k = mask64(mb, me)
            o = [f"_x=r[{d}]&0xffffffff; _n={b if op != 23 else f'r[{b}]&31'}",
                 "_x=((_x<<_n)|(_x>>(32-_n)))&0xffffffff; _x|=_x<<32"]
            o.append(f"r[{a}]=_x&{k}" if op != 20 else f"r[{a}]=(_x&{k})|(r[{a}]&{~k & M64})")
            return o + (rec(f"r[{a}]") if i & 1 else []), False
        if op == 30:
            n = b | (i >> 1 & 1) << 5
            mb = (i >> 6 & 31) | (i & 32)
            k = i >> 2 & 7
            o = [f"_x=r[{d}]; _n={n if k < 4 else f'r[{b}]&63'}", f"_x=((_x<<_n)|(_x>>(64-_n)))&{M}"]
            if k == 3:
                q = mask64(mb, 63 - n)
                o.append(f"r[{a}]=(_x&{q})|(r[{a}]&{~q & M64})")
            else:
                q = [mask64(mb, 63), mask64(0, mb), mask64(mb, 63 - n), 0][k] if k < 4 else (
                    mask64(mb, 63) if i >> 1 & 15 == 8 else mask64(0, mb))
                o.append(f"r[{a}]=_x&{q}")
            return o + (rec(f"r[{a}]") if i & 1 else []), False
        if 32 <= op <= 45:
            ea = f"{ra0}+{im}"
            n = {16: 4, 17: 1, 18: 4, 19: 1, 20: 2, 21: 2, 22: 2}[op >> 1]
            if op in (36, 37, 38, 39, 44, 45):
                return st(ea, n, op & 1), False
            return ld(ea, n, op & 1, 16 if op >= 42 else 0), False
        if 48 <= op <= 55:
            o = [f"_a=({ra0}+{im})&0xffffffff"]
            o.append({0: f"f[{d}]=_pf.unpack_from(m,_a)[0]", 1: f"f[{d}]=_d.unpack_from(m,_a)[0]",
                      2: f"_pf.pack_into(m,_a,sgl(f[{d}]))", 3: f"_d.pack_into(m,_a,f[{d}])"}[op - 48 >> 1])
            return o + ([f"r[{a}]=_a"] if op & 1 else []), False
        if op in (58, 62):
            k, ea = i & 3, f"{ra0}+{im & ~3}"
            if op == 62:
                return st(ea, 8, k == 1), False
            return ld(ea, 4 if k == 2 else 8, k == 1, 32 if k == 2 else 0), False
        if op == 31:
            return self.gen31(i, pc, d, a, b, ra0, rec, cmp, ld, st), False
        if op in (59, 63):
            return self.genfp(i, pc, op, d, a, b), False
        if op == 4:
            return self.genv(i, pc, d, a, b), False
        if op == 17:
            return [f"E.syscall({pc})"], False
        raise NotImplementedError(f"{i:08x} at {pc:#x}")

    def syscall(self, pc):
        self.r[3] = 0

    def gen31(self, i, pc, d, a, b, ra0, rec, cmp, ld, st):
        xo = i >> 1 & 1023
        M = "0xffffffffffffffff"
        A, B, S, ea = f"r[{a}]", f"r[{b}]", f"r[{d}]", f"{ra0}+r[{b}]"
        r = i & 1
        e = {444: f"{S}|{B}", 28: f"{S}&{B}", 60: f"{S}&({B}^{M})", 316: f"{S}^{B}", 124: f"({S}|{B})^{M}",
             476: f"({S}&{B})^{M}", 284: f"({S}^{B})^{M}", 412: f"{S}|({B}^{M})", 986: f"s32({S})&{M}",
             922: f"sx({S}&0xffff,16)&{M}", 954: f"sx({S}&0xff,8)&{M}", 26: f"32-({S}&0xffffffff).bit_length()",
             58: f"64-{S}.bit_length()",
             24: f"(({S}&0xffffffff)<<({B}&63))&0xffffffff if {B}&32==0 else 0",
             536: f"({S}&0xffffffff)>>({B}&63) if {B}&32==0 else 0",
             27: f"({S}<<({B}&127))&{M} if {B}&64==0 else 0", 539: f"{S}>>({B}&127) if {B}&64==0 else 0"}.get(xo)
        if e:
            return [f"r[{a}]={e}"] + (rec(A) if r else [])
        if xo == 824 or xo >> 1 == 413 or xo == 792 or xo == 794:
            if xo == 824:
                src, n = f"s32({S})", str(b)
            elif xo == 792:
                src, n = f"s32({S})", f"({B}&63)"
            elif xo == 794:
                src, n = f"s64({S})", f"({B}&127)"
            else:
                src, n = f"s64({S})", str(b | (i >> 1 & 1) << 5)
            return [f"_x={src}; _n={n}; s[2]=int(_x<0 and (_x&((1<<_n)-1))!=0); r[{a}]=(_x>>_n)&{M}"] + (rec(A) if r else [])
        k = xo & 511
        e = {266: f"({A}+{B})&{M}", 40: f"({B}-{A})&{M}", 104: f"(-{A})&{M}", 235: f"(s32({A})*s32({B}))&{M}",
             233: f"({A}*{B})&{M}", 75: f"((s32({A})*s32({B}))>>32)&{M}", 11: f"(({A}&0xffffffff)*({B}&0xffffffff))>>32",
             73: f"((s64({A})*s64({B}))>>64)&{M}", 9: f"({A}*{B})>>64",
             491: f"int(s32({A})/s32({B}))&0xffffffff if {B}&0xffffffff else 0",
             489: f"(lambda x,y:(abs(x)//abs(y)*(1 if (x<0)==(y<0) else -1)))(s64({A}),s64({B}))&{M} if {B} else 0",
             459: f"({A}&0xffffffff)//({B}&0xffffffff) if {B}&0xffffffff else 0",
             457: f"{A}//{B} if {B} else 0"}.get(k)
        if e and xo in (k, k + 512) and xo not in (535, 599, 663, 727):
            return [f"r[{d}]={e}"] + (rec(S) if r else [])
        c = {8: (f"({A}^{M})", B, "1"), 136: (f"({A}^{M})", B, "s[2]"), 138: (A, B, "s[2]"), 202: (A, "0", "s[2]"),
             234: (A, M, "s[2]"), 200: (f"({A}^{M})", "0", "s[2]"), 232: (f"({A}^{M})", M, "s[2]"), 10: (A, B, "0")}.get(xo)
        if c:
            return [f"_x={c[0]}+{c[1]}+{c[2]}; r[{d}]=_x&{M}; s[2]=_x>>64"] + (rec(S) if r else [])
        if xo == 0:
            return cmp(d >> 2, f"s64({A})" if d & 1 else f"s32({A})", f"s64({B})" if d & 1 else f"s32({B})")
        if xo == 32:
            return cmp(d >> 2, A if d & 1 else f"{A}&0xffffffff", B if d & 1 else f"{B}&0xffffffff")
        if xo == 339:
            return [f"r[{d}]={ {8: 's[0]', 9: 's[1]'}.get(a, '0')}"]
        if xo == 467:
            return [f"s[{a - 8}]={S}"] if a in (8, 9) else []
        if xo == 371:
            return [f"r[{d}]=E.count"]
        if xo == 19:
            return ["_x=0", "for _c in cr: _x=_x<<1|int(_c)", f"r[{d}]=_x"]
        if xo == 144:
            o = []
            for k in range(8):
                if i >> 12 & (128 >> k):
                    o.append(f"cr[{4 * k}:{4 * k + 4}]=[{','.join(f'{S}>>{31 - 4 * k - j}&1' for j in range(4))}]")
            return o
        u = xo & 32
        if xo in (23, 55, 20):
            return ld(ea, 4, u)
        if xo == 84:
            return ld(ea, 8)
        if xo in (150, 214):
            return st(ea, 4 if xo == 150 else 8) + ["cr[0:4]=[0,0,1,0]"]
        t = {21: (8, 0), 53: (8, 0), 87: (1, 0), 119: (1, 0), 279: (2, 0), 311: (2, 0), 343: (2, 16), 375: (2, 16), 341: (4, 32), 373: (4, 32)}.get(xo)
        if t:
            return ld(ea, t[0], u, t[1])
        t = {151: 4, 183: 4, 149: 8, 181: 8, 215: 1, 247: 1, 407: 2, 439: 2}.get(xo)
        if t:
            return st(ea, t, u)
        o = [f"_a=({ea})&0xffffffff"]
        if xo == 534:
            return o + [f"r[{d}]=int.from_bytes(m[_a:_a+4],'little')"]
        if xo == 662:
            return o + [f"m[_a:_a+4]=({S}&0xffffffff).to_bytes(4,'little')"]
        if xo in (535, 567, 599, 631, 663, 695, 727, 759, 983):
            o.append({535: f"f[{d}]=_pf.unpack_from(m,_a)[0]", 599: f"f[{d}]=_d.unpack_from(m,_a)[0]",
                      663: f"_pf.pack_into(m,_a,sgl(f[{d}]))", 727: f"_d.pack_into(m,_a,f[{d}])",
                      983 & ~32: f"_uf.pack_into(m,_a,d2u(f[{d}])&0xffffffff)"}[xo & ~32])
            return o + ([f"r[{a}]=_a"] if u and xo != 983 else [])
        if xo in (103, 359, 7, 39, 71):
            return o + [f"_a&=~15; v[{d}]=bytes(m[_a:_a+16])"]
        if xo in (231, 487):
            return o + [f"_a&=~15; m[_a:_a+16]=v[{d}]"]
        if xo in (199, 167, 135):
            n = {199: 4, 167: 2, 135: 1}[xo]
            return o + [f"_a&={~(n - 1)}; m[_a:_a+{n}]=v[{d}][_a&15:(_a&15)+{n}]"]
        if xo in (519, 775):
            return o + [f"_n=16-(_a&15); v[{d}]=bytes(m[_a:_a+_n])+bytes(16-_n)"]
        if xo in (551, 807):
            return o + [f"_n=_a&15; v[{d}]=bytes(16-_n)+bytes(m[_a-_n:_a])"]
        if xo in (647, 903):
            return o + [f"_n=16-(_a&15); m[_a:_a+_n]=v[{d}][:_n]"]
        if xo in (679, 935):
            return o + [f"_n=_a&15; m[_a-_n:_a]=v[{d}][16-_n:]"]
        if xo in (6, 38):
            return o + [f"_n=_a&15; v[{d}]=bytes(range({'_n,_n+16' if xo == 6 else '16-_n,32-_n'}))"]
        if xo == 1014:
            return o + ["_a&=~127; m[_a:_a+128]=bytes(128)"]
        if xo in (86, 54, 278, 246, 598, 854, 342, 374, 822, 982, 4, 68):
            return []
        raise NotImplementedError(f"{i:08x} at {pc:#x} xo {xo}")

    def genfp(self, i, pc, op, d, a, b):
        xo, c = i >> 1 & 31, i >> 6 & 31
        A, B, C = f"f[{a}]", f"f[{b}]", f"f[{c}]"
        e = {18: f"fdiv({A},{B})", 20: f"{A}-{B}", 21: f"{A}+{B}", 25: f"{A}*{C}", 22: f"math.sqrt({B}) if {B}>=0 else math.nan",
             24: f"fdiv(1.0,{B})", 26: f"1/math.sqrt({B}) if {B}>0 else math.inf", 28: f"math.fma({A},{C},-{B})",
             29: f"math.fma({A},{C},{B})", 30: f"-math.fma({A},{C},-{B})", 31: f"-math.fma({A},{C},{B})"}.get(xo)
        if e:
            return [f"f[{d}]=sgl({e})" if op == 59 else f"f[{d}]={e}"]
        if xo == 23 and op == 63:
            return [f"f[{d}]={C} if {A}>=0 else {B}"]
        xo = i >> 1 & 1023
        if op == 59 and xo == 846:
            return [f"f[{d}]=sgl(float(_q.unpack(_d.pack({B}))[0]))"]
        if xo in (0, 32):
            k = 4 * (d >> 2)
            return [f"_x={A}; _y={B}; cr[{k}:{k + 4}]=[_x<_y,_x>_y,_x==_y,_x!=_x or _y!=_y]"]
        e = {72: B, 40: f"-{B}", 264: f"abs({B})", 136: f"-abs({B})", 12: f"sgl({B})",
             14: f"u2d(clampi({B},32,1)&0xffffffff)", 15: f"u2d(clampi({B},32,0)&0xffffffff)",
             814: f"u2d(clampi({B},64,1))", 815: f"u2d(clampi({B},64,0))",
             846: f"float(_q.unpack(_d.pack({B}))[0])", 583: "0.0"}.get(xo)
        if e:
            return [f"f[{d}]={e}"]
        if xo in (711, 70, 38, 134):
            return []
        raise NotImplementedError(f"{i:08x} at {pc:#x} fp xo {xo}")

    def genv(self, i, pc, d, a, b):
        c, k, xo = i >> 6 & 31, i & 63, i & 2047
        A, B, C = f"v[{a}]", f"v[{b}]", f"v[{c}]"
        D = f"v[{d}]"
        F = lambda e: [f"{D}=p4([{e} for x,y in zip(_4f.unpack({A}),_4f.unpack({B}))])"]
        I = lambda e: [f"{D}=_4I.pack(*[({e})&0xffffffff for x,y in zip(_4I.unpack({A}),_4I.unpack({B}))])"]
        N = lambda e: [f"{D}=(({e})&(1<<128)-1).to_bytes(16,'big')"]
        iA, iB = f"int.from_bytes({A},'big')", f"int.from_bytes({B},'big')"
        if k >= 32:
            if k == 46:
                return [f"{D}=p4([math.fma(x,z,y) for x,y,z in zip(_4f.unpack({A}),_4f.unpack({B}),_4f.unpack({C}))])"]
            if k == 47:
                return [f"{D}=p4([-math.fma(x,z,-y) for x,y,z in zip(_4f.unpack({A}),_4f.unpack({B}),_4f.unpack({C}))])"]
            if k == 43:
                return [f"_x={A}+{B}; {D}=bytes([_x[q&31] for q in {C}])"]
            if k == 42:
                return [f"_x=int.from_bytes({C},'big')"] + N(f"({iA}&~_x)|({iB}&_x)")
            if k == 44:
                return [f"{D}=({A}+{B})[{c & 15}:{(c & 15) + 16}]"]
            raise NotImplementedError(f"{i:08x} at {pc:#x} va {k}")
        if k == 6:
            x = xo & 1023
            t = {198: ("f", "=="), 454: ("f", ">="), 710: ("f", ">"), 134: ("I", "=="), 646: ("I", ">"), 902: ("i", ">")}[x]
            u = {"f": "_4f", "I": "_4I", "i": "_4i"}[t[0]]
            o = [f"_x=[x{t[1]}y for x,y in zip({u}.unpack({A}),{u}.unpack({B}))]; {D}=_4I.pack(*[0xffffffff if q else 0 for q in _x])"]
            return o + (["cr[24:28]=[all(_x),0,not any(_x),0]"] if i >> 10 & 1 else [])
        sp = {652: f"{B}[{4 * (a & 3)}:{4 * (a & 3) + 4}]*4", 588: f"{B}[{2 * (a & 7)}:{2 * (a & 7) + 2}]*8",
              524: f"{B}[{a & 15}:{(a & 15) + 1}]*16",
              908: repr(struct.pack(">i", sx(a, 5)) * 4), 844: repr(struct.pack(">h", sx(a, 5)) * 8),
              780: repr(struct.pack(">b", sx(a, 5)) * 16),
              140: f"{A}[0:4]+{B}[0:4]+{A}[4:8]+{B}[4:8]", 396: f"{A}[8:12]+{B}[8:12]+{A}[12:16]+{B}[12:16]",
              12: f"bytes(q for p in zip({A}[:8],{B}[:8]) for q in p)", 268: f"bytes(q for p in zip({A}[8:],{B}[8:]) for q in p)",
              76: f"b''.join({A}[q:q+2]+{B}[q:q+2] for q in (0,2,4,6))", 332: f"b''.join({A}[q:q+2]+{B}[q:q+2] for q in (8,10,12,14))",
              78: f"b''.join(({A}+{B})[q+2:q+4] for q in range(0,32,4))", 14: f"({A}+{B})[1::2]"}.get(xo)
        if sp:
            return [f"{D}={sp}"]
        if xo == 10:
            return F("x+y")
        if xo == 74:
            return F("x-y")
        if xo == 1034:
            return F("max(x,y)")
        if xo == 1098:
            return F("min(x,y)")
        e = {266: "fdiv(1.0,y)", 330: "1/math.sqrt(y) if y>0 else math.inf", 714: "float(math.floor(y))", 522: "float(round(y))",
             586: "float(math.trunc(y))", 650: "float(math.ceil(y))", 394: "2.0**y", 458: "math.log2(y) if y>0 else -math.inf"}.get(xo)
        if e:
            return [f"{D}=p4([{e} for y in _4f.unpack({B})])"]
        if xo in (842, 778):
            return [f"{D}=p4([q/{1 << a} for q in {'_4i' if xo == 842 else '_4I'}.unpack({B})])"]
        if xo == 970:
            return [f"{D}=_4i.pack(*[clampi(q*{1 << a},32,0) for q in _4f.unpack({B})])"]
        if xo == 906:
            return [f"{D}=_4I.pack(*[max(0,min(0xffffffff,int(q*{1 << a}))) for q in _4f.unpack({B})])"]
        e = {1220: f"{iA}^{iB}", 1156: f"{iA}|{iB}", 1028: f"{iA}&{iB}", 1092: f"{iA}&~{iB}", 1284: f"~({iA}|{iB})",
             1036: f"{iA}<<({B}[15]&0x78)", 1100: f"{iA}>>({B}[15]&0x78)", 452: f"{iA}<<({B}[15]&7)", 708: f"{iA}>>({B}[15]&7)"}.get(xo)
        if e:
            return N(e)
        e = {388: "x<<(y&31)", 644: "x>>(y&31)", 900: "s32(x)>>(y&31)", 128: "x+y", 1152: "x-y", 130: "max(x,y)", 642: "min(x,y)",
             386: "max(s32(x),s32(y))", 898: "min(s32(x),s32(y))", 132: "(x<<(y&31))|(x>>(32-(y&31)))"}.get(xo)
        if e:
            return I(e)
        if xo in (1540, 1604):
            return [] if xo == 1604 else [f"{D}=bytes(16)"]
        raise NotImplementedError(f"{i:08x} at {pc:#x} vx {xo}")
