"""Executable reference for the wave's spring cloth, written from the behaviour
described in docs/reverse-engineering/wave-cloth.md.

Every operation is rounded to single precision in the same order as the console's
code, so `clothcheck.py` can compare it bit for bit with the module the user owns.
A product implementation does not need this care: plain f32 arithmetic is enough.
"""

from __future__ import annotations

import math

from ppcemu import fl, fmas, rs

F = rs  # shorthand for constants that the console stores as singles


def noise(counter: int) -> float:
    """Integer hash in [-1, 1]; the caller increments the counter before every use."""
    n = (counter << 13 ^ counter) & 0xFFFFFFFF
    n = (n * (n * n * 15731 + 789221) + 1376312589) & 0x7FFFFFFF
    return fmas(rs(float(n)), -(2.0**-30), 1.0)


def rsqrt(x):
    """Reciprocal square root: an estimate refined by one Newton step."""
    e = rs(1.0 / math.sqrt(x)) if x > 0 else math.inf
    half, xe = rs(e * 0.5), rs(e * x)
    return fmas(-fmas(e, xe, -1.0), half, e)


def sqrt(x):
    if x == 0:
        return x
    e = rs(1.0 / math.sqrt(x))
    xe = rs(e * x)
    return fmas(-fmas(e, xe, -1.0), rs(xe * 0.5), xe)


def dot4(v):
    x, y, z, w = (fl(rs(c * c)) for c in v)
    return rs(rs(x + y) + rs(z + w))


class Cloth:
    """19 strands of 19 points. Index = strand * 19 + point; point 0 is the free end,
    point 18 is anchored at x = 0.

    params: DAMPING, LENGTH, TENSION, TIMESTEP, PERTURBATION, END (x, y, z) and FFD_PARAM_1. They have no defaults
    here, because the real values belong to the user's LINE1.mnu."""

    def __init__(self, positions, velocities, params, points=19, strands=19, sin=None):
        self.n, self.s = points, strands
        self.cur = [list(p) + [1.0] * (4 - len(p)) for p in positions]
        self.prev = [list(p) for p in self.cur]
        self.vel = [list(v) + [0.0] * (4 - len(v)) for v in velocities]
        self.p = dict(params)
        self.time = self.phase = self.acc = 0.0
        self.counter = 0
        self.wraps = 0  # how often the clock wrapped; each wrap crossfades the lattice
        self.sin = sin or (lambda x, quadrant: rs(math.cos(x) if quadrant else math.sin(x)))

    def _spring(self, i, j, rest_times, gain):
        """Pull i towards j (and j towards i); positions do not move during the loop."""
        a, b = self.cur[i], self.cur[j]
        d = [fl(rs(q - p)) for p, q in zip(a, b)]
        sq = dot4(d)
        length, inv = sqrt(sq), rsqrt(sq)
        rest = F(self.p["LENGTH"])
        if rest_times == 1:
            stretch = rs(rs(length - rest) * gain)
            f = [rs(rs(c * inv) * stretch) for c in d]
        else:
            stretch = fmas(rest, -2.0, length)
            f = [rs(rs(rs(c * inv) * stretch) * gain) for c in d]
        vi, vj = self.vel[i], self.vel[j]
        for k in range(4):
            g = fl(f[k])
            vi[k] = fl(rs(vi[k] + g))
            vj[k] = fl(rs(vj[k] - g))

    def step(self):
        """One 60 Hz step."""
        p, n = self.p, self.n
        ts, tension, damping = F(p["TIMESTEP"]), F(p["TENSION"]), F(p["DAMPING"])
        self.prev = [list(q) for q in self.cur]
        h = rs(ts * F(1e-4))
        self.time = rs(h + self.time)
        if self.time > 10.0:
            self.time = 0.0
            self.wraps += 1
        stiff = rs(tension * 10.0)
        pert = F(p["PERTURBATION"])
        for s in range(self.s):
            for q in range(n):
                i = s * n + q
                if q > 0:
                    self._spring(i, i - 1, 1, tension)
                if q > 1:
                    self._spring(i, i - 2, 2, stiff)
                if s > 0:
                    self._spring(i, i - n, 1, tension)
                if s > 1:
                    self._spring(i, i - 2 * n, 2, stiff)
                v = self.vel[i]
                for k in range(3):
                    self.counter = (self.counter + 1) & 0xFFFFFFFF
                    v[k] = fl(rs(v[k] + fl(rs(noise(self.counter) * pert))))
        drag = rs(damping * ts)
        for x, v in zip(self.cur, self.vel):
            for k in range(4):
                x[k] = fl(rs(x[k] + fl(rs(v[k] * h))))
                v[k] = fl(rs(v[k] - fl(rs(v[k] * drag))))
        self._ends(ts)

    def _ends(self, ts):
        _, ey, ez = (F(c) for c in self.p["END"])
        self.phase = fmas(rs(self.time - self.phase), F(0.1), self.phase)
        pull = rs(ts * F(0.02))
        for s in range(self.s):
            a = rs(rs(float(s) / float(self.s)) + self.phase)
            free, anchor = s * self.n, (s + 1) * self.n - 1
            self.vel[free][0] = fl(rs(self.vel[free][0] + pull))
            y = rs(fmas(self.sin(rs(a * 11.0), 0), 0.5, 0.5) * ey)
            z = rs(rs(rs(self.sin(rs(a * 15.0), 1) + 1.0) * 0.5) * ez)
            self.cur[anchor] = [0.0, y, z, 1.0]
            self.vel[anchor] = [0.0] * 4

    def advance(self, dt):
        """Run as many steps as the frame needs; the rest stays in the accumulator."""
        self.acc = rs(self.acc + rs(dt * 60.0))
        steps = 0
        while self.acc > 1.0:
            self.step()
            self.acc = rs(self.acc - 1.0)
            steps += 1
        return steps

    def control_points(self):
        """Points handed to the surface job: interpolated, then thinned near the anchor."""
        a, b = self.acc, rs(1.0 - self.acc)
        shift = F(self.p["FFD_PARAM_1"])
        out = []
        for p, c in zip(self.prev, self.cur):
            q = [fl(rs(fl(rs(u * b)) + fl(rs(v * a)))) for u, v in zip(p, c)]
            d = rs(q[0] - shift)
            if d < 0:
                cos, t = self.sin(0.0, 1), 0.0
            else:
                cos, t = self.sin(rs(d * F(math.pi / 2)), 1), min(rs(d / 5.0), 1.0)
            r = rs(1.0 - t)
            k = rs(rs(r * r) * fmas(r, -2.0, 3.0))
            g = rs(F(1.3) - rs(cos * k))
            out.append([q[0], fl(rs(q[1] * g)), fl(rs(q[2] * g)), q[3]])
        return out

    @property
    def lattice_time(self):
        return rs(self.time * 10.0)
