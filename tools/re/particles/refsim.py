#!/usr/bin/env python3
"""Reference model of the XMB sparkle particles, written from the decoded behaviour.

Two halves, matching how the firmware splits the work:
  update()   what the SPU job does to every live particle each frame
  Emitter    what the PPU layer does each frame to create particles

Every setting is read from your own copy of PARTICLES.mnu. Plain Python, standard library only.
Stored values are rounded to single precision, so results can be compared with the program.

    python refsim.py PARTICLES.mnu [override/<mode>/PARTICLES.mnu] [--frames N] [--count M]
"""
from dataclasses import dataclass
import argparse
import math
import struct

FREE = -666.0
DEATH_AGE = 0.99999          # alive while age < this
M32 = 0xFFFFFFFF


def f32(x):
    return struct.unpack('<f', struct.pack('<f', x))[0]


def read_mnu(*paths):
    """Settings files as one dict. A later file replaces the keys it contains."""
    out = {}
    for path in paths:
        with open(path, encoding='ascii') as f:
            for line in f:
                part = line.strip().split(':')
                if len(part) == 3:
                    out[part[0]] = float(part[2])
    return out


def chop32(x):
    """Single precision the way the SPU does it: round toward zero."""
    y = f32(x)
    if abs(y) > abs(x):
        bits = struct.unpack('<i', struct.pack('<f', y))[0]
        y = struct.unpack('<f', struct.pack('<i', bits - 1))[0]
    return y


@dataclass
class Params:
    """Settings that affect the simulation. Names follow PARTICLES.mnu."""
    vel_min: float
    vel_mul: float
    vel_var: float
    cone_deg: float
    neg_prob: float
    vel_zscale: float
    per_frame: float
    emit_prob: float
    aging_speed: float
    aging_var: float
    friction: float
    spin: float
    dt: float
    gravity: float
    wind_dir: tuple
    wind_scale: float
    brownian: float
    bounds_min: tuple = (-10.0, -10.0, -12.0)
    bounds_max: tuple = (10.0, 10.0, 7.0)
    capacity: int = 2048

    @classmethod
    def load(cls, *paths, **change):
        m = read_mnu(*paths)
        keys = dict(vel_min='emit vel min', vel_mul='emit vel mul', vel_var='emit vel var',
                    cone_deg='emit cone angle', neg_prob='emit neg prob', vel_zscale='emit vel zscale',
                    per_frame='emit per frame', emit_prob='emit prob', aging_speed='aging speed',
                    aging_var='aging variance', friction='friction', spin='spin time scale',
                    dt='delta time', gravity='gravity', brownian='brownian scale')
        v = {k: f32(m[name]) for k, name in keys.items()}
        v['wind_dir'] = tuple(f32(m['wind dir ' + c]) for c in 'xyz')
        v['wind_scale'] = f32(m['wind scale'] + 10.0 * m['wind scale 10'])
        return cls(**(v | change))


class KickStream:
    """Brownian generator of the update job. Restarted from fixed seeds every frame."""
    SEEDS = (0x98756161, 0x21324889, 0x82181158)

    def __init__(self):
        self.s = list(self.SEEDS)

    def next(self):
        out = []
        for i in range(3):
            self.s[i] = (self.s[i] * 16807) & M32
            out.append(struct.unpack('>f', struct.pack('>I', (self.s[i] >> 9) | 0x40000000))[0] - 3.0)
        return out


class PluginRand:
    """Counter hash used by the plug-in for emission. Uniform in (-1, 1]."""
    def __init__(self, counter=0):
        self.c = counter

    def next(self):
        self.c = (self.c + 1) & M32
        c = self.c
        n = (c ^ (c << 13)) & M32
        n = (n * ((n * n * 15731 + 789221) & M32) + 1376312589) & M32
        return f32(1.0 - f32(n & 0x7FFFFFFF) / 1073741824.0)

    def unit(self):
        return f32(self.next() + 1.0) * 0.5


def fade(age):
    """Opacity envelope stored in the vertex: 2 % ramp up, 6 % ramp down."""
    return 50.0 * min(age, 0.02) * (1.0 - max(age - 0.94, 0.0) / 0.06)


def wind(p):
    d = p.wind_dir
    l = math.sqrt(sum(c * c for c in d))
    return (0.0, 0.0, 0.0) if l < 1e-4 else tuple(c / l * p.wind_scale for c in d)


@dataclass
class Particle:
    pos: list
    age: float
    vel: list
    rate: float
    q: list = None


class Pool:
    """Fixed slots plus a last-in first-out list of free ones.

    A slot keeps its orientation when its particle dies and hands it to the next owner.
    """
    def __init__(self, capacity=2048):
        self.slots = [None] * capacity
        self.free = list(range(capacity))
        self.quat = [[0.0, 0.0, 0.0, 1.0] for _ in range(capacity)]
        self.dropped = 0

    def alive(self):
        return [s for s in self.slots if s]

    def insert(self, born):
        """New particles take the most recently freed slots. Without a free slot they are lost."""
        for b in born:
            if not self.free:
                self.dropped += 1
                continue
            i = self.free.pop()
            if b.q is None:
                b.q = self.quat[i]
            self.slots[i] = b


def spin_quat(q, age, h):
    """One step of q' = normalise(q + h/2 * axis * q), axis depends on age only."""
    a = age * 2.0 * math.pi
    ax, ay, az = math.sin(0.37 * a), math.cos(0.17 * a), math.cos(0.31 * a)
    x, y, z, w = q
    d = (ax * w + ay * z - az * y,
         ay * w + az * x - ax * z,
         az * w + ax * y - ay * x,
         -(ax * x + ay * y + az * z))
    r = [c + 0.5 * h * e for c, e in zip(q, d)]
    n = 1.0 / math.sqrt(sum(c * c for c in r))
    return [c * n for c in r]


def update(pool, p, rnd=None, r=chop32):
    """Advance one frame in place. Returns the vertex list [(x, y, z, fade, quat)].

    The firmware uses a fresh KickStream each frame. Pass another generator to compare.
    """
    rnd = rnd or KickStream()
    slots, free = pool.slots, pool.free
    w = wind(p)
    dt = f32(p.dt)
    acc0 = (w[0], w[1] + p.gravity, w[2])
    out = []
    for i, s in enumerate(slots):
        if s is None:
            continue
        k = rnd.next()
        for c in range(3):
            a = r(k[c] * p.brownian) + acc0[c] - p.friction * s.vel[c]
            s.vel[c] = r(s.vel[c] + dt * a)
            s.pos[c] = r(s.pos[c] + dt * s.vel[c])
        s.age = r(s.age + s.rate)
        s.q = [r(c) for c in spin_quat(s.q, s.age, p.spin / 60.0)]
        inside = all(lo <= x <= hi for lo, x, hi in zip(p.bounds_min, s.pos, p.bounds_max))
        if s.age >= DEATH_AGE or not inside:
            slots[i] = None
            pool.quat[i] = s.q
            free.append(i)
        else:
            out.append((*s.pos, fade(s.age), tuple(s.q)))
    return out


def normalise(v):
    n = math.sqrt(sum(c * c for c in v))
    return [c / n for c in v]


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


class Emitter:
    """Creates particles at vertices of the moving wave grid.

    grid(i, j) must return the world position of vertex (i, j) for the current frame.
    A vertex picked in frame n gives birth in frame n + 1, because the launch direction
    is the displacement of that vertex between the two frames.
    """
    def __init__(self, w, h, p, rand=None, view_axis=(0.0, 0.0, 1.0)):
        self.w, self.h, self.p = w, h, p
        self.rand = rand or PluginRand()
        self.view_axis = normalise(view_axis)
        self.pending = []
        self.streak = [0, 0, 0]     # frames left, i, j

    def pick(self, grid, frame):
        rnd, out = self.rand, []
        if rnd.unit() < self.p.emit_prob:
            for _ in range(int(self.p.per_frame)):
                i = int(f32(rnd.unit() * (self.w - 1)))
                j = int(f32(rnd.unit() * (self.h - 1)))
                out.append((grid(i, j), i, j))
        s = self.streak
        if s[0] == 0:
            if rnd.unit() < 0.06:
                s[1] = int(f32(rnd.unit() * (self.w - 1)))
                s[2] = int(f32(rnd.unit() * (self.h - 1)))
                s[0] = int(rnd.next() * 80.0) + 100
        elif frame % 2 == 0:
            if s[1] < self.w:
                out.append((grid(s[1], s[2]), s[1], s[2]))
                s[1] += 1
                s[0] -= 1
            else:
                s[0] = 0
        return out

    def birth(self, then, now):
        """Launch one particle, or None when the surface did not move here."""
        p, rnd = self.p, self.rand
        per_s = f32(1.0 / f32(p.dt))
        v = [f32(f32(b - a) * per_s) for a, b in zip(then, now)]
        speed = math.sqrt(sum(c * c for c in v))
        if speed < 1e-4:
            return None
        n = [f32(c * f32(1.0 / f32(speed))) for c in v]
        if rnd.unit() < p.neg_prob:
            n = [-c for c in n]
        x, y, z = n
        # Longest of three perpendiculars. A tie goes to the later one, so near ties are
        # decided by single precision rounding.
        t, m, u = (0.0, z, -y), (-z, 0.0, x), (y, -x, 0.0)
        la, lb, lc = (f32(sum(f32(e * e) for e in c)) for c in (t, m, u))
        t = (t if la > lc else u) if la > lb else (m if lb > lc else u)
        t = normalise(t)
        b = cross(n, t)
        theta = f32(rnd.unit() * f32(p.cone_deg * f32(math.pi / 180.0)))
        phi = f32(rnd.unit() * f32(2.0 * math.pi))
        st, ct = math.sin(theta), math.cos(theta)
        cp, sp = math.cos(phi), math.sin(phi)
        d = [st * cp * t[c] + st * sp * b[c] + ct * n[c] for c in range(3)]
        a = self.view_axis
        k = sum(u * w for u, w in zip(d, a)) * (p.vel_zscale - 1.0)
        d = [u + k * w for u, w in zip(d, a)]
        s = f32(p.vel_mul * f32(1.0 + p.vel_var * rnd.next()))
        s = max(f32(math.sqrt(f32(f32(speed) * s))), p.vel_min)
        rate = max(f32(p.aging_speed * f32(1.0 + p.aging_var * rnd.next())), f32(0.001))
        return Particle([f32(c) for c in now], 0.0, [f32(c * s) for c in d], rate)

    def step(self, grid, frame):
        """One frame: births from last frame's picks, then new picks are kept for the next."""
        picked = self.pick(grid, frame)
        born = []
        for then, i, j in self.pending:
            b = self.birth(then, grid(i, j))
            if b:
                born.append(b)
        self.pending = picked
        return born


def simulate(p, grid_at, w, h, frames, view_axis=(0, 0, 1), on_frame=None, kick=None, counter=0):
    """Run emission and update together. grid_at(frame) returns the grid(i, j) function."""
    pool = Pool(p.capacity)
    em = Emitter(w, h, p, PluginRand(counter), view_axis)
    for n in range(frames):
        pool.insert(em.step(grid_at(n), n))
        verts = update(pool, p, kick)
        if on_frame:
            on_frame(n, pool, verts)
    return pool


def shown(slot, share):
    """Whether to draw this slot when only a share of a pool is wanted. Spread evenly over the slots."""
    return slot * 0.6180339887498949 % 1.0 < share


def test_surface(n, w=128, h=128):
    """Synthetic moving sheet at frame n, 12 units long. Not the firmware wave."""
    t = n / 60.0
    xs = [i / (w - 1) * 12 - 6 for i in range(w)]
    zs = [j / (h - 1) * 3 - 1.5 for j in range(h)]

    def g(i, j):
        x, z = xs[i], zs[j]
        return (f32(x + .03 * math.sin(.5 * t + z)),
                f32(.6 * math.sin(.7 * x + .35 * t + .4 * z) + .15 * math.sin(1.9 * x - .6 * t + z)),
                f32(z + .1 * math.cos(.6 * x + .4 * t)))
    return g


def main():
    ap = argparse.ArgumentParser(description='Run the sparkle model on a synthetic surface.')
    ap.add_argument('mnu', nargs='+')
    ap.add_argument('--frames', type=int, default=300)
    ap.add_argument('--count', type=float, default=1.0, help='particle count multiplier')
    a = ap.parse_args()
    p = Params.load(*a.mnu)
    for k in range(math.ceil(a.count)):         # whole pools, the last one drawn in part
        share = min(a.count - k, 1.0)

        def report(n, pool, verts):
            if (n + 1) % 60 == 0:
                v = sorted(math.hypot(*s.vel) for i, s in enumerate(pool.slots) if s and shown(i, share))
                print(f'pool {k} frame {n + 1}: alive {len(pool.alive())}, drawn {len(v)}, median speed '
                      f'{v[len(v) // 2] if v else 0:.3f}, lost births {pool.dropped}', flush=True)
        simulate(p, test_surface, 128, 128, a.frames, (0, .11, .99), report, counter=k << 24)


if __name__ == '__main__':
    main()
