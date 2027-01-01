#!/usr/bin/env python3
"""Check refsim.py against the real firmware programs, run under small interpreters.

    python verify.py update --mnu DIR --elf particles.elf --spu DIR [--out FILE]
    python verify.py chain  --mnu DIR --plugin custom_render_plugin.prx --elf particles.elf \
                            --spu DIR --state FILE [--frames N] [--seconds S] [--out FILE]
    python verify.py fill   --mnu DIR --plugin custom_render_plugin.prx
    python verify.py grid   --mnu DIR --plugin custom_render_plugin.prx --qgl qglbase.prx
    python verify.py rand   --qgl qglbase.prx
    python verify.py draw   --mnu DIR --plugin custom_render_plugin.prx

Programs and settings come from your own firmware copy. --mnu is the folder with PARTICLES.mnu,
PARTICLES_SPE.mnu and PARTICLES_UI.mnu. --spu is the folder with the SPU emulator `spu.py`.
JSON written with --out contains program output and belongs outside the repository.
`chain` stops after --seconds and resumes from --state on the next call.
"""
import argparse
import json
import math
import os
import pickle
import random
import struct
import sys
import time

import refsim as R
from ppcrun import Cpu, tof

FREE = R.FREE
CTRL, JOB, LABEL, CMD, FREE_HEAD, STATS, SETTINGS = (0x10000 + 0x10000 * i for i in range(7))
P_IN, P_OUT, VERTS, FREE_LIST = 0x1000000, 0x1100000, 0x1200000, 0x1300000


# ---------------------------------------------------------------- SPU side

def settings(p):
    """Settings block the plug-in hands to the SPU, idle state (see docs for the layout)."""
    eye4 = (1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)
    s = bytearray(2304)
    f = lambda o, *v: struct.pack_into('>%df' % len(v), s, o, *v)
    f(0x00, 0, p.gravity, 0, 0)
    f(0x10, p.friction, p.friction, p.friction, 0)
    struct.pack_into('>I', s, 0x680, 512)
    f(0x700, *eye4)
    f(0x740, *eye4)
    struct.pack_into('>2I', s, 0x780, 32, 16)
    f(0x800, *p.bounds_min, 0, *p.bounds_max, 0)
    f(0x840, *eye4)
    f(0x890, *R.wind(p), 0)
    f(0x8a0, 1.0, p.brownian, 0.05, p.spin)
    f(0x8b0, p.dt, p.dt, p.dt, 1.0)
    return bytes(s)


class SpuJob:
    def __init__(self, elf, module_dir, block):
        sys.path.insert(0, module_dir)
        from spu import SPU
        self.make, self.elf, self.block = SPU, elf, block

    def step(self, parts, free):
        """One frame. Takes and returns raw particle records and free indices."""
        n = len(parts) // 48
        c = self.make(self.elf)
        c.map(CTRL, 128)
        job = c.map(JOB, 640)
        c.map(P_IN, parts)
        out = c.map(P_OUT, n * 48)
        verts = c.map(VERTS, n * 32)
        head = c.map(FREE_HEAD, 128)
        flist = c.map(FREE_LIST, 40960)
        stats = c.map(STATS, 128)
        c.map(SETTINGS, self.block)
        c.map(LABEL, 128)
        c.map(CMD, 1024)
        struct.pack_into('>4I', head, 0, FREE_LIST, len(free) // 4, n, 0)
        flist[:len(free)] = free
        struct.pack_into('>14I', job, 128, P_OUT, P_IN, n, VERTS, n, FREE_HEAD, 0, STATS,
                         SETTINGS, LABEL, 1, CMD, 1024, 0)
        struct.pack_into('>I', job, 464, 1)
        c.task(CTRL, JOB, frames=1)
        if c.run(400_000_000) != 'exit':
            raise RuntimeError('SPU task did not exit')
        nv = struct.unpack_from('>I', stats)[0]
        nf = struct.unpack_from('>I', head, 4)[0]
        return bytes(out), bytes(flist[:4 * nf]), bytes(verts[:32 * nv])


def records(raw):
    return [struct.unpack_from('>12f', raw, 48 * i) for i in range(len(raw) // 48)]


def compare(raw, free, verts, pool, expect):
    """Largest absolute differences between a program state and the reference pool."""
    err = dict(pos=0.0, age=0.0, vel=0.0, quat=0.0, fade=0.0)
    wrong = 0
    far = lambda x, y: max(abs(a - b) for a, b in zip(x, y))
    for a, b in zip(records(raw), pool.slots):
        if (a[3] == FREE) != (b is None):
            wrong += 1
        elif b:
            for k, d in zip(err, (far(a[:3], b.pos), abs(a[3] - b.age), far(a[4:7], b.vel),
                                  far(a[8:], b.q))):
                err[k] = max(err[k], d)
    got = [struct.unpack_from('>4f', verts, 32 * i) for i in range(len(verts) // 32)]
    for a, b in zip(got, expect):
        err['fade'] = max(err['fade'], abs(a[3] - b[3]))
    same = list(struct.unpack('>%dI' % (len(free) // 4), free)) == pool.free
    return dict(alive=len(pool.alive()), vertices=[len(got), len(expect)], wrong_slots=wrong,
                free_list_identical=same, max_abs_error=err)


def cmd_update(a):
    rnd = random.Random(7)
    f = R.f32
    p = R.Params.load(a.mnu + '/PARTICLES.mnu')
    pool = R.Pool(512)
    rows = []
    for i in range(512):
        q = [rnd.gauss(0, 1) for _ in range(4)]
        n = math.sqrt(sum(c * c for c in q))
        rows.append([f(x) for x in (rnd.uniform(-3, 3), rnd.uniform(-2, 2), rnd.uniform(-2, 2),
                                    rnd.uniform(0, .98), *(rnd.uniform(-.3, .3) for _ in 'xyz'),
                                    rnd.uniform(.001, .005), *(c / n for c in q))])
        if i % 5 == 0:
            rows[i][3] = FREE
    for i in (3, 8, 13):
        rows[i][0], rows[i][4] = f(9.9999), 3.0
    pool.free = [i for i in range(512) if i % 5 == 0]
    for i, r in enumerate(rows):
        pool.quat[i] = r[8:]
        pool.slots[i] = None if r[3] == FREE else R.Particle(r[:3], r[3], r[4:7], r[7], r[8:])
    job = SpuJob(a.elf, a.spu, settings(p))
    raw = b''.join(struct.pack('>12f', *r) for r in rows)
    free = struct.pack('>%dI' % len(pool.free), *pool.free)
    doc = dict(what='particles.elf, one job of 512 slots, no births', params=vars(p),
               record='x y z age  vx vy vz rate  qx qy qz qw; age -666 is a free slot',
               initial=rows, initial_free=list(pool.free), after={})
    for n in range(1, 301):
        raw, free, verts = job.step(raw, free)
        ref = R.update(pool, p)
        if n in (1, 10, 300):
            res = compare(raw, free, verts, pool, ref)
            print('step', n, json.dumps(res))
            doc['after'][n] = dict(check=res, particles=records(raw),
                                   free=struct.unpack('>%dI' % (len(free) // 4), free),
                                   vertices=[struct.unpack_from('>4f4e', verts, 32 * i)
                                             for i in range(len(verts) // 32)])
    save(a.out, doc)


# ---------------------------------------------------------------- PPU side

class Plugin:
    """Particle layer with just enough state to run the plug-in's own functions."""
    def __init__(self, prx, w, h, p, eye, target=(0, 0, 0), up=(0, 1, 0)):
        c = self.c = Cpu(prx)
        self.w, self.h, self.p = w, h, p
        self.rand, self.frame, self.calls = R.PluginRand(), 0, 0
        c.hook(0x889f8, self._rand)
        c.hook(0x8a978, lambda c: c.r.__setitem__(3, self.frame))
        c.hook(0x87b50, lambda c: c.ret_f(tof(math.sin(c.f[1] + (c.r[4] & 3) * math.pi / 2))))
        c.hook(0x87878, lambda c: c.ret_f(tof(math.pow(c.f[1], c.f[2]))))
        c.hook(0x87a38, lambda c: c.ret_f(tof(math.tan(c.f[1]))))
        c.hook(0x879c8, self._memcpy)
        c.hook(0x87f40, lambda c: c.r.__setitem__(3, c.alloc(c.r[3] & 0xffffffff)))
        c.hook(0x87ed0, lambda c: None)
        c.hook(0x8a6a0, self._look_at)
        for t in (0x5c9c8, 0x5c8d4):        # timing counters
            c.hook(t, lambda c: None)
        la = self.layer = c.alloc(0x1100)
        ps = self.ps = c.alloc(0x1a00)
        cam = self.cam = c.alloc(256)
        self.verts = c.alloc(w * h * 32)
        c.w(la + 0x18, ps)
        c.w(la + 0xb0, cam)
        c.wf(cam + 96, *eye, 1, *target, 1, *up, 0)
        c.w(la + 0x40, self.verts)
        c.w(la + 0x44, w)
        c.w(la + 0x48, h)
        c.wf(la + 0x50, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)
        self.view = R.normalise([e - t for e, t in zip(eye, target)])
        cap = p.capacity
        self.parts, self.flist = c.alloc(cap * 48), c.alloc(cap * 4)
        c.m[self.parts:self.parts + cap * 48] = struct.pack('>12f', 0, 0, 0, FREE, *[0] * 7, 1) * cap
        c.m[self.flist:self.flist + cap * 4] = struct.pack('>%dI' % cap, *range(cap))
        c.w(ps + 96 + 0x10, self.parts)
        c.w(ps + 96 + 0x14, cap)
        for o, v in ((0xa0, ps + 96), (0xa4, ps + 96), (0x1310, self.flist), (0x1314, cap),
                     (0x1318, cap), (0x1354, 0xffffffff), (0x132c, 819), (0x1330, 819),
                     (0x1334, c.alloc(819 * 24))):
            c.w(ps + o, v)
        b = ps + 0x1360
        c.wf(b, p.vel_min, p.vel_mul, p.vel_var, p.cone_deg, p.neg_prob, p.vel_zscale)
        c.w(b + 0x18, int(p.per_frame))
        c.wf(b + 0x1c, p.emit_prob, p.aging_speed, p.aging_var)
        c.wf(b + 0x38, p.dt)

    def _rand(self, c):
        self.calls += 1
        c.ret_f(self.rand.next())

    @staticmethod
    def _memcpy(c):
        d, s, n = (c.r[k] & 0xffffffff for k in (3, 4, 5))
        c.m[d:d + n] = c.m[s:s + n]

    @staticmethod
    def _look_at(c):
        e, t, u = (struct.unpack('>4f', c.v[k])[:3] for k in (2, 3, 4))
        z = R.normalise([a - b for a, b in zip(e, t)])
        x = R.normalise(R.cross(u, z))
        c.wf(c.r[3], *x, 0, *R.cross(z, x), 0, *z, 0, *e, 1)

    def set_grid(self, g):
        flat = [x for j in range(self.h) for i in range(self.w) for x in (*g(i, j), 1, 0, 0, 0, 0)]
        struct.pack_into('>%df' % len(flat), self.c.m, self.verts, *flat)

    def births(self):
        """Emission (0x30b80) followed by the command consumer (0x5cad0)."""
        self.c.call(0x30b80, self.layer)
        self.c.call(0x5cad0, self.ps)

    def state(self):
        c, k = self.c, self.c.u(self.ps + 0x1314)
        return (bytes(c.m[self.parts:self.parts + 48 * self.p.capacity]),
                bytes(c.m[self.flist:self.flist + 4 * k]))

    def put_state(self, raw, free):
        c = self.c
        c.m[self.parts:self.parts + len(raw)] = raw
        c.m[self.flist:self.flist + len(free)] = free
        c.w(self.ps + 0x1314, len(free) // 4)


def cmd_chain(a):
    eye, p = (0, .8, 7), R.Params.load(a.mnu + '/PARTICLES.mnu', vel_zscale=a.zscale)
    plug = Plugin(a.plugin, 128, 128, p, eye)
    job = SpuJob(a.elf, a.spu, settings(p))
    try:
        st = pickle.load(open(a.state, 'rb'))
        for lo, hi, blob in st['mem']:
            plug.c.m[lo:hi] = blob
        plug.rand.c, plug.c.brk = st['rand'], st['brk']
        n, births, pool, em, doc = (st[k] for k in ('n', 'births', 'pool', 'em', 'doc'))
    except FileNotFoundError:
        n = births = 0
        pool, em = R.Pool(p.capacity), R.Emitter(128, 128, p, view_axis=plug.view)
        doc = dict(what='plug-in emission + particles.elf, chained, surface = refsim.test_surface',
                   params=vars(p), eye=eye, target=(0, 0, 0), frames={},
                   record='slot  x y z age  vx vy vz rate  qx qy qz qw')
    t0 = time.time()
    while n < a.frames and time.time() - t0 < a.seconds:
        n += 1
        g = R.test_surface(n)
        plug.frame = n
        plug.set_grid(g)
        plug.births()
        raw, free, verts = job.step(*plug.state())
        plug.put_state(raw, free)
        born = em.step(g, n)
        births += len(born)
        pool.insert(born)
        ref = R.update(pool, p)
        if n in (2, 10, 60, 150, 300, 450, 600):
            res = compare(raw, free, verts, pool, ref)
            res.update(births=births, dropped=pool.dropped, random_draws=[plug.rand.c, em.rand.c])
            print('frame', n, json.dumps(res), flush=True)
            doc['frames'][n] = dict(check=res, particles=[
                [i, *r] for i, r in enumerate(records(raw)) if r[3] != FREE])
    hi = plug.c.brk
    pickle.dump(dict(mem=[(0x1000000, hi, bytes(plug.c.m[0x1000000:hi]))], rand=plug.rand.c, brk=hi,
                     n=n, births=births, pool=pool, em=em, doc=doc), open(a.state, 'wb'))
    print('stopped at frame', n)
    save(a.out, doc)


# Offset of each setting in the block that `fill` prepares.
SLOT = {'emit vel min': 0x00, 'emit vel mul': 0x04, 'emit vel var': 0x08, 'emit cone angle': 0x0c,
        'emit neg prob': 0x10, 'emit vel zscale': 0x14, 'emit prob': 0x1c, 'aging speed': 0x20,
        'aging variance': 0x24, 'friction': 0x30, 'spin time scale': 0x34, 'delta time': 0x38,
        'gravity': 0x3c, 'wind dir x': 0x40, 'wind dir y': 0x44, 'wind dir z': 0x48,
        'brownian scale': 0x54, 'specular power': 0x80, 'global alpha': 0x9c, 'size middle': 0xa0,
        'glare': 0xd8}


UNIT = (1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)


def block(path):
    return {SLOT[k]: v for k, v in R.read_mnu(path).items() if k in SLOT}


def fill(prx, mnu, over=(), matrices=None, inverse=None, res=0.0, boost=0.0, pad=4, motion=(0, 0, 0), frames=3):
    """Run the whole layer update (0x31f44) without births and read the SPU settings block."""
    path = lambda n: os.path.join(mnu, n)
    p = R.Params.load(path('PARTICLES.mnu'))
    touch = list(R.read_mnu(path('PARTICLES_UI.mnu')).values())
    pl = Plugin(prx, 8, 8, p, (0, 0, 2))
    c, la, ps = pl.c, pl.layer, pl.ps
    c.wf(pl.cam + 0x20, math.radians(53))
    for b in (ps + 0x1490, ps + 0x1360):
        for k, v in (block(path('PARTICLES.mnu')) | {0x50: p.wind_scale} | dict(over)).items():
            c.wf(b + k, v)
        c.w(b + 0x18, int(p.per_frame))
        c.wf(b + 0xe8, *touch)
    for k, v in block(path('PARTICLES_SPE.mnu')).items():
        c.wf(ps + 0x15c0 + k, v)
    c.wf(la + 0xbc, .98, 1.0)
    c.wf(la + 0xd0, *(1, 1, 1, 0) * 3)
    for o, v in ((0x120, 1.0), (0x140, boost), (0x160, res), (0x190, .03), (0x1d0, .04)):
        c.wf(la + o, v)
    for o in (512, 1024):
        c.w(la + o + 0x100, 16)
        c.w(la + o + 0x184, 1)
    for o in (0x1003, 0x1004, 0x1005, 0x1006, 0x1e4):
        c.w(la + o, 1, 1)
    c.w(la + 0x1c0, pad)
    c.wf(la + 0x180, *motion, 0)
    own, wave, a1, a2 = (c.alloc(0x800) for _ in range(4))
    for o, v in ((la + 0x20, own), (own, own + 16), (own + 16 + 0x3a0, wave), (wave + 0x198, a1),
                 (a1 + 12, a2), (wave + 0x2b0, 128), (wave + 0x2b4, 128)):
        c.w(o, v)
    for o, m in zip((496, 560), matrices or (UNIT, UNIT)):
        c.wf(wave + o, *m)

    def inverse_of_identity(c):
        c.m[c.r[3]:c.r[3] + 64] = c.m[c.r[4]:c.r[4] + 64]
    c.hook(0x883d8, inverse or inverse_of_identity)
    for f in (0x30b80, 0x62464, 0x23ed8, 0x5de2c, 0x60380):
        c.hook(f, lambda c: None)
    for _ in range(frames):
        c.call(0x31f44, la, f=(1 / 60,))
    if matrices:
        return pl
    s, b = ps + 0x100, ps + 0x1360
    r = lambda o, n=1: [float('%.6g' % x) for x in c.rf(o, n)]
    return dict(gravity=r(s, 4), friction=r(s + 16, 4), field_bytes_set=sum(map(bool, c.m[s + 0x80:s + 0x680])),
                bounds=r(s + 0x800, 8), rotation=r(s + 0x880, 4), wind=r(s + 0x890, 4),
                brownian=r(s + 0x8a4), spin=r(s + 0x8ac), dt=r(s + 0x8b0, 4), glare=r(b + 0xd8),
                specular_power=r(b + 0x80), size_middle=r(b + 0xa0), alpha=r(b + 0x9c),
                grid=(c.u(la + 0x44), c.u(la + 0x48)))


def cmd_fill(a):
    cases = dict(idle_1080=dict(), idle_720=dict(res=.5), idle_480=dict(res=1.0), boost=dict(boost=1.0),
                 wind=dict(over={0x40: 3.0, 0x44: 4.0, 0x48: 0.0, 0x50: 0.5}),
                 dpad_code_5=dict(pad=5), motion=dict(motion=(.5, .2, 0), frames=1))
    for k, kw in cases.items():
        print(k, json.dumps(fill(a.plugin, a.mnu, **kw)))


QGL_RANDOM, QGL_INVERSE = 0x5f578, 0x5f7fc      # in qglbase.prx


def cmd_rand(a):
    lib, model = Cpu(a.qgl), R.PluginRand()
    bad = 0
    for _ in range(3000):
        lib.call(QGL_RANDOM)
        bad += lib.f[1] != model.next()
    print('3000 draws of the library generator, different from the model:', bad)


def cmd_grid(a):
    """The grid holds clip positions. Check where the plug-in says such a vertex is in the world."""
    lib = Cpu(a.qgl)
    dst, src = lib.alloc(64), lib.alloc(64)

    def inverse(c):
        lib.m[src:src + 64] = c.m[c.r[4]:c.r[4] + 64]
        lib.call(QGL_INVERSE, dst, src)
        c.m[c.r[3]:c.r[3] + 64] = lib.m[dst:dst + 64]

    def mul(v, m):                      # row vector times matrix
        return [math.fsum(v[k] * m[4 * k + i] for k in range(4)) for i in range(4)]
    rows = lambda m, n: [x for k in range(4) for x in mul(m[4 * k:4 * k + 4], n)]
    c20, s20 = math.cos(.35), math.sin(.35)
    world = [c20, s20, 0, 0, -s20, c20, 0, 0, 0, 0, 1, 0, .4, -.3, -4.5, 1]
    view = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, -2, 1]
    f = 1 / math.tan(math.radians(53) / 2)
    proj = [f * 9 / 16, 0, 0, 0, 0, f, 0, 0, 0, 0, -1.002, -1, 0, 0, -.2002, 0]
    clip = rows(rows(world, view), proj)
    pl = fill(a.plugin, a.mnu, matrices=(world, clip), inverse=inverse)
    c, worst, rnd = pl.c, 0.0, random.Random(3)
    out, grid = c.alloc(16), c.alloc(128 * 128 * 32)
    c.w(pl.layer + 0x40, grid)
    for _ in range(200):
        i, j = rnd.randrange(128), rnd.randrange(128)
        q = [rnd.uniform(-10, 10), rnd.uniform(-1, 1), rnd.uniform(-1, 1), 1.0]
        c.wf(grid + 32 * (128 * j + i), *mul(q, clip))
        c.call(0x2d6e8, out, pl.layer + 0x40, i << 32 | j)
        worst = max(worst, *(abs(x - y) for x, y in zip(c.rf(out, 4), mul(q, world))))
    print('largest difference from the world position over 200 vertices', worst)


VP = {48: 'ModelviewProjection', 144: 'Modelview', 240: 'Camera', 336: 'ParticleSize', 384: 'LightPack',
      480: 'Transparency', 528: 'Focus', 576: 'FocusCurves', 624: 'FrontFacingQuaternion', 672: 'NearControl',
      720: 'LifeBoundsMin', 768: 'LifeBoundsMax', 816: 'Darkness', 864: 'Glare'}
FP = {48: 'IridescentTex', 80: 'LightPack', 176: 'Color', 224: 'Gamma', 256: 'NearControl', 304: 'Motion',
      352: 'Glare', 400: 'IridescentExp'}
CAPS = {0x8031: 'alpha test', 0x8032: 'blend', 0x8034: 'cull face', 0x8036: 'depth test', 0x8039: 'stencil test'}


def cmd_draw(a):
    """Run the draw routine 0x60660 with every setting equal to its own offset + 0.5."""
    pl = Plugin(a.plugin, 8, 8, R.Params.load(a.mnu + '/PARTICLES.mnu'), (0, 0, 2))
    c, ps = pl.c, pl.ps
    for k in range(0, 0xe8, 4):
        c.wf(ps + 0x1360 + k, k + .5)
    c.w(ps + 0x1360 + 0x124, 2)
    c.wf(ps + 0x1340, .1, .2, .3, .4)
    c.wf(ps + 0x1350, .77)
    c.wf(ps + 0x1358, 1.25)
    c.wf(ps + 0x900, -10, -10, -12, 0, 10, 10, 7, 0)
    c.w(ps + 0x16fc, 100)
    vs, fs, mat, ctx, res = (c.alloc(0x400) for _ in range(5))
    c.wf(mat, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 11, 12, 13, 1)
    c.w(52, ctx)
    c.w(ps + 0x16f0, res)
    for o in (0x44, 0x48):
        c.w(res + o, res + 0x100)
    c.w(res + 0x100, 1)
    low = lambda x: x & 0xffffffff

    def name(x):
        for base, kind, table in ((vs, 'vertex', VP), (fs, 'fragment', FP)):
            if 0 <= low(x) - base < 0x400:
                return f'  {kind} {table.get(low(x) - base, low(x) - base)}'
        return hex(x)

    def program(c):
        print('pass', {0xa0f64: 'particles_quads', 0xa0f74: 'particles_second'}[low(c.r[4])])
        c.w(c.r[3], vs)

    def vector(c):
        print(name(c.r[3]), [round(x, 4) for x in struct.unpack('>4f', c.v[2])])

    def matrix(c):
        print(name(c.r[3]), [round(x, 4) for x in c.rf(c.r[4], 16)])
    log = lambda fmt, *k: lambda c: print(fmt % tuple(low(c.r[i]) for i in k))
    c.hook(0x59ad8, program)
    c.hook(0x59b00, lambda c: c.w(c.r[3], fs))
    for f in (0x5bec0, 0x409ec, 0x4c838, 0x5c200, 0x40aa4):
        c.hook(f, vector)
    for f in (0x8a128, 0x89b08):
        c.hook(f, matrix)
    c.hook(0x48cc0, lambda c: print(name(c.r[3]), round(c.f[1], 4)))
    c.hook(0x40c24, lambda c: print(name(c.r[3]), 'tracked matrix', c.r[4]))
    for f in (0x4081c, 0x407f8):
        c.hook(f, lambda c: c.r.__setitem__(3, mat))
    c.hook(0x889c0, lambda c: c.wf(c.r[3], 9, 9, 9, 9))
    c.hook(0x40340, lambda c: print('enable', CAPS.get(low(c.r[4]), hex(c.r[4]))))
    c.hook(0x40288, lambda c: print('disable', CAPS.get(low(c.r[4]), hex(c.r[4]))))
    c.hook(0x403f8, log('depth mask %d', 4))
    c.hook(0x40170, lambda c: print('alpha func %#x ref %g' % (c.r[4], c.f[1])))
    c.hook(0x40c80, log('blend factors %d %d', 4, 5))
    c.hook(0x5bc4c, log('blend equation %#x', 4))
    for f in (0x59f9c, 0x59eac, 0x5a270, 0x59ab0, 0x58c54, 0x89088, 0x890f8, 0x89750, 0x8af98, 0x88288,
              0x87568, 0x87060, 0x87300, 0x88640, 0x89e18, 0x88560, 0x86fb8):
        c.hook(f, lambda c: None)
    c.call(0x60660, ps)


def save(path, doc):
    if path:
        with open(path, 'w') as f:
            json.dump(doc, f)


if __name__ == '__main__':
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('command', choices=('update', 'chain', 'fill', 'grid', 'rand', 'draw'))
    for o in ('mnu', 'qgl', 'plugin', 'elf', 'spu', 'state', 'out'):
        ap.add_argument('--' + o)
    ap.add_argument('--frames', type=int, default=300)
    ap.add_argument('--seconds', type=float, default=45)
    ap.add_argument('--zscale', type=float, default=0.0)
    args = ap.parse_args()
    globals()['cmd_' + args.command](args)
