#!/usr/bin/env python3
"""Small PowerPC 64 + AltiVec interpreter for running single functions of a decrypted plug-in.

Own code, written from the public ISA books. Only the instructions met so far are
implemented; anything else raises with its address. Imports are replaced by Python
hooks. VMX estimate instructions return the correctly rounded value, so results can
differ from a real PPU in the last bits after the usual Newton step.

    cpu = Cpu('custom_render_plugin.prx')
    cpu.hook(0x889f8, lambda c: c.ret_f(0.5))
    cpu.call(0x2dde4, r3, r4, f=(1.0,))
"""
import math
import struct

from ppcdis import Prx

M64 = (1 << 64) - 1
M32 = 0xFFFFFFFF


def s64(x):
    return x - (1 << 64) if x >> 63 else x


def s32(x):
    x &= M32
    return x - (1 << 32) if x >> 31 else x


def sx(x, n):
    return x - (1 << n) if x >> (n - 1) else x


def tof(x):
    """Round a double to single precision, overflow to infinity."""
    try:
        return struct.unpack('>f', struct.pack('>f', x))[0]
    except OverflowError:
        return math.copysign(math.inf, x)


def fma(a, b, c):
    """IEEE fused multiply-add. Python raises where the hardware returns NaN or infinity."""
    try:
        return math.fma(a, b, c)
    except ValueError:
        return math.nan
    except OverflowError:
        return math.copysign(math.inf, math.copysign(1, a) * math.copysign(1, b))


def rotl32(x, n):
    x &= M32
    return ((x << n) | (x >> (32 - n))) & M32 if n else x


def rotl64(x, n):
    return ((x << n) | (x >> (64 - n))) & M64 if n else x


def mask64(b, e):
    """PowerPC MASK(b, e), bit 0 is the most significant bit."""
    a = M64 >> b
    z = (M64 << (63 - e)) & M64
    return a & z if b <= e else a | z


def mask32(b, e):
    a = M32 >> b
    z = (M32 << (31 - e)) & M32
    return a & z if b <= e else (a | z) & M32


RETURN = 0xFFFFFFF0


class Cpu:
    def __init__(self, prx, size=0x2000000, stack=0x1F00000):
        self.prx = Prx(prx)
        self.m = bytearray(size)
        self.m[:len(self.prx.m)] = self.prx.m
        self.r = [0] * 32
        self.f = [0.0] * 32
        self.v = [bytes(16)] * 32
        self.cr = [0] * 32
        self.lr = self.ctr = 0
        self.ca = 0
        self.pc = 0
        self.hooks = {}
        self.brk = 0x1000000
        self.stack = stack
        self.count = 0
        self.r[2] = self.prx.toc

    # memory helpers
    def u(self, a, n=4):
        a &= M32
        return int.from_bytes(self.m[a:a + n], 'big')

    def w(self, a, v, n=4):
        a &= M32
        self.m[a:a + n] = (v & ((1 << (8 * n)) - 1)).to_bytes(n, 'big')

    def rf(self, a, n=None):
        a &= M32
        if n is None:
            return struct.unpack_from('>f', self.m, a)[0]
        return struct.unpack_from('>%df' % n, self.m, a)

    def wf(self, a, *v):
        struct.pack_into('>%df' % len(v), self.m, a & M32, *v)

    def alloc(self, n, align=128):
        self.brk = (self.brk + align - 1) & -align
        a = self.brk
        self.brk += n
        return a

    # calls
    def hook(self, a, fn):
        self.hooks[a] = fn

    def ret_f(self, x):
        self.f[1] = float(x)

    def call(self, pc, *args, f=(), budget=20_000_000):
        saved = (self.lr, self.pc, self.r[1])
        self.r[1] = self.stack
        for i, a in enumerate(args):
            self.r[3 + i] = a & M64
        for i, a in enumerate(f):
            self.f[1 + i] = float(a)
        self.lr = RETURN
        self.pc = pc
        end = self.count + budget
        while self.pc != RETURN:
            h = self.hooks.get(self.pc)
            if h:
                lr = self.lr
                h(self)
                self.pc = lr & M32
                continue
            self.count += 1
            if self.count > end:
                raise TimeoutError(hex(self.pc))
            self.step()
        self.lr, self.pc, self.r[1] = saved
        return self.r[3]

    def cmp(self, bf, a, b):
        self.cr[4 * bf:4 * bf + 4] = [int(a < b), int(a > b), int(a == b), 0]

    def cond(self, bo, bi):
        if not bo & 4:
            self.ctr = (self.ctr - 1) & M64
        ctr_ok = bo & 4 or ((self.ctr & M32) != 0) != bool(bo & 2)
        return bool(ctr_ok and (bo & 16 or self.cr[bi] == (bo >> 3 & 1)))

    def bad(self, i):
        raise NotImplementedError(f'{i:08x} at {self.pc:#x} (op {i >> 26}, xo {i >> 1 & 1023})')

    def step(self):
        pc = self.pc
        i = self.u(pc)
        nx = pc + 4
        op = i >> 26
        d = i >> 21 & 31
        a = i >> 16 & 31
        b = i >> 11 & 31
        im = sx(i & 0xffff, 16)
        r = self.r
        f = self.f
        ra0 = r[a] if a else 0
        if op == 14:
            r[d] = (ra0 + im) & M64
        elif op == 15:
            r[d] = (ra0 + (im << 16)) & M64
        elif op == 18:
            t = sx(i & 0x3fffffc, 26)
            if i & 1:
                self.lr = nx
            nx = t if i & 2 else pc + t
        elif op == 16:
            t = sx(i & 0xfffc, 16)
            if i & 1:
                self.lr = nx
            if self.cond(d, a):
                nx = t if i & 2 else pc + t
        elif op == 19:
            xo = i >> 1 & 1023
            if xo in (16, 528):
                t = (self.lr if xo == 16 else self.ctr) & M32 & ~3
                if i & 1:
                    self.lr = nx
                if self.cond(d, a):
                    nx = t
            elif xo == 0:
                x, y = d >> 2, a >> 2
                self.cr[4 * x:4 * x + 4] = self.cr[4 * y:4 * y + 4]
            elif xo in (449, 257, 33, 289, 193, 225, 129, 417):
                x, y = self.cr[a], self.cr[b]
                self.cr[d] = {449: x | y, 257: x & y, 33: 1 ^ (x | y), 289: 1 ^ x ^ y, 193: x ^ y,
                              225: 1 ^ (x & y), 129: x & (1 ^ y), 417: x | (1 ^ y)}[xo]
            else:
                self.bad(i)
        elif op in (10, 11):
            l = d & 1
            if op == 11:
                self.cmp(d >> 2, s64(r[a]) if l else s32(r[a]), im)
            else:
                self.cmp(d >> 2, r[a] if l else r[a] & M32, i & 0xffff)
        elif op == 7:
            r[d] = (s64(r[a]) * im) & M64
        elif op == 8:
            x = (~r[a] & M64) + (im & M64) + 1
            r[d] = x & M64
            self.ca = x >> 64
        elif op == 12 or op == 13:
            x = r[a] + (im & M64)
            r[d] = x & M64
            self.ca = x >> 64
            if op == 13:
                self.cmp(0, s64(r[d]), 0)
        elif op == 24:
            r[a] = r[d] | (i & 0xffff)
        elif op == 25:
            r[a] = r[d] | (i & 0xffff) << 16
        elif op == 26:
            r[a] = r[d] ^ (i & 0xffff)
        elif op == 27:
            r[a] = r[d] ^ (i & 0xffff) << 16
        elif op == 28:
            r[a] = r[d] & (i & 0xffff)
            self.cmp(0, s64(r[a]), 0)
        elif op in (21, 23, 20):
            n = b if op != 23 else r[b] & 31
            x = rotl32(r[d], n)
            x |= x << 32
            mb, me = i >> 6 & 31, i >> 1 & 31
            k = mask64(mb + 32, me + 32)
            r[a] = (x & k) | (r[a] & ~k & M64 if op == 20 else 0)
            if i & 1:
                self.cmp(0, s64(r[a]), 0)
        elif op == 30:
            n = b | (i >> 1 & 1) << 5
            mb = (i >> 6 & 31) | (i & 32)
            k = i >> 2 & 7
            x = rotl64(r[d], n)
            if k == 0:
                x &= mask64(mb, 63)
            elif k == 1:
                x &= mask64(0, mb)
            elif k == 2:
                x &= mask64(mb, 63 - n)
            elif k == 3:
                q = mask64(mb, 63 - n)
                x = (x & q) | (r[a] & ~q & M64)
            else:
                self.bad(i)
            r[a] = x
            if i & 1:
                self.cmp(0, s64(x), 0)
        elif op in (32, 33, 34, 35, 40, 41, 42, 43):
            n = {16: 4, 17: 1, 20: 2, 21: 2}[op >> 1]
            ea = ra0 + im
            x = self.u(ea, n)
            r[d] = x if op < 42 else sx(x, 16) & M64
            if op & 1:
                r[a] = ea & M64
        elif op in (36, 37, 38, 39, 44, 45):
            n = {18: 4, 19: 1, 22: 2}[op >> 1]
            ea = ra0 + im
            self.w(ea, r[d], n)
            if op & 1:
                r[a] = ea & M64
        elif op in (48, 49, 50, 51):
            ea = ra0 + im
            f[d] = self.rf(ea) if op < 50 else struct.unpack_from('>d', self.m, ea & M32)[0]
            if op & 1:
                r[a] = ea & M64
        elif op in (52, 53, 54, 55):
            ea = ra0 + im
            if op < 54:
                self.wf(ea, tof(f[d]))
            else:
                struct.pack_into('>d', self.m, ea & M32, f[d])
            if op & 1:
                r[a] = ea & M64
        elif op in (58, 62):
            ea = ra0 + (im & ~3)
            x = i & 3
            if op == 58:
                r[d] = self.u(ea, 8) if x < 2 else sx(self.u(ea, 4), 32) & M64
            else:
                self.w(ea, r[d], 8)
            if x == 1:
                r[a] = ea & M64
        elif op == 31:
            self.op31(i, d, a, b, ra0)
        elif op in (59, 63):
            self.fp(i, op, d, a, b)
        elif op == 4:
            self.vmx(i, d, a, b)
        else:
            self.bad(i)
        self.pc = nx

    def op31(self, i, d, a, b, ra0):
        r, f = self.r, self.f
        xo = i >> 1 & 1023
        A, B, S = r[a], r[b], r[d]
        ea = (ra0 + B) & M32
        res = None
        if xo == 444:
            res = a, S | B
        elif xo == 28:
            res = a, S & B
        elif xo == 60:
            res = a, S & ~B & M64
        elif xo == 316:
            res = a, S ^ B
        elif xo == 124:
            res = a, ~(S | B) & M64
        elif xo == 476:
            res = a, ~(S & B) & M64
        elif xo == 986:
            res = a, s32(S) & M64
        elif xo == 922:
            res = a, sx(S & 0xffff, 16) & M64
        elif xo == 954:
            res = a, sx(S & 0xff, 8) & M64
        elif xo == 26:
            res = a, 32 - (S & M32).bit_length()
        elif xo == 24:
            res = a, ((S & M32) << (B & 63)) & M32 if B & 63 < 32 else 0
        elif xo == 536:
            res = a, (S & M32) >> (B & 63) if B & 63 < 32 else 0
        elif xo == 824:
            x = s32(S)
            self.ca = int(x < 0 and bool(x & ((1 << b) - 1)))
            res = a, (x >> b) & M64
        elif xo >> 1 == 413:
            n = b | (i >> 1 & 1) << 5
            x = s64(S)
            self.ca = int(x < 0 and bool(x & ((1 << n) - 1)))
            res = a, (x >> n) & M64
        elif xo == 266:
            res = d, (A + B) & M64
        elif xo == 40:
            res = d, (B - A) & M64
        elif xo == 104:
            res = d, -A & M64
        elif xo == 235:
            res = d, (s32(A) * s32(B)) & M64
        elif xo == 233:
            res = d, (A * B) & M64
        elif xo == 75:
            res = d, (s32(A) * s32(B) >> 32) & M64
        elif xo == 11:
            res = d, (A & M32) * (B & M32) >> 32
        elif xo == 491:
            x, y = s32(A), s32(B)
            res = d, (abs(x) // abs(y) * (1 if (x < 0) == (y < 0) else -1)) & M32 if y else 0
        elif xo == 459:
            res = d, (A & M32) // (B & M32) if B & M32 else 0
        elif xo in (8, 136, 138, 202, 234, 200, 232, 10):
            x, y, c = {8: (~A & M64, B, 1), 136: (~A & M64, B, self.ca), 138: (A, B, self.ca),
                       202: (A, 0, self.ca), 234: (A, M64, self.ca), 200: (~A & M64, 0, self.ca),
                       232: (~A & M64, M64, self.ca), 10: (A, B, 0)}[xo]
            t = x + y + c
            self.ca = t >> 64
            res = d, t & M64
        elif xo == 0:
            self.cmp(d >> 2, s64(A) if d & 1 else s32(A), s64(B) if d & 1 else s32(B))
        elif xo == 32:
            self.cmp(d >> 2, A if d & 1 else A & M32, B if d & 1 else B & M32)
        elif xo == 339:
            r[d] = self.lr if a == 8 else self.ctr if a == 9 else 0
        elif xo == 467:
            if a == 8:
                self.lr = S
            elif a == 9:
                self.ctr = S
        elif xo == 19:
            x = 0
            for c in self.cr:
                x = x << 1 | c
            r[d] = x
        elif xo == 144:
            for k in range(8):
                if i >> 12 & (128 >> k):
                    self.cr[4 * k:4 * k + 4] = [S >> (31 - 4 * k - j) & 1 for j in range(4)]
        elif xo in (23, 55):
            r[d] = self.u(ea)
            if xo & 32:
                r[a] = ea
        elif xo == 20:
            r[d] = self.u(ea)
        elif xo == 150:
            self.w(ea, S)
            self.cr[0:4] = [0, 0, 1, 0]
        elif xo == 21:
            r[d] = self.u(ea, 8)
        elif xo == 87:
            r[d] = self.u(ea, 1)
        elif xo == 279:
            r[d] = self.u(ea, 2)
        elif xo == 343:
            r[d] = sx(self.u(ea, 2), 16) & M64
        elif xo == 341:
            r[d] = s32(self.u(ea)) & M64
        elif xo == 151:
            self.w(ea, S)
        elif xo == 149:
            self.w(ea, S, 8)
        elif xo == 215:
            self.w(ea, S, 1)
        elif xo == 407:
            self.w(ea, S, 2)
        elif xo in (535, 567):
            f[d] = self.rf(ea)
            if xo & 32:
                r[a] = ea
        elif xo == 599:
            f[d] = struct.unpack_from('>d', self.m, ea)[0]
        elif xo in (663, 695):
            self.wf(ea, tof(f[d]))
            if xo & 32:
                r[a] = ea
        elif xo == 727:
            struct.pack_into('>d', self.m, ea, f[d])
        elif xo == 983:
            self.w(ea, struct.unpack('>Q', struct.pack('>d', f[d]))[0])
        elif xo in (103, 359):
            self.v[d] = bytes(self.m[ea & ~15:(ea & ~15) + 16])
        elif xo in (7, 39, 71):
            # Element loads leave the other lanes undefined; the full quadword is a valid result.
            self.v[d] = bytes(self.m[ea & ~15:(ea & ~15) + 16])
        elif xo in (231, 487):
            self.m[ea & ~15:(ea & ~15) + 16] = self.v[d]
        elif xo == 199:
            e = ea & ~3
            self.m[e:e + 4] = self.v[d][e & 15:(e & 15) + 4]
        elif xo in (519, 775):
            n = 16 - (ea & 15)
            self.v[d] = bytes(self.m[ea:ea + n]) + bytes(16 - n)
        elif xo in (551, 807):
            n = ea & 15
            self.v[d] = bytes(16 - n) + bytes(self.m[ea & ~15:(ea & ~15) + n])
        elif xo in (6, 38):
            s = ea & 15
            self.v[d] = bytes(range(s, s + 16)) if xo == 6 else bytes(range(16 - s, 32 - s))
        elif xo in (86, 54, 278, 246, 598, 854, 1014, 342, 374, 822):
            pass
        else:
            self.bad(i)
        if res:
            r[res[0]] = res[1]
            if i & 1:
                self.cmp(0, s64(res[1]), 0)

    def fp(self, i, op, d, a, b):
        f = self.f
        xo = i >> 1 & 31
        c = i >> 6 & 31
        A, B, C = f[a], f[b], f[c]
        if xo in (18, 20, 21, 25, 22, 24, 26, 28, 29, 30, 31, 23):
            if xo == 18:
                x = A / B if B else math.copysign(math.inf, A) if A else math.nan
            elif xo == 20:
                x = A - B
            elif xo == 21:
                x = A + B
            elif xo == 25:
                x = A * C
            elif xo == 22:
                x = math.sqrt(B)
            elif xo == 24:
                x = 1 / B
            elif xo == 26:
                x = 1 / math.sqrt(B) if B > 0 else math.inf
            elif xo == 23:
                f[d] = C if A >= 0 else B
                return
            else:
                x = fma(A, C, B if xo & 1 else -B)
                if xo >= 30:
                    x = -x
            f[d] = tof(x) if op == 59 else x
            return
        xo = i >> 1 & 1023
        if op != 63:
            self.bad(i)
        if xo == 72:
            f[d] = B
        elif xo == 40:
            f[d] = -B
        elif xo == 264:
            f[d] = abs(B)
        elif xo == 136:
            f[d] = -abs(B)
        elif xo == 12:
            f[d] = tof(B)
        elif xo in (0, 32):
            self.cmp(d >> 2, A, B)
            if A != A or B != B:
                self.cr[(d >> 2) * 4 + 3] = 1
        elif xo in (14, 15):
            x = math.trunc(B) if xo == 15 else round(B)
            x = max(-(1 << 31), min((1 << 31) - 1, x))
            f[d] = struct.unpack('>d', struct.pack('>Q', x & M32))[0]
        elif xo in (814, 815):
            x = math.trunc(B) if xo == 815 else round(B)
            f[d] = struct.unpack('>d', struct.pack('>q', x))[0]
        elif xo == 846:
            f[d] = float(struct.unpack('>q', struct.pack('>d', B))[0])
        elif xo in (583, 711, 70, 38, 134):
            pass
        else:
            self.bad(i)

    def vmx(self, i, d, a, b):
        v = self.v
        c = i >> 6 & 31
        A, B, C = v[a], v[b], v[c]
        fl = lambda x: struct.unpack('>4f', x)
        ui = lambda x: struct.unpack('>4I', x)
        pf = lambda x: struct.pack('>4f', *(tof(y) for y in x))
        k = i & 63
        if k >= 32:
            if k == 46:
                v[d] = pf(fma(x, z, y) for x, y, z in zip(fl(A), fl(B), fl(C)))
            elif k == 47:
                v[d] = pf(-fma(x, z, -y) for x, y, z in zip(fl(A), fl(B), fl(C)))
            elif k == 43:
                t = A + B
                v[d] = bytes(t[x & 31] for x in C)
            elif k == 42:
                v[d] = struct.pack('>4I', *((x & ~z & M32) | (y & z) for x, y, z in zip(ui(A), ui(B), ui(C))))
            elif k == 44:
                v[d] = (A + B)[c & 15:(c & 15) + 16]
            else:
                self.bad(i)
            return
        xo = i & 2047
        if xo & 63 == 6:
            self.vcmp(i, d, A, B, fl, ui)
        elif xo == 10:
            v[d] = pf(x + y for x, y in zip(fl(A), fl(B)))
        elif xo == 74:
            v[d] = pf(x - y for x, y in zip(fl(A), fl(B)))
        elif xo == 266:
            v[d] = pf(1 / y if y else math.copysign(math.inf, y) for y in fl(B))
        elif xo == 330:
            v[d] = pf(1 / math.sqrt(y) if y > 0 else math.inf if y == 0 else math.nan for y in fl(B))
        elif xo == 1034:
            v[d] = pf(max(x, y) for x, y in zip(fl(A), fl(B)))
        elif xo == 1098:
            v[d] = pf(min(x, y) for x, y in zip(fl(A), fl(B)))
        elif xo == 714:
            v[d] = pf(math.floor(y) for y in fl(B))
        elif xo == 522:
            v[d] = pf(round(y) for y in fl(B))
        elif xo in (842, 778):
            q = (struct.unpack('>4i', B) if xo == 842 else ui(B))
            v[d] = pf(y / (1 << a) for y in q)
        elif xo == 970:
            v[d] = struct.pack('>4i', *(max(-(1 << 31), min((1 << 31) - 1, math.trunc(y * (1 << a)))) for y in fl(B)))
        elif xo == 1220:
            v[d] = bytes(x ^ y for x, y in zip(A, B))
        elif xo == 1156:
            v[d] = bytes(x | y for x, y in zip(A, B))
        elif xo == 1028:
            v[d] = bytes(x & y for x, y in zip(A, B))
        elif xo == 1092:
            v[d] = bytes(x & ~y & 255 for x, y in zip(A, B))
        elif xo == 1284:
            v[d] = bytes(~(x | y) & 255 for x, y in zip(A, B))
        elif xo == 652:
            v[d] = B[4 * (a & 3):4 * (a & 3) + 4] * 4
        elif xo == 908:
            v[d] = struct.pack('>i', sx(a, 5)) * 4
        elif xo == 844:
            v[d] = struct.pack('>h', sx(a, 5)) * 8
        elif xo == 780:
            v[d] = struct.pack('>b', sx(a, 5)) * 16
        elif xo == 388:
            v[d] = struct.pack('>4I', *((x << (y & 31)) & M32 for x, y in zip(ui(A), ui(B))))
        elif xo == 644:
            v[d] = struct.pack('>4I', *(x >> (y & 31) for x, y in zip(ui(A), ui(B))))
        elif xo == 128:
            v[d] = struct.pack('>4I', *((x + y) & M32 for x, y in zip(ui(A), ui(B))))
        elif xo == 140:
            v[d] = A[0:4] + B[0:4] + A[4:8] + B[4:8]
        elif xo == 396:
            v[d] = A[8:12] + B[8:12] + A[12:16] + B[12:16]
        else:
            self.bad(i)

    def vcmp(self, i, d, A, B, fl, ui):
        rc = i >> 10 & 1
        xo = i & 1023
        if xo in (198, 454, 710, 966):
            x = zip(fl(A), fl(B))
            if xo == 198:
                t = [p == q for p, q in x]
            elif xo == 454:
                t = [p >= q for p, q in x]
            elif xo == 710:
                t = [p > q for p, q in x]
            else:
                self.bad(i)
        elif xo == 134:
            t = [p == q for p, q in zip(ui(A), ui(B))]
        else:
            self.bad(i)
        self.v[d] = struct.pack('>4I', *(M32 if p else 0 for p in t))
        if rc:
            self.cr[24:28] = [int(all(t)), 0, int(not any(t)), 0]
