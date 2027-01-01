"""Small PPC64 + VMX interpreter for running single functions of a PS3 module.

It exists to check our own reimplementations: load a module the user supplies, set up
the arguments of one function, run it, and compare memory. It is not a PS3 emulator.

Accuracy
  * integer, load/store, branch and condition-register behaviour follow the ISA;
  * single-precision scalar and vector arithmetic is rounded once (fused multiply-add
    included), with VMX denormals flushed to zero as the PPU does by default;
  * the estimate instructions (vrefp, vrsqrtefp, frsqrte, fres) are NOT the Cell's
    lookup tables. They return the correctly rounded value, or a value truncated to
    `est_bits` of mantissa when that attribute is set, so a caller can measure how
    much a result depends on them.
"""

from __future__ import annotations

import math
import struct
from fractions import Fraction

M32 = 0xFFFFFFFF
M64 = 0xFFFFFFFFFFFFFFFF
_f = struct.Struct(">f")
_I = struct.Struct(">I")
_d = struct.Struct(">d")
_Q = struct.Struct(">Q")
_4f = struct.Struct(">4f")
_4I = struct.Struct(">4I")
_H = struct.Struct(">H")
FLT_MIN = 2.0**-126


def sx(v, bits):
    m = 1 << (bits - 1)
    v &= (1 << bits) - 1
    return (v ^ m) - m


def rs(x):
    """Round a double to single precision, keeping it in a Python float."""
    try:
        return _f.unpack(_f.pack(x))[0]
    except OverflowError:
        return math.copysign(math.inf, x)


def fmas(a, c, b):
    """a*c+b rounded once to single precision."""
    try:
        r = math.fma(a, c, b)
    except (OverflowError, ValueError):
        return a * c + b
    if r == r and abs(r) != math.inf:
        q = _Q.unpack(_d.pack(r))[0]
        if (q & 0x1FFFFFFF) == 0x10000000:  # exactly on a single-precision tie
            e = Fraction(a) * Fraction(c) + Fraction(b) - Fraction(r)
            if e > 0:
                r = math.nextafter(r, math.inf)
            elif e < 0:
                r = math.nextafter(r, -math.inf)
    return rs(r)


def fl(x):
    """Flush a VMX operand or result: denormals become signed zero."""
    return math.copysign(0.0, x) if -FLT_MIN < x < FLT_MIN and x != 0.0 else x


def f2u(x):
    return _I.unpack(_f.pack(x))[0]


def mask(mb, me, n=64):
    full = (1 << n) - 1
    a = full >> mb
    b = full ^ (full >> (me + 1)) if me + 1 <= n else full
    return (a & b) if mb <= me else (a | b)


def rotl32(v, s):
    v &= M32
    return ((v << s) | (v >> (32 - s))) & M32 if s else v


def rotl64(v, s):
    return ((v << s) | (v >> (64 - s))) & M64 if s else v


class Halt(Exception):
    pass


class Cpu:
    RET = 0xFFFFFFF0

    def __init__(self, mem, stubs=None, toc=0, stack=None):
        self.m = mem  # bytearray
        self.R = [0] * 32
        self.F = [0.0] * 32
        self.V = [bytes(16)] * 32
        self.cr = [0] * 8
        self.lr = self.ctr = 0
        self.ca = 0
        self.code = {}
        self.stubs = stubs or {}  # address -> python function(cpu)
        self.toc = toc
        self.sp = stack if stack is not None else len(mem) - 0x1000
        self.est_bits = None
        self.estimates = {}
        self.count = 0
        self.limit = None

    # memory helpers -------------------------------------------------------
    def u32(self, a):
        return _I.unpack_from(self.m, a)[0]

    def w32(self, a, v):
        _I.pack_into(self.m, a, v & M32)

    def rf(self, a):
        return _f.unpack_from(self.m, a)[0]

    def wf(self, a, v):
        _f.pack_into(self.m, a, v)

    def rv(self, a, n=4):
        return struct.unpack_from(f">{n}f", self.m, a)

    def wv(self, a, v):
        struct.pack_into(f">{len(v)}f", self.m, a, *v)

    # running --------------------------------------------------------------
    def call(self, addr, gpr=(), fpr=(), vr=None, limit=None):
        """Call a function with integer args in r3.., float args in f1.., vectors {n: 4 floats}."""
        R = self.R
        R[1] = self.sp
        R[2] = self.toc
        for i, v in enumerate(gpr):
            R[3 + i] = v & M64
        for i, v in enumerate(fpr):
            self.F[1 + i] = v
        for k, v in (vr or {}).items():
            self.V[k] = _4f.pack(*v)
        self.lr = self.RET
        self.run(addr, self.RET, limit)
        return R[3]

    def run(self, pc, stop, limit=None):
        code = self.code
        stubs = self.stubs
        n = 0
        while pc != stop:
            f = code.get(pc)
            if f is None:
                if pc in stubs:
                    h = stubs[pc]

                    def f(h=h):
                        h(self)
                        return self.lr

                else:
                    f = self.decode(self.u32(pc), pc)
                code[pc] = f
            t = f()
            pc = pc + 4 if t is None else t
            n += 1
            if limit and n > limit:
                raise Halt(f"limit at {pc:#x}")
        self.count += n

    def estimate(self, kind, v):
        self.estimates[kind] = self.estimates.get(kind, 0) + 1
        if self.est_bits and v == v and abs(v) != math.inf and v:
            m, e = math.frexp(v)
            k = 1 << self.est_bits
            v = math.ldexp(math.trunc(m * k) / k, e)
        return v

    # decoder --------------------------------------------------------------
    def decode(self, w, pc):
        h = getattr(self, f"op{w >> 26}", None)
        if h is None:
            raise Halt(f"opcode {w >> 26} at {pc:#x} ({w:08x})")
        r = h(w, pc)
        if r is None:
            raise Halt(f"instruction {w:08x} at {pc:#x}")
        return r

    @staticmethod
    def fields(w):
        return (w >> 21) & 31, (w >> 16) & 31, (w >> 11) & 31

    def setcr(self, n, a, b):
        self.cr[n] = 8 if a < b else 4 if a > b else 2

    def cr0(self, v):
        v = sx(v, 64)
        self.cr[0] = 8 if v < 0 else 4 if v > 0 else 2

    def bit(self, i):
        return (self.cr[i >> 2] >> (3 - (i & 3))) & 1

    # D-form integer
    def _di(self, w):
        d, a, _ = self.fields(w)
        return d, a, sx(w, 16), w & 0xFFFF

    def op7(self, w, pc):
        d, a, s, _ = self._di(w)
        R = self.R

        def f():
            R[d] = (sx(R[a], 64) * s) & M64

        return f

    def op8(self, w, pc):
        d, a, s, _ = self._di(w)
        R = self.R

        def f():
            t = (~R[a] & M64) + (s & M64) + 1
            self.ca = t >> 64
            R[d] = t & M64

        return f

    def op10(self, w, pc):
        d, a, _, u = self._di(w)
        R = self.R
        m = M64 if d & 1 else M32

        def f():
            self.setcr(d >> 2, R[a] & m, u)

        return f

    def op11(self, w, pc):
        d, a, s, _ = self._di(w)
        R = self.R
        n = 64 if d & 1 else 32

        def f():
            self.setcr(d >> 2, sx(R[a], n), s)

        return f

    def op12(self, w, pc, rc=False):
        d, a, s, _ = self._di(w)
        R = self.R

        def f():
            t = R[a] + (s & M64)
            self.ca = t >> 64
            R[d] = t & M64
            if rc:
                self.cr0(R[d])

        return f

    def op13(self, w, pc):
        return self.op12(w, pc, True)

    def op14(self, w, pc, shift=0):
        d, a, s, _ = self._di(w)
        R = self.R
        s <<= shift
        if a == 0:
            v = s & M64

            def f():
                R[d] = v

        else:

            def f():
                R[d] = (R[a] + s) & M64

        return f

    def op15(self, w, pc):
        return self.op14(w, pc, 16)

    def _cond(self, bo, bi):
        def taken():
            if not bo & 4:
                self.ctr = (self.ctr - 1) & M64
                if ((self.ctr != 0) ^ bool(bo & 2)) is False:
                    return False
            return bool(bo & 16) or self.bit(bi) == ((bo >> 3) & 1)

        return taken

    def op16(self, w, pc):
        bo, bi, _ = self.fields(w)
        t = sx(w & 0xFFFC, 16) + (0 if w & 2 else pc)
        lk = w & 1
        c = self._cond(bo, bi)
        if bo & 4 and not bo & 16 and not lk:
            i, sh, want = bi >> 2, 3 - (bi & 3), (bo >> 3) & 1
            cr = self.cr

            def f():
                if ((cr[i] >> sh) & 1) == want:
                    return t

            return f

        def f():
            k = c()
            if lk:
                self.lr = pc + 4
            if k:
                return t

        return f

    def op17(self, w, pc):
        def f():
            h = self.stubs.get("syscall")
            if h:
                h(self)

        return f

    def op18(self, w, pc):
        t = sx(w & 0x3FFFFFC, 26) + (0 if w & 2 else pc)
        if w & 1:

            def f():
                self.lr = pc + 4
                return t

        else:

            def f():
                return t

        return f

    def op19(self, w, pc):
        d, a, b = self.fields(w)
        x = (w >> 1) & 0x3FF
        lk = w & 1
        if x in (16, 528):
            c = self._cond(d, a)

            def f():
                t = (self.lr if x == 16 else self.ctr) & ~3
                k = c()
                if lk:
                    self.lr = pc + 4
                if k:
                    return t & M32

            return f
        if x == 0:

            def f():
                self.cr[d >> 2] = self.cr[a >> 2]

            return f
        if x == 150:
            return lambda: None
        ops = {
            33: lambda p, q: 1 - (p | q),
            129: lambda p, q: p & (1 - q),
            193: lambda p, q: p ^ q,
            225: lambda p, q: 1 - (p & q),
            257: lambda p, q: p & q,
            289: lambda p, q: 1 - (p ^ q),
            417: lambda p, q: p | (1 - q),
            449: lambda p, q: p | q,
        }
        if x in ops:
            o = ops[x]

            def f():
                v = o(self.bit(a), self.bit(b))
                s = 3 - (d & 3)
                self.cr[d >> 2] = self.cr[d >> 2] & ~(1 << s) | (v << s)

            return f

    def _wr(self, a, rc, fn):
        R = self.R
        if rc:

            def f():
                R[a] = fn() & M64
                self.cr0(R[a])

        else:

            def f():
                R[a] = fn() & M64

        return f

    def op20(self, w, pc):
        s, a, sh = self.fields(w)
        R = self.R
        m = mask(32 + ((w >> 6) & 31), 32 + ((w >> 1) & 31))

        def g():
            r = rotl32(R[s], sh)
            return (r | r << 32) & m | R[a] & ~m

        return self._wr(a, w & 1, g)

    def op21(self, w, pc):
        s, a, sh = self.fields(w)
        R = self.R
        m = mask(32 + ((w >> 6) & 31), 32 + ((w >> 1) & 31))

        def g():
            r = rotl32(R[s], sh)
            return (r | r << 32) & m

        return self._wr(a, w & 1, g)

    def op23(self, w, pc):
        s, a, b = self.fields(w)
        R = self.R
        m = mask(32 + ((w >> 6) & 31), 32 + ((w >> 1) & 31))

        def g():
            r = rotl32(R[s], R[b] & 31)
            return (r | r << 32) & m

        return self._wr(a, w & 1, g)

    def _logi(self, w, o, sh, rc=0):
        s, a, _ = self.fields(w)
        R = self.R
        u = (w & 0xFFFF) << sh
        return self._wr(a, rc, lambda: o(R[s], u))

    def op24(self, w, pc):
        return self._logi(w, int.__or__, 0)

    def op25(self, w, pc):
        return self._logi(w, int.__or__, 16)

    def op26(self, w, pc):
        return self._logi(w, int.__xor__, 0)

    def op27(self, w, pc):
        return self._logi(w, int.__xor__, 16)

    def op28(self, w, pc):
        return self._logi(w, int.__and__, 0, 1)

    def op29(self, w, pc):
        return self._logi(w, int.__and__, 16, 1)

    def op30(self, w, pc):
        s, a, b = self.fields(w)
        R = self.R
        mb = ((w >> 6) & 31) | (w & 0x20)
        x = (w >> 2) & 7
        if (w >> 4) & 1:  # rldcl / rldcr
            m = mask(mb, 63) if (w >> 1) & 1 == 0 else mask(0, mb)
            return self._wr(a, w & 1, lambda: rotl64(R[s], R[b] & 63) & m)
        sh = b | ((w & 2) << 4)
        if x == 0:
            m = mask(mb, 63)
        elif x == 1:
            m = mask(0, mb)
        elif x == 2:
            m = mask(mb, 63 - sh)
        else:
            m = mask(mb, 63 - sh)
            return self._wr(a, w & 1, lambda: rotl64(R[s], sh) & m | R[a] & ~m)
        return self._wr(a, w & 1, lambda: rotl64(R[s], sh) & m)

    def op31(self, w, pc):
        d, a, b = self.fields(w)
        x = (w >> 1) & 0x3FF
        rc = w & 1
        R, F, V, m = self.R, self.F, self.V, self.m
        ea = (lambda: (R[a] + R[b]) & M32) if a else (lambda: R[b] & M32)
        y = x & 0x1FF
        ar = {
            266: lambda: R[a] + R[b],
            40: lambda: R[b] - R[a],
            235: lambda: sx(R[a], 32) * sx(R[b], 32),
            233: lambda: sx(R[a], 64) * sx(R[b], 64),
            75: lambda: (sx(R[a], 32) * sx(R[b], 32)) >> 32,
            11: lambda: ((R[a] & M32) * (R[b] & M32)) >> 32,
            73: lambda: (sx(R[a], 64) * sx(R[b], 64)) >> 64,
            9: lambda: (R[a] * R[b]) >> 64,
            104: lambda: -R[a],
            491: lambda: int(math.trunc(Fraction(sx(R[a], 32), sx(R[b], 32)))) & M32 if R[b] & M32 else 0,
            459: lambda: (R[a] & M32) // (R[b] & M32) if R[b] & M32 else 0,
            489: lambda: int(math.trunc(Fraction(sx(R[a], 64), sx(R[b], 64)))) if R[b] else 0,
            457: lambda: R[a] // R[b] if R[b] else 0,
        }
        if y in ar and x in (y, y | 512):
            return self._wr(d, rc, ar[y])

        def carry(p, q, cin):
            def g():
                t = p() + q() + cin()
                self.ca = t >> 64
                return t

            return g

        one, zero, ca = (lambda: 1), (lambda: 0), (lambda: self.ca)
        nota, ra, rb, m1 = (lambda: ~R[a] & M64), (lambda: R[a]), (lambda: R[b]), (lambda: M64)
        cy = {
            8: carry(nota, rb, one),
            10: carry(ra, rb, zero),
            136: carry(nota, rb, ca),
            138: carry(ra, rb, ca),
            200: carry(nota, zero, ca),
            202: carry(ra, zero, ca),
            232: carry(nota, m1, ca),
            234: carry(ra, m1, ca),
        }
        if y in cy:
            return self._wr(d, rc, cy[y])

        def sra(n, amt):
            def g():
                v, k = sx(R[d], n), amt()
                self.ca = 1 if v < 0 and v & ((1 << k) - 1) else 0
                return v >> k

            return g

        lg = {
            28: lambda: R[d] & R[b],
            60: lambda: R[d] & ~R[b],
            124: lambda: ~(R[d] | R[b]),
            284: lambda: ~(R[d] ^ R[b]),
            316: lambda: R[d] ^ R[b],
            412: lambda: R[d] | (~R[b] & M64),
            444: lambda: R[d] | R[b],
            476: lambda: ~(R[d] & R[b]),
            24: lambda: (R[d] << (R[b] & 63)) & M32 if not R[b] & 32 else 0,
            536: lambda: (R[d] & M32) >> (R[b] & 31) if not R[b] & 32 else 0,
            27: lambda: R[d] << (R[b] & 127) if not R[b] & 64 else 0,
            539: lambda: R[d] >> (R[b] & 127) if not R[b] & 64 else 0,
            922: lambda: sx(R[d], 16),
            954: lambda: sx(R[d], 8),
            986: lambda: sx(R[d], 32),
            26: lambda: 32 - (R[d] & M32).bit_length(),
            58: lambda: 64 - R[d].bit_length(),
            824: sra(32, lambda: b),
            792: sra(32, lambda: R[b] & 63),
            826: sra(64, lambda: b | ((w & 2) << 4)),
            827: sra(64, lambda: b | ((w & 2) << 4)),
            794: sra(64, lambda: R[b] & 127),
        }
        if x in lg:
            return self._wr(a, rc, lg[x])
        if x in (0, 32):
            n = 64 if d & 1 else 32
            mk = (1 << n) - 1
            if x == 0:
                return lambda: self.setcr(d >> 2, sx(R[a], n), sx(R[b], n))
            return lambda: self.setcr(d >> 2, R[a] & mk, R[b] & mk)
        if x == 339:  # mfspr
            spr = a | b << 5

            def f():
                R[d] = self.lr if spr == 8 else self.ctr if spr == 9 else 0

            return f
        if x == 467:

            def f():
                if a == 8:
                    self.lr = R[d]
                elif a == 9:
                    self.ctr = R[d]

            return f
        if x == 19:

            def f():
                R[d] = sum(c << (28 - 4 * i) for i, c in enumerate(self.cr))

            return f
        if x == 144:
            fx = (w >> 12) & 0xFF

            def f():
                for i in range(8):
                    if fx >> (7 - i) & 1:
                        self.cr[i] = R[d] >> (28 - 4 * i) & 15

            return f
        if x in (598, 854, 86, 54, 470, 246, 278, 982, 1014 + 10000):
            return lambda: None  # sync, eieio, cache hints
        if x == 1014:  # dcbz, 128-byte lines on the PPU

            def f():
                e = ea() & ~127
                m[e : e + 128] = bytes(128)

            return f
        ld = {23: (4, 0), 55: (4, 0), 87: (1, 0), 119: (1, 0), 279: (2, 0), 311: (2, 0), 343: (2, 1), 375: (2, 1), 21: (8, 0), 53: (8, 0), 341: (4, 1), 373: (4, 1), 20: (4, 0), 84: (8, 0)}
        st = {151: 4, 183: 4, 215: 1, 247: 1, 407: 2, 439: 2, 149: 8, 181: 8, 150: 4, 214: 8}
        if x in ld:
            n, sg = ld[x]
            up = x & 32 and x != 20

            def f():
                e = ea()
                v = int.from_bytes(m[e : e + n], "big")
                R[d] = sx(v, 8 * n) & M64 if sg else v
                if up:
                    R[a] = e

            return f
        if x in st:
            n = st[x]
            up = x & 32

            def f():
                e = ea()
                m[e : e + n] = (R[d] & ((1 << 8 * n) - 1)).to_bytes(n, "big")
                if up:
                    R[a] = e
                if x in (150, 214):
                    self.cr[0] = 2

            return f
        if x in (535, 567, 599, 631):

            def f():
                e = ea()
                F[d] = _f.unpack_from(m, e)[0] if x < 599 else _d.unpack_from(m, e)[0]
                if x & 32:
                    R[a] = e

            return f
        if x in (663, 695, 727, 759, 983):

            def f():
                e = ea()
                if x == 983:
                    m[e : e + 4] = _d.pack(F[d])[4:]
                elif x < 727:
                    _f.pack_into(m, e, rs(F[d]))
                else:
                    _d.pack_into(m, e, F[d])
                if x & 32 and x != 983:
                    R[a] = e

            return f
        if x in (103, 359):  # lvx, lvxl

            def f():
                e = ea() & ~15
                V[d] = bytes(m[e : e + 16])

            return f
        if x in (231, 487):

            def f():
                e = ea() & ~15
                m[e : e + 16] = V[d]

            return f
        if x in (71, 39, 7):  # element loads: fill the whole quadword

            def f():
                e = ea() & ~15
                V[d] = bytes(m[e : e + 16])

            return f
        if x in (199, 167, 135):
            n = {199: 4, 167: 2, 135: 1}[x]

            def f():
                e = ea() & ~(n - 1)
                o = e & 15
                m[e : e + n] = V[d][o : o + n]

            return f
        if x in (6, 38):

            def f():
                s = ea() & 15
                k = s if x == 6 else 16 - s
                V[d] = bytes(range(k, k + 16))

            return f
        if x in (519, 775, 551, 807):  # lvlx, lvrx

            def f():
                e = ea()
                o = e & 15
                e -= o
                if x in (519, 775):
                    V[d] = bytes(m[e + o : e + 16]) + bytes(o)
                else:
                    V[d] = bytes(16 - o) + bytes(m[e : e + o])

            return f
        if x in (647, 903, 679, 935):

            def f():
                e = ea()
                o = e & 15
                e -= o
                if x in (647, 903):
                    m[e + o : e + 16] = V[d][: 16 - o]
                elif o:
                    m[e : e + o] = V[d][16 - o :]

            return f

    def _mem(self, w, n, kind, up, store):
        d, a, s, _ = self._di(w)
        R, F, m = self.R, self.F, self.m
        M = (1 << 8 * n) - 1

        def f():
            e = ((R[a] if a else 0) + s) & M32
            if store:
                if kind == "i":
                    m[e : e + n] = (R[d] & M).to_bytes(n, "big")
                elif n == 4:
                    _f.pack_into(m, e, rs(F[d]))
                else:
                    _d.pack_into(m, e, F[d])
            elif kind == "i":
                R[d] = int.from_bytes(m[e : e + n], "big")
            elif kind == "a":
                R[d] = sx(int.from_bytes(m[e : e + n], "big"), 8 * n) & M64
            elif n == 4:
                F[d] = _f.unpack_from(m, e)[0]
            else:
                F[d] = _d.unpack_from(m, e)[0]
            if up:
                R[a] = e

        return f

    for _op, _n, _k, _u, _s in (
        (32, 4, "i", 0, 0), (33, 4, "i", 1, 0), (34, 1, "i", 0, 0), (35, 1, "i", 1, 0),
        (36, 4, "i", 0, 1), (37, 4, "i", 1, 1), (38, 1, "i", 0, 1), (39, 1, "i", 1, 1),
        (40, 2, "i", 0, 0), (41, 2, "i", 1, 0), (42, 2, "a", 0, 0), (43, 2, "a", 1, 0),
        (44, 2, "i", 0, 1), (45, 2, "i", 1, 1), (48, 4, "f", 0, 0), (49, 4, "f", 1, 0),
        (50, 8, "f", 0, 0), (51, 8, "f", 1, 0), (52, 4, "f", 0, 1), (53, 4, "f", 1, 1),
        (54, 8, "f", 0, 1), (55, 8, "f", 1, 1),
    ):  # fmt: skip
        locals()[f"op{_op}"] = lambda self, w, pc, a=(_n, _k, _u, _s): self._mem(w, *a)

    def op58(self, w, pc):
        t = w & 3
        w &= ~3
        return self._mem(w, 8 if t < 2 else 4, "i" if t < 2 else "a", t == 1, 0)

    def op62(self, w, pc):
        return self._mem(w & ~3, 8, "i", w & 1, 1)

    def op59(self, w, pc):
        d, a, b = self.fields(w)
        c = (w >> 6) & 31
        x = (w >> 1) & 31
        F = self.F
        g = {
            18: lambda: rs(F[a] / F[b]) if F[b] else math.copysign(math.inf, F[a]) if F[a] else math.nan,
            20: lambda: rs(F[a] - F[b]),
            21: lambda: rs(F[a] + F[b]),
            22: lambda: rs(math.sqrt(F[b])) if F[b] >= 0 else math.nan,
            24: lambda: self.estimate("fres", rs(1.0 / F[b]) if F[b] else math.copysign(math.inf, F[b])),
            25: lambda: rs(F[a] * F[c]),
            28: lambda: fmas(F[a], F[c], -F[b]),
            29: lambda: fmas(F[a], F[c], F[b]),
            30: lambda: -fmas(F[a], F[c], -F[b]),
            31: lambda: -fmas(F[a], F[c], F[b]),
        }.get(x)
        if g is None:
            return None

        def f():
            F[d] = g()

        return f

    def op63(self, w, pc):
        d, a, b = self.fields(w)
        c = (w >> 6) & 31
        x = (w >> 1) & 0x3FF
        F = self.F
        y = x & 31
        if x in (0, 32):

            def f():
                p, q = F[a], F[b]
                self.cr[d >> 2] = 1 if p != p or q != q else 8 if p < q else 4 if p > q else 2

            return f

        def toint(bits, trunc):
            lo, hi = -(1 << (bits - 1)), (1 << (bits - 1)) - 1

            def g():
                v = F[b]
                i = lo if v != v else max(lo, min(hi, math.trunc(v) if trunc else round(v))) if abs(v) != math.inf else (hi if v > 0 else lo)
                return _d.unpack(_Q.pack(i & M64 if bits == 64 else 0xFFF8000000000000 | (i & M32)))[0]

            return g

        g = {
            12: lambda: rs(F[b]),
            14: toint(32, False),
            15: toint(32, True),
            814: toint(64, False),
            815: toint(64, True),
            846: lambda: float(sx(_Q.unpack(_d.pack(F[b]))[0], 64)),
            40: lambda: -F[b],
            72: lambda: F[b],
            136: lambda: -abs(F[b]),
            264: lambda: abs(F[b]),
        }.get(x)
        if g is None and x in (38, 64, 70, 583, 711, 134):
            return lambda: None
        if g is None:
            g = {
                18: lambda: F[a] / F[b] if F[b] else math.copysign(math.inf, F[a]),
                20: lambda: F[a] - F[b],
                21: lambda: F[a] + F[b],
                22: lambda: math.sqrt(F[b]) if F[b] >= 0 else math.nan,
                23: lambda: F[c] if F[a] >= 0.0 else F[b],
                25: lambda: F[a] * F[c],
                26: lambda: self.estimate("frsqrte", 1.0 / math.sqrt(F[b]) if F[b] > 0 else math.inf),
                28: lambda: math.fma(F[a], F[c], -F[b]),
                29: lambda: math.fma(F[a], F[c], F[b]),
                30: lambda: -math.fma(F[a], F[c], -F[b]),
                31: lambda: -math.fma(F[a], F[c], F[b]),
            }.get(y)
        if g is None:
            return None

        def f():
            F[d] = g()

        return f

    # VMX --------------------------------------------------------------------
    def op4(self, w, pc):
        d, a, b = self.fields(w)
        c = (w >> 6) & 31
        V = self.V
        y = w & 63
        x = w & 0x7FF

        def lanes(fn, *src):
            def f():
                out = []
                for t in zip(*(_4f.unpack(V[s]) for s in src)):
                    r = fl(fn(*map(fl, t)))
                    out.append(r)
                V[d] = _4f.pack(*out)

            return f

        if y == 46:
            return lanes(lambda p, q, r: fmas(p, q, r), a, c, b)
        if y == 47:
            return lanes(lambda p, q, r: -fmas(p, q, -r), a, c, b)
        if y == 42:

            def f():
                V[d] = bytes((q & m) | (p & ~m & 255) for p, q, m in zip(V[a], V[b], V[c]))

            return f
        if y == 43:

            def f():
                t = V[a] + V[b]
                V[d] = bytes(t[i & 31] for i in V[c])

            return f
        if y == 44:
            s = c & 15

            def f():
                V[d] = (V[a] + V[b])[s : s + 16]

            return f

        def inv(v):
            return math.copysign(math.inf, v) if v == 0 else 1.0 / v

        fp = {
            10: (lambda p, q: rs(p + q), (a, b)),
            74: (lambda p, q: rs(p - q), (a, b)),
            266: (lambda p: self.estimate("vrefp", rs(inv(p))), (b,)),
            330: (lambda p: self.estimate("vrsqrtefp", rs(1.0 / math.sqrt(p)) if p > 0 else (math.copysign(math.inf, p) if p == 0 else math.nan)), (b,)),
            1034: (lambda p, q: max(p, q), (a, b)),
            1098: (lambda p, q: min(p, q), (a, b)),
            522: (lambda p: float(round(p)), (b,)),
            586: (lambda p: float(math.trunc(p)), (b,)),
            650: (lambda p: float(math.ceil(p)), (b,)),
            714: (lambda p: float(math.floor(p)), (b,)),
        }
        if x in fp:
            return lanes(fp[x][0], *fp[x][1])
        if x in (778, 842):  # vcfux, vcfsx

            def f():
                V[d] = _4f.pack(*(rs((sx(v, 32) if x == 842 else v) / (1 << a)) for v in _4I.unpack(V[b])))

            return f
        if x in (906, 970):
            lo, hi = (0, M32) if x == 906 else (-(1 << 31), (1 << 31) - 1)

            def f():
                V[d] = _4I.pack(*(max(lo, min(hi, math.trunc(v * (1 << a)))) & M32 if v == v else 0 for v in _4f.unpack(V[b])))

            return f
        cmpx = x & 0x3FF
        cf = {198: lambda p, q: p == q, 454: lambda p, q: p >= q, 710: lambda p, q: p > q}
        if cmpx in cf:
            o = cf[cmpx]

            def f():
                r = [o(fl(p), fl(q)) for p, q in zip(_4f.unpack(V[a]), _4f.unpack(V[b]))]
                V[d] = _4I.pack(*(M32 if t else 0 for t in r))
                if x & 0x400:
                    self.cr[6] = (8 if all(r) else 0) | (2 if not any(r) else 0)

            return f
        ci = {134: lambda p, q: p == q, 646: lambda p, q: p > q, 902: lambda p, q: sx(p, 32) > sx(q, 32)}
        if cmpx in ci:
            o = ci[cmpx]

            def f():
                r = [o(p, q) for p, q in zip(_4I.unpack(V[a]), _4I.unpack(V[b]))]
                V[d] = _4I.pack(*(M32 if t else 0 for t in r))
                if x & 0x400:
                    self.cr[6] = (8 if all(r) else 0) | (2 if not any(r) else 0)

            return f

        def big(o):
            def f():
                V[d] = (o(int.from_bytes(V[a], "big"), int.from_bytes(V[b], "big")) & ((1 << 128) - 1)).to_bytes(16, "big")

            return f

        bo = {1028: lambda p, q: p & q, 1092: lambda p, q: p & ~q, 1156: lambda p, q: p | q, 1220: lambda p, q: p ^ q, 1284: lambda p, q: ~(p | q)}
        if x in bo:
            return big(bo[x])
        iw = {
            128: lambda p, q: p + q,
            1152: lambda p, q: p - q,
            388: lambda p, q: p << (q & 31),
            644: lambda p, q: p >> (q & 31),
            900: lambda p, q: sx(p, 32) >> (q & 31),
            132: lambda p, q: rotl32(p, q & 31),
        }
        if x in iw:
            o = iw[x]

            def f():
                V[d] = _4I.pack(*(o(p, q) & M32 for p, q in zip(_4I.unpack(V[a]), _4I.unpack(V[b]))))

            return f
        if x in (524, 588, 652):  # vspltb/h/w
            n = {524: 1, 588: 2, 652: 4}[x]

            def f():
                o = (a % (16 // n)) * n
                V[d] = V[b][o : o + n] * (16 // n)

            return f
        if x in (780, 844, 908):  # vspltisb/h/w
            n = {780: 1, 844: 2, 908: 4}[x]
            v = (sx(a, 5) & ((1 << 8 * n) - 1)).to_bytes(n, "big") * (16 // n)

            def f():
                V[d] = v

            return f
        if x in (140, 396, 76, 332, 12, 268):  # merges
            n = {140: 4, 396: 4, 76: 2, 332: 2, 12: 1, 268: 1}[x]
            o = 0 if x in (140, 76, 12) else 8

            def f():
                p, q = V[a], V[b]
                V[d] = b"".join(p[i : i + n] + q[i : i + n] for i in range(o, o + 8, n))

            return f
        if x in (1540, 1604):  # mfvscr, mtvscr
            return lambda: None


def machine(prx, size=0x1000000, heap=0x200000):
    """Cpu with a loaded module at address 0, plus a bump allocator starting at `heap`."""
    mem = bytearray(size)
    mem[0 : len(prx.mem)] = prx.mem
    cpu = Cpu(mem, toc=prx.toc)
    cpu.brk = heap

    def alloc(n, align=128):
        p = (cpu.brk + align - 1) & ~(align - 1)
        cpu.brk = p + n
        return p

    cpu.alloc = alloc
    return cpu
