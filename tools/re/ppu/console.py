"""Puts the user's own decrypted modules into one interpreter so single functions of
custom_render_plugin can be called from Python.

    con = Console("custom_render_plugin.prx", vsh="vsh.elf", qgl="qglbase.prx")
    con.cpu.call(0x4BED0, [lines_object])

* `vsh` supplies the real C library (sin, cos, tan, pow, exp, modf, ...). Without it the
  few functions needed by the cloth fall back to the host's correctly rounded ones.
* `qgl` links the real graphics base library, for its matrix functions and menu fields.
* Every import without a handler is recorded in `con.log` and returns 0.
"""

from __future__ import annotations

import math
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ppcemu  # noqa: E402
import prx  # noqa: E402

QGL_BASE = 0x400000
ALLOC = ("allocator:83b2cc6f", "allocator:ed3da02b", "qgl_base:ad4384f2")
FREE = ("allocator:d84b3689", "qgl_base:addb8a27")


class SystemLibrary:
    """The console's C library, which lives in the system executable vsh.elf."""

    def __init__(self, path):
        d = open(path, "rb").read()
        off, n = struct.unpack_from(">Q", d, 32)[0], struct.unpack_from(">H", d, 56)[0]
        self.mem = mem = bytearray(0x900000)
        spans = []
        for i in range(n):
            t, _, o, va, _, fs, _, _ = struct.unpack_from(">IIQQQQQQ", d, off + 56 * i)
            if t == 1 and fs:
                mem[va : va + fs] = d[o : o + fs]
                spans.append((va, va + fs))
        self.cpu = ppcemu.Cpu(mem)
        self.funcs = {}
        u32 = lambda a: struct.unpack_from(">I", mem, a)[0]
        ok = lambda a: any(s <= a < e for s, e in spans)
        for s, e in spans:
            a = s
            while a < e - 0x1C:
                if mem[a] == 0x1C and mem[a + 1] == 0:
                    nf = struct.unpack_from(">H", mem, a + 6)[0]
                    name, nids, ptrs = struct.unpack_from(">3I", mem, a + 16)
                    if 0 < nf < 4000 and ok(name) and ok(nids) and ok(ptrs) and mem[name : name + 5] == b"stdc\0":
                        self.funcs = {u32(nids + 4 * i): u32(ptrs + 4 * i) for i in range(nf)}
                a += 4

    def call(self, nid, gpr=(), fpr=()):
        opd = self.funcs[nid]
        code, toc = struct.unpack_from(">2I", self.mem, opd)
        self.cpu.toc = toc
        self.cpu.call(code, gpr, fpr)
        return self.cpu.F[1]


class Console:
    SIN, TAN, POW, POWI, EXP, MODF = 0xB5E28191, 0x9379E36E, 0x38E69F09, 0x4DDB926B, 0xFCF08193, 0xA713F8CF

    def __init__(self, module, vsh=None, qgl=None, est_bits=None):
        self.prx = prx.load(module)
        self.cpu = c = ppcemu.machine(self.prx, heap=0x600000)
        c.est_bits = est_bits
        self.log = []
        self.libc = SystemLibrary(vsh) if vsh else None
        self.cache = {}
        self.names = {v: k for k, v in self.prx.stubs.items()}
        for a, n in self.prx.stubs.items():
            c.stubs[a] = lambda c, n=n: self._unknown(n)
        self.on("stdc:831d70a5", self._memcpy)
        self.on("stdc:5909e3c4", self._memset)
        self.on("stdc:2f45d39c", lambda c: c.R.__setitem__(3, c.m.index(0, c.R[3]) - c.R[3]))
        self.on("stdc:c3e14cbe", self._memcmp)
        self.on("stdc:b5e28191", lambda c: self._f1(self.sin(c.F[1], c.R[4] & 3)))
        if self.libc:
            for nid in (self.TAN, self.POW, self.EXP):
                self.on(f"stdc:{nid:08x}", lambda c, n=nid: self._f1(self.libc.call(n, [], c.F[1:4])))
            self.on(f"stdc:{self.POWI:08x}", lambda c: self._f1(self.libc.call(self.POW, [], c.F[1:3])))
        self.on(f"stdc:{self.MODF:08x}", self._modf)
        for n in ALLOC:
            self.on(n, lambda c: c.R.__setitem__(3, c.alloc(c.R[3] & 0xFFFFFFFF)))
        for n in FREE:
            self.on(n, lambda c: None)
        if qgl:
            self._link(qgl)

    def _link(self, path):
        c = self.cpu
        g = self.qgl = prx.load(path, base=QGL_BASE)
        end = max(s.vaddr + s.memsz for s in g.segs)
        c.m[QGL_BASE:end] = g.mem[QGL_BASE:end]
        lib = next(x for x in g.exports if x.name == "qgl_base")
        for nid, opd in lib.funcs.items():
            code, toc = struct.unpack_from(">2I", c.m, opd)
            n = f"qgl_base:{nid:08x}"
            if n in self.names and n not in ALLOC + FREE:
                c.stubs[self.names[n]] = lambda c, a=code, t=toc: self.invoke(a, t)
        for a, n in g.stubs.items():
            handler = c.stubs.get(self.names.get(n))
            c.stubs[a] = handler if handler and n.startswith("stdc:") else lambda c, n=n: self._unknown("qgl>" + n)
        for im in self.prx.imports:  # imported variables are patched straight into the code
            if im.name == "qgl_base":
                for nid, slot in im.vars.items():
                    p = c.u32(slot)
                    while c.u32(p):
                        t, where, add = struct.unpack_from(">3I", c.m, p)
                        prx._apply(c.m, where, t, lib.vars[nid] + add)
                        p += 12
        self.qglvars = lib.vars

    def invoke(self, code, toc):
        """Call across modules from inside a running function."""
        c = self.cpu
        r2, lr = c.R[2], c.lr
        c.R[2], c.lr = toc, c.RET
        c.run(code, c.RET)
        c.R[2], c.lr = r2, lr

    def on(self, name, fn):
        if name in self.names:
            self.cpu.stubs[self.names[name]] = fn
            self.cpu.code.pop(self.names[name], None)

    def hook(self, addr, fn):
        """Replace the function at `addr`."""
        self.cpu.stubs[addr] = fn
        self.cpu.code.pop(addr, None)

        def jump(h=fn):
            h(self.cpu)
            return self.cpu.lr

        self.cpu.code[addr] = jump

    def _unknown(self, n):
        c = self.cpu
        self.log.append((n, [x & 0xFFFFFFFF for x in c.R[3:11]], c.F[1:7]))
        c.R[3] = 0

    def _f1(self, v):
        self.cpu.F[1] = v

    @staticmethod
    def _memcpy(c):
        d, s, n = (x & 0xFFFFFFFF for x in c.R[3:6])
        c.m[d : d + n] = c.m[s : s + n]

    @staticmethod
    def _memset(c):
        d, v, n = (x & 0xFFFFFFFF for x in c.R[3:6])
        c.m[d : d + n] = bytes([v & 255]) * n

    @staticmethod
    def _memcmp(c):
        a, b, n = (x & 0xFFFFFFFF for x in c.R[3:6])
        p, q = c.m[a : a + n], c.m[b : b + n]
        c.R[3] = (p > q) - (p < q) & 0xFFFFFFFFFFFFFFFF

    @staticmethod
    def _modf(c):
        frac, whole = math.modf(c.F[1])
        struct.pack_into(">d", c.m, c.R[4] & 0xFFFFFFFF, whole)
        c.F[1] = frac

    def sin(self, x, quadrant=0):
        k = (x, quadrant)
        if k not in self.cache:
            if self.libc:
                v = self.libc.call(self.SIN, [0, quadrant], [x])
            else:
                v = ppcemu.rs(math.cos(x) if quadrant else math.sin(x))
            self.cache[k] = v
        return self.cache[k]
