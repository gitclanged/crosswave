"""Checks the formulas in docs/reverse-engineering/render-inputs.md by calling the
console's own functions in the interpreter and comparing with our version.

    python -I inputcheck.py custom_render_plugin.prx vsh.elf qglbase.prx [CHECK ...]

Every check prints the largest difference. Nothing from the modules is stored.
"""

from __future__ import annotations

import math
import os
import random
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from console import QGL_BASE, Console  # noqa: E402
from ppcemu import fmas, rs  # noqa: E402

rnd = random.Random(1)
worst = {}


def report(name, pairs, unit=""):
    pairs = list(pairs)
    m = max((abs(a - b) for a, b in pairs), default=0.0)
    n = sum(a != b for a, b in pairs)
    print(f"{name:<34} {len(pairs):>6} values, {n:>5} not identical, max difference {m:.3g}{unit}")
    worst[name] = m


def smooth(a, b, x):
    t = min(max((x - a) / (b - a), 0.0), 1.0)
    return t * t * (3 - 2 * t)


def matmul(a, b):
    """Column-major 4x4 product, a applied after b."""
    return [[sum(a[k][r] * b[c][k] for k in range(4)) for r in range(4)] for c in range(4)]


def rotation(axis, deg):
    n = math.sqrt(sum(c * c for c in axis))
    x, y, z = (c / n for c in axis)
    c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
    t = 1 - c
    return [
        [t * x * x + c, t * x * y + s * z, t * x * z - s * y, 0.0],
        [t * x * y - s * z, t * y * y + c, t * y * z + s * x, 0.0],
        [t * x * z + s * y, t * y * z - s * x, t * z * z + c, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]


def projection(fov, aspect, near, far):
    f = 1 / math.tan(fov / 2)
    return [[f / aspect, 0, 0, 0], [0, f, 0, 0], [0, 0, (far + near) / (near - far), -1],
            [0, 0, 2 * far * near / (near - far), 0]]  # fmt: skip


def patched(c, hi, lo):
    """Address formed by a lis at `hi` and a D-form access at `lo` after linking."""
    low = c.u32(lo) & 0xFFFF
    return ((c.u32(hi) & 0xFFFF) << 16) + low - (low & 0x8000) * 2


def mat(c, a):
    v = c.rv(a, 16)
    return [list(v[i : i + 4]) for i in range(0, 16, 4)]


def flat(m):
    return [x for r in m for x in r]


# where each LINE1 setting lands: menu field number -> (key, offset in the lines object)
LINES_FIELDS = {
    0: ("STATE", 0x270), 1: ("SHADER", 0x2B8), 2: ("DAMPING", 0x274), 3: ("LENGTH", 0x278), 4: ("TENSION", 0x27C),
    5: ("SPACING", 0x280), 6: ("THINNESS", 0x284), 7: ("BRIGHTNESS", 0x288), 8: ("MIPMAP BIAS", 0x29C),
    9: ("FRESNEL", 0x28C), 10: ("FALLOFF", 0x290), 11: ("TIMESTEP", 0x294), 12: ("PERTURBATION", 0x298),
    20: ("END X", 0x2A0), 21: ("END Y", 0x2A4), 22: ("END Z", 0x2A8),
}  # fmt: skip
LATTICE_FIELDS = {
    23: ("FFD SCALE1 X", 0x60), 24: ("FFD SCALE1 Y", 0x64), 25: ("FFD SCALE1 Z", 0x68), 26: ("FFD SCALE2 X", 0x70),
    27: ("FFD SCALE2 Y", 0x74), 28: ("FFD SCALE2 Z", 0x78), 29: ("FFD OFFSET X", 0x80), 30: ("FFD OFFSET Y", 0x84),
    31: ("FFD OFFSET Z", 0x88), 32: ("FFD PARAM 1", 0xAC),
}  # fmt: skip


class Scene:
    """Fake application objects around one `lines` object."""

    def __init__(self, con):
        self.con, c = con, con.cpu
        self.c = c
        self.app = c.alloc(0x1000)
        self.ctl = self.app + 0x80
        self.lines, self.lat = self.ctl + 0x320, c.alloc(0x200)
        assert self.lines == self.app + 0x3A0
        self.menu = c.alloc(0x1000)
        self.parent = c.alloc(0x40)
        self.holder = c.alloc(0x40)
        c.w32(self.menu + 0xDE0, self.holder)
        c.w32(self.holder, self.app)
        c.w32(self.app + 0x3A0, self.lines)

    def ctx(self):
        """Graphics context with empty projection and model-view stacks."""
        c = self.c
        if hasattr(self, "_ctx"):
            return self._ctx
        g = self._ctx = c.alloc(0x4000)
        c.w32(patched(c, 0x50CD0, 0x50CE8), g)
        # both stacks live inside the context: model-view at +0x48, projection at +0x60
        for off, ptr in ((0x48, 0x38), (0x60, 0x34)):
            a = c.alloc(0x90 * 8)
            c.w32(g + off + 4, a)
            c.w32(g + ptr, g + off)
        return g


def check_settings(con):
    """LINE1 bridge 0x29cc8: key table, world matrix."""
    s, c = Scene(con), con.cpu
    c.w32(s.app + 0x3A0, 0)
    lines = c.alloc(0x400)
    c.w32(s.app + 0x3A0, lines)
    c.w32(lines, s.lat)
    want = {}
    for k in range(35):
        v = rs(rnd.uniform(0.1, 3.0))
        if k in (0, 1, 33, 34):
            c.w32(s.menu + 0xF8 + 0x60 * k, 1)
            v = 1
        else:
            c.wf(s.menu + 0xF8 + 0x60 * k, v)
        want[k] = v
        c.m[s.menu + 0xF0 + 0x60 * k] = k == 6 or k >= 13
    c.w32(s.lat + 0xC, 1)
    con.hook(0x4BAD0, lambda c: None)
    con.hook(0x480EC, lambda c: None)
    c.call(0x29CC8, [s.menu], limit=200000)
    got = []
    for table, base in ((LINES_FIELDS, lines), (LATTICE_FIELDS, s.lat)):
        for k, (_, off) in table.items():
            got.append((c.u32(base + off) if k in (0, 1) else c.rf(base + off), want[k]))
    report("LINE1 key -> field", got)
    w = mat(c, lines + 0x1F0)
    r = rotation([want[16], want[17], want[18]], want[19])
    r[3] = [want[13], want[14], want[15], 1.0]
    report("world matrix", zip(flat(w), flat(r)))
    pairs = []
    for _ in range(40):
        for k in range(13, 20):
            v = rs(rnd.uniform(-60, 60) if k == 19 else rnd.uniform(-9, 9))
            c.wf(s.menu + 0xF8 + 0x60 * k, v)
            want[k] = v
            c.m[s.menu + 0xF0 + 0x60 * k] = 1
        c.call(0x29CC8, [s.menu], limit=200000)
        r = rotation([want[16], want[17], want[18]], want[19])
        r[3] = [want[13], want[14], want[15], 1.0]
        pairs += zip(flat(mat(c, lines + 0x1F0)), flat(r))
    report("world matrix, 40 random", pairs)


def check_camera(con):
    """Camera 0x24a68 / 0x255a4 and the combined matrix of the surface job (0x50cd0)."""
    s, c = Scene(con), con.cpu
    g = s.ctx()
    cam = c.alloc(0x100)
    c.call(0x24A68, [cam], limit=100000)
    print("  eye", c.rv(cam + 0x30), "target", c.rv(cam + 0x40), "up", c.rv(cam + 0x50),
          "near/far/fov", c.rf(cam + 0x18), c.rf(cam + 0x1C), c.rf(cam + 0x20))  # fmt: skip
    pairs = []
    for aspect in (16 / 9, 4 / 3):
        c.wf(cam + 0x14, aspect)
        for off in (0x48, 0x60):
            c.w32(g + off + 0x10, 0)
        c.call(0x255A4, [cam, 0], limit=200000)
        p = mat(c, c.u32(g + 0x60 + 4) + 0x90 * (c.u32(g + 0x60 + 0x10) - 1))
        v = mat(c, c.u32(g + 0x48 + 4) + 0x90 * (c.u32(g + 0x48 + 0x10) - 1))
        fov = c.rf(cam + 0x20)
        pairs += zip(flat(p), flat(projection(fov, aspect, 0.1, 1000.0)))
        view = [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0], [0, 0, -2, 1]]
        pairs += zip(flat(v), flat(view))
    report("projection and view", pairs)
    world = rotation([0.3, -0.5, 0.8], 35.0)  # any pose will do
    world[3] = [2.0, 1.5, -5.0, 1.0]
    c.wv(s.lines + 0x1F0, flat(world))
    c.call(0x50CD0, [s.lines], limit=100000)
    report("combined = P * V * W", zip(flat(mat(c, s.lines + 0x230)), flat(matmul(matmul(p, v), world))))


def check_background(con):
    """Uniforms of the back_colours programs (0x52ad8)."""
    s, c = Scene(con), con.cpu
    s.ctx()
    got = {}
    con.hook(0x48CC0, lambda c: got.__setitem__((c.R[3] & 0xFFFFFFFF) - prog, c.F[1]))
    tex = {}
    con.hook(0x3D064, lambda c: tex.__setitem__(len(tex), c.R[4] & 0xFFFFFFFF))
    con.hook(0x3E0A4, lambda c: None)
    prog = c.alloc(0x200)
    o = s.ctl
    for n in range(3):
        c.w32(o + 0x14 + 4 * n, prog)
    for name in con.names:
        if name.startswith("qgl_base"):
            con.on(name, lambda c: None)
    pairs, mid, tx = [], [], []
    for i in range(300):
        sh = i % 2
        t, month = rs(rnd.random()), rs(rnd.uniform(0, 11.999))
        nb, bias, spread = rs(rnd.random()), rs(rnd.random()), rs(rnd.uniform(0, 3))
        h = sorted(rs(rnd.uniform(0, 24) / 24) for _ in range(4))
        c.w32(o + 0x1C8, sh)
        for off, v in ((0x1D0, t), (0x1D4, month), (0x1E0, 1.25), (0x1E4, 0.5), (0x2D4, nb), (0x2D8, bias),
                       (0x2DC, h[0]), (0x2E0, h[1]), (0x2E4, h[2]), (0x2E8, h[3]), (0x2EC, spread)):  # fmt: skip
            c.wf(o + off, v)
        tex.clear()
        c.call(0x52AD8, [o], [0.75], limit=100000)
        herm = spread * (t * (1 - t) ** 2 - t * t * (1 - t)) + t * t * (3 - 2 * t)
        day = 2400 * herm if sh == 0 else 41.6666679 * t
        nt = (t + 0.5) % 1 * (2400 if sh == 0 else 1)
        mask = smooth(h[0], h[1], t) * (1 - smooth(h[2], h[3], t))
        pairs += [(got[0x2C], day), (got[0x40], nt)]
        mid += [(got[0x54], 30 * (month % 1)), (got[0xA4], 1 + nb * (mask - 1)), (got[0xB8], bias), (got[0x68], 0.75),
                (got[0x7C], 1.25), (got[0x90], 0.5)]  # fmt: skip
        m = int(month)
        tx += zip([tex[k] - o for k in range(4)], [0x408 + 4 * m, 0x408 + 4 * ((m + 1) % 12), 0x2F0 + 4 * m, 0x2F0 + 4 * ((m + 1) % 12)])
    report("background day/night time", pairs)
    report("background month, blend, bias", mid)
    report("month texture choice", tx)


def check_fades(con):
    """Tint blender 0x5334c (smoothstep and exponential) and its start 0x4fb8c."""
    c = con.cpu
    o = c.alloc(0x40)
    for mode in (1, 2):
        c.wf(o, 0.3)
        c.w32(o + 0x1C, mode)
        c.call(0x4FB8C, [o], [0.9, 2.0])
        pairs, t = [], 0.0
        for _ in range(90):
            c.call(0x5334C, [o], [0.05], limit=10000)
            t = min(t + 0.05, 9)
            if mode == 1:
                w = smooth(0, 2, t)
            else:
                w = 1 - math.exp(-10 * t / 2)
            pairs.append((c.rf(o), 0.3 + 0.6 * w))
            if c.m[o + 0x18]:
                break
        print(f"  mode {mode}: finished after {t:.2f} s of a 2 s fade")
        report(f"tint fade mode {mode}", pairs)


def check_menu(con):
    """Setting transition 0x1e8c8 in its three blend modes."""
    c = con.cpu
    var = patched(c, 0x1E8F8, 0x1E900)
    print(f"  blend mode variable {var - QGL_BASE:#x} default {c.u32(var)}, rate default {c.rf(patched(c, 0x1EA08, 0x1EA0C))!r}")
    o, vt, fn = c.alloc(0x80), c.alloc(0x40), c.alloc(16)
    c.w32(o, vt)
    c.w32(vt + 0xC, fn)
    c.w32(fn, 0x88000 & 0xFFFFFF or 4)
    con.hook(c.u32(fn), lambda c: None)
    for mode in (0, 2):
        c.w32(var, mode)
        pairs = []
        for k in range(61):
            c.wf(o + 0x38, 100.0)
            c.wf(o + 0x3C, 5.0)
            c.wf(o + 0x40, 1.0)
            now = rs(3 + k * 0.05)
            c.call(0x1E8C8, [o], [3.0, now, 5.0], limit=10000)
            u = min(max((now - 3) / 2, 0), 1)
            pairs.append((c.rf(o + 0x38), 1 + 4 * (u if mode == 0 else u * u * (3 - 2 * u))))
        report(f"setting transition mode {mode}", pairs)
    c.w32(var, 1)
    c.wf(o + 0x38, 1.0)
    pairs, v = [], 1.0
    for _ in range(100):
        c.call(0x1E8C8, [o], [3.0, 3.1, 5.0], limit=10000)
        v = rs(v + rs(rs(5.0 - v) * rs(0.01)))
        pairs.append((c.rf(o + 0x38), v))
    report("setting transition mode 1", pairs)
    c.w32(var, 2)


def check_textures(con):
    """Generated textures: stripes, intensity encoder, edge ramp."""
    c = con.cpu
    data = {}

    def upload(c):
        r = [x & 0xFFFFFFFF for x in c.R[3:10]]
        data["img"] = (r, bytes(c.m[r[6] : r[6] + r[2] * r[3] * 4]))

    con.on("qgl_base:adf765cd", upload)
    con.hook(0x3DA4, lambda c: c.R.__setitem__(3, 0))
    con.hook(0x4B89C, lambda c: c.w32((c.R[3] & 0xFFFFFFFF) + 0xC, c.alloc(c.R[4] & 0xFFFFFFFF if c.R[4] else c.u32((c.R[3] & 0xFFFFFFFF) + 4))))
    con.hook(0x4B49C, lambda c: None)
    lines = c.alloc(0x400)
    w = int(con.libc.call(con.POW, [], [2.0, 4.0]))
    c.w32(0xA0F58, w)
    c.call(0x4BAD0, [lines], limit=3000000)
    r, img = data["img"]
    print(f"  stripes texture {r[2]}x{r[3]}")
    want = []
    for row in range(4):
        y = row / 3
        for x in range(w):
            d = x / (w - 1) - 0.5
            want += [int(min(1.0, (0.5 * y + 0.5) * (1.01 - 4 * d * d) ** (20 * y**3)) * 255)] * 4
    report("stripes texture (bytes)", zip(img, want))
    c.call(0x4B928, [lines], limit=3000000)
    r, img = data["img"]
    want = []
    for i in range(4096):
        f, n = math.modf(rs(rs(rs(i / 4095.0) * 32.0) * 4.0))
        a, b = int(min(max(f * 0.25 * 255, 0), 255)), int(min(max(n / 64 * 255, 0), 255))
        want += [a, b, a, b]
    print(f"  encoder texture {r[2]}x{r[3]}")
    report("encoder texture (bytes)", zip(img, want))


def check_lattice(con):
    """Lattice update 0x4a220: uniforms, scaling after readback, padding, and the crossfade
    that follows a clock wrap (0x47af0)."""
    s, c = Scene(con), con.cpu
    s.ctx()
    lat, back = s.lat, c.alloc(2048)
    for a in (0x48BA0, 0x43914, 0x47C30, 0x47DE0, 0x3D064, 0x3E0A4, 0x40288, 0x47A30, 0x47CFC, 0x3D980, 0x3D8BC, 0x47C58, 0x47C80, 0x47F30):
        con.hook(a, lambda c: None)
    con.hook(0x47CD4, lambda c: c.R.__setitem__(3, back))
    for n in con.names:
        if n.startswith("qgl_base"):
            con.on(n, lambda c: None)
    progs = {}
    for k in range(4):
        progs[k] = c.alloc(0x200)
        c.w32(0xA0F28 + 4 * k, progs[k])
    blend = c.alloc(0x200)
    c.w32(0xA0F38, blend)
    sets = []
    con.hook(0x48CC0, lambda c: sets.append((c.R[3] & 0xFFFFFFFF, c.F[1])))
    for off, n in ((0x24, 128), (0x54, 539)):
        c.w32(lat + off, c.alloc(16 * n))
    s1, of = [rs(rnd.uniform(0.5, 6)) for _ in range(4)], [rs(rnd.uniform(-1, 1)) for _ in range(4)]
    c.wv(lat + 0x60, s1)
    c.wv(lat + 0x80, of)
    c.w32(lat + 0xC, 1)
    c.wf(lat + 0xAC, -1.25)
    texel = [[rs(rnd.uniform(-2, 2)) for _ in range(4)] for _ in range(128)]
    c.wv(back, [v for t in texel for v in t])
    old = 99.75
    c.wf(lat + 0xB4, old)
    c.call(0x47AF0, [lat], [0.0])
    pairs, blended, T, w = [], 0, 0.0, 1.0
    for k in range(260):
        sets.clear()
        T = rs(T + rs(0.002))
        c.call(0x4A220, [lat], [T], limit=200000)
        want = [T, -1.25] + ([old + T, -1.25] if w > 0 else []) + [w * w * (3 - 2 * w)]
        w = max(0.0, rs(w - rs(0.005)))
        if len(want) != len(sets):
            print(f"  frame {k}: {len(sets)} uniforms, expected {len(want)}")
        pairs += zip((v for _, v in sets), want)
        blended += len(sets) == 5
    report("lattice time and crossfade", pairs)
    print(f"  the old lattice was drawn for {blended} frames")
    pts = c.rv(c.u32(lat + 0x24), 512)
    report("lattice point = texel*S1+OFFSET", ((pts[4 * i + k], rs(fmas(texel[i][k], s1[k], of[k]))) for i in range(128) for k in range(4)))
    ext = c.rv(c.u32(lat + 0x54), 539 * 4)
    cl = lambda v, n: min(max(v - 1, 0), n - 1)
    idx = [cl(i, 8) + 8 * (cl(j, 4) + 4 * cl(k, 4)) for k in range(7) for j in range(7) for i in range(11)]
    report("padding to 11x7x7", ((ext[4 * n + q], pts[4 * m + q]) for n, m in enumerate(idx) for q in range(4)))


def half(x):
    """Half float with the mantissa cut off, tiny values and zero -> 0, as the console packs it."""
    b = struct.unpack(">I", struct.pack(">f", x))[0]
    e = (b >> 23 & 255) - 112
    if b == 0 or e < 0:
        return 0
    return b >> 16 & 0x8000 | min(e, 31) << 10 | b >> 13 & 0x3FF


def half_value(h):
    return struct.unpack(">e", struct.pack(">H", h))[0]


def check_exposure(con):
    """Tone mapping lookup tables and noise that are rebuilt every frame (0x71794), and the
    HDR parameter vector (0x70c44)."""
    c = con.cpu
    o = c.alloc(0x400)
    exposure, white, thresh, dither, fade = (rs(v) for v in (1.3, 0.8, 0.55, 1 / 255, 1.0))
    for off, v in ((0x29C, exposure), (0x2A0, white), (0x2A8, thresh), (0x2DC, dither), (0x2E0, fade)):
        c.wf(o + off, v)
    maps = []

    def lock(c):
        w, h = c.R[5], c.R[6]
        maps.append((c.alloc(w * h * 4), w, h))
        c.w32(c.R[8] & 0xFFFFFFFF, w * 4)
        c.R[3] = maps[-1][0]

    con.on("qgl_base:9d994c18", lock)
    c.call(0x71794, [o], limit=3000000)
    tone, glare = [], []
    for i in range(128):
        x = i / 127 * 16 * exposure
        f = x * (1 + x / white**2) / (1 + x)
        tone.append(f * fade)
        glare.append((f / min(max(f, 0), 1) if f else 0) * (f - thresh) / 8)
    get = lambda a: (half_value(c.u32(a) >> 16), half_value(c.u32(a) & 0xFFFF))
    p0, p1, noise = (m[0] for m in maps)
    rel = lambda a, b: (a / b, 1.0) if b else (a, 0.0)
    report("tone table (relative)", [rel(v, w) for y in range(128) for x in range(128)
                                     for v, w in zip(get(p0 + 512 * y + 4 * x), (tone[y], tone[x]))])  # fmt: skip
    want = lambda y, x: glare[max(x, y)] if max(x, y) else 0.0
    report("glare/tone table (relative)", [rel(v, w) for y in range(1, 128) for x in range(1, 128)
                                           for v, w in zip(get(p1 + 512 * y + 4 * x), (want(y, x), tone[x]))])  # fmt: skip
    exact = []
    for i in range(1, 1025):
        n = i << 13 ^ i
        n = n * (n * n * 15731 + 789221) + 1376312589 & 0x7FFFFFFF
        v = int(min(max((0.5 * (1 - n / 2**30) + 0.5) * dither * 8, -1), 1) * 255)
        exact.append((c.u32(noise + 4 * (i - 1)), v * 0x01010100))
    report("dither noise (bytes)", [(a >> 8 & 255, b >> 8 & 255) for a, b in exact])
    print(f"  noise texture {maps[2][1]}x{maps[2][2]}, largest byte {max(a >> 24 for a, _ in exact)}")
    out = c.alloc(16)
    c.call(0x70C44, [out, o])
    report("HDR parameters", zip(c.rv(out), (exposure, 1 / white**2, fade, thresh)))


def text(c, a):
    """A string object: characters inline, or a pointer once the capacity exceeds 15."""
    p = c.u32(a + 4) if c.u32(a + 0x18) > 15 else a + 4
    return bytes(c.m[p : p + c.u32(a + 0x14)]).decode()


def check_clock(con):
    """Clock handling: day fraction and month (0x10900), preset schedule (0x11600)."""
    c = con.cpu
    scene, app = c.alloc(0x3000), c.alloc(0x1000)
    lines = scene + 0x1800
    c.w32(scene + 0x14, lines)
    c.w32(lines + 0xB3C, app)
    c.w32(app + 8, 5)
    other = c.alloc(0x1000)
    c.w32(scene + 0x18, other)
    c.w32(scene + 0x1C, other)
    seen = {}
    con.hook(0xC42C, lambda c: c.R.__setitem__(3, scene))
    con.hook(0x1ADC8, lambda c: seen.__setitem__("day", (c.F[1], c.F[2])))
    con.hook(0x1B090, lambda c: seen.__setitem__("month", (c.F[1], c.F[2])))
    con.hook(0x340C, lambda c: None)
    con.hook(0x39D6C, lambda c: seen.__setitem__("blend", (c.R[3] - lines, text(c, c.R[4] & 0xFFFFFFFF), text(c, c.R[5] & 0xFFFFFFFF), c.F[1], c.F[2])))
    now = c.alloc(0x20)
    days = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    keys = [(0, "night"), (1, "night"), (5, "yoake"), (7, "yoake"), (11, "day"), (13, "day"), (17, "higure"), (19, "higure"), (23, "night"), (24, "night")]
    d1, d2, d3, names = [], [], [], 0
    for _ in range(400):
        mo, h, mi, se = rnd.randint(1, 12), rnd.randint(0, 23), rnd.randint(0, 59), rnd.randint(0, 59)
        da = rnd.randint(1, days[mo - 1])
        struct.pack_into(">6H", c.m, now, 2026, mo, da, h, mi, se)
        c.call(0x10900, [now], [1.0], limit=100000)
        c.call(0x11600, [now], [1.0], limit=100000)
        t = (h * 3600 + mi * 60 + se) / 86400
        d1.append((seen["day"][0], t))
        d2.append((seen["month"][0], mo - 1 + (da - 1) / days[mo - 1]))
        k = next(i for i in range(9) if t * 24 < keys[i + 1][0])
        (ta, a), (tb, b) = keys[k], keys[k + 1]
        off, ga, gb, frac, dur = seen["blend"]
        names += (ga, gb) != ("override/" + a, "override/" + b) or off != 0x80 or dur != 1.0
        d3.append((frac, (t * 24 - ta) / (tb - ta)))
    report("day fraction", d1)
    report("month position", d2)
    report("preset segment position", d3)
    print(f"  last call: group at lines layer+{off:#x}, {ga} -> {gb}, {dur} s")
    print(f"  wrong preset pair: {names} of 400")


CHECKS = {k[6:]: v for k, v in globals().items() if k.startswith("check_")}


def main():
    module, vsh, qgl, *names = sys.argv[1:]
    for n in names or CHECKS:
        con = Console(module, vsh, qgl)
        print(f"[{n}]")
        try:
            CHECKS[n](con)
        finally:
            if con.log:
                print("  unhandled imports:", sorted({x[0] for x in con.log}))


if __name__ == "__main__":
    main()
