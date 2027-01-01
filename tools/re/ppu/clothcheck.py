"""Runs the console's own cloth code in the interpreter next to our reference and
compares every float.

    python -I clothcheck.py custom_render_plugin.prx [--vsh vsh.elf] [--steps N]
                            [--menu LINE1.mnu] [--frames DT,DT,...] [--est-bits B] [--json OUT_DIR]

The module must be the user's own decrypted copy. Nothing from it is kept unless
--json is given; that output contains console data and must stay out of the repository.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import struct
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ppcemu  # noqa: E402
from cloth import Cloth  # noqa: E402
from console import Console  # noqa: E402

# code addresses in custom_render_plugin (firmware 4.x), module base 0
STEP, UPDATE, LATTICE_UPDATE = 0x4BED0, 0x4F814, 0x4A220
STATES = {0: (0x95A40, 0x96B2C), 1: (0x97C18, 0x98D04), 2: (0x99DF0, 0x9AEDC)}
OFF = {"DAMPING": 0x274, "LENGTH": 0x278, "TENSION": 0x27C, "TIMESTEP": 0x294, "PERTURBATION": 0x298}
# Made up, for a run without --menu. Any values do, because both sides get the same ones.
PARAMS = {"DAMPING": 0.0002, "LENGTH": 0.32, "TENSION": 0.22, "TIMESTEP": 2.5, "PERTURBATION": 0.08,
          "END": (2.0, 0.5, 0.3), "FFD_PARAM_1": -1.1}  # fmt: skip


def menu(path):
    """Cloth settings from the user's own LINE1.mnu."""
    rows = (x.strip().split(":") for x in open(path, encoding="latin-1"))
    v = {r[0]: float(r[2]) for r in rows if len(r) > 2}
    return {k: v[k] for k in OFF} | {"END": tuple(v[f"END {c}"] for c in "XYZ"), "FFD_PARAM_1": v["FFD PARAM 1"]}


class Bench(Console):
    """The console side: builds a `lines` object and runs the real functions on it."""

    def __init__(self, *a, **k):
        super().__init__(*a, **k)
        self.lattice_calls = []
        self.hook(LATTICE_UPDATE, lambda c: self.lattice_calls.append(c.F[1]))

    def lines(self, pos, vel, params, n=19, s=19):
        """Build a `lines` object the way the constructor and the state loader leave it."""
        c = self.cpu
        o = c.alloc(0x2F0)
        lat = c.alloc(0xD0)
        c.w32(o, lat)
        c.w32(o + 0x2C, n)
        c.w32(o + 0x30, s)
        for off, data in ((0x40, pos), (0xA0, pos), (0xD0, pos), (0x160, vel)):
            a = c.alloc(16 * n * s)
            c.w32(o + off, n * s)
            c.w32(o + off + 4, a)
            c.wv(a, [v for p in data for v in p])
        for k, off in OFF.items():
            c.wf(o + off, params[k])
        c.wv(o + 0x2A0, list(params["END"]) + [0.0])
        c.wf(lat + 0xAC, params["FFD_PARAM_1"])
        return o

    def arr(self, o, off):
        c = self.cpu
        n, a = c.u32(o + off), c.u32(o + off + 4)
        v = c.rv(a, 4 * n)
        return [list(v[i : i + 4]) for i in range(0, 4 * n, 4)]


def ulps(a, b):
    def k(x):
        i = struct.unpack(">i", struct.pack(">f", x))[0]
        return i if i >= 0 else -(i & 0x7FFFFFFF)

    return abs(k(a) - k(b))


def compare(tag, got, want):
    worst = ma = bad = 0
    for p, q in zip(got, want):
        for a, b in zip(p, q):
            if a != b:
                bad += 1
                worst = max(worst, ulps(a, b))
                ma = max(ma, abs(a - b))
    print(f"  {tag:<11} {len(got) * 4} floats, different {bad}, max {worst} ulp, max abs {ma:.3g}")
    return bad


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("module")
    ap.add_argument("--vsh")
    ap.add_argument("--steps", type=int, default=3)
    ap.add_argument("--state", type=int, default=1)
    ap.add_argument("--est-bits", type=int)
    ap.add_argument("--own-sin", action="store_true", help="reference uses the host's sine")
    ap.add_argument("--frames", help="comma separated frame times: check the whole frame update")
    ap.add_argument("--time", type=float, default=0.0, help="start clock value")
    ap.add_argument("--set", action="append", default=[], help="KEY=VALUE override")
    ap.add_argument("--menu", help="take the settings from this LINE1.mnu")
    ap.add_argument("--json")
    a = ap.parse_args()
    con = Bench(a.module, a.vsh, est_bits=a.est_bits)
    c = con.cpu
    pa, va = STATES[a.state]
    pos = [list(c.rv(pa + 12 * i, 3)) + [1.0] for i in range(361)]
    vel = [list(c.rv(va + 12 * i, 3)) + [0.0] for i in range(361)]
    params = menu(a.menu) if a.menu else dict(PARAMS)
    for kv in a.set:
        k, v = kv.split("=")
        params[k] = float(v)
    o = con.lines(pos, vel, params)
    ref = Cloth(pos, vel, params, sin=None if a.own_sin else con.sin)
    c.wf(o + 0x2C0, a.time)
    c.wf(o + 0x2C4, a.time)
    ref.time = ref.phase = ppcemu.rs(a.time)
    first = {"pos": [p[:] for p in pos], "vel": [v[:] for v in vel], "params": params, "time": a.time}
    bad = 0
    t0 = time.time()
    frames = [float(x) for x in a.frames.split(",")] if a.frames else None
    c.count = 0
    if frames:
        for dt in frames:
            con.cpu.call(UPDATE, [o], [ppcemu.rs(dt)])
            n = ref.advance(ppcemu.rs(dt))
            print(f"frame dt={dt}: reference ran {n} step(s), accumulator {ref.acc!r} vs {c.rf(o + 0x2CC)!r}")
            bad += ref.acc != c.rf(o + 0x2CC)
            bad += compare("control pts", con.arr(o, 0x40), ref.control_points())
            bad += con.lattice_calls[-1] != ref.lattice_time
    else:
        for _ in range(a.steps):
            con.cpu.call(STEP, [o])
            ref.step()
    print(f"{c.count} instructions in {time.time() - t0:.1f} s, estimates used: {c.estimates}")
    for tag, off, want in (("previous", 0xA0, ref.prev), ("positions", 0xD0, ref.cur), ("velocities", 0x160, ref.vel)):
        bad += compare(tag, con.arr(o, off), want)
    for tag, off, want in (("time", 0x2C0, ref.time), ("phase", 0x2C4, ref.phase)):
        v = c.rf(o + off)
        bad += v != want
        print(f"  {tag:<11} {v!r} vs {want!r}")
    bad += c.u32(o + 0x2D4) != ref.counter
    print(f"  counter     {c.u32(o + 0x2D4)} vs {ref.counter}")
    print("BIT-EXACT" if not bad else f"{bad} differences")
    if a.json:
        os.makedirs(a.json, exist_ok=True)
        name = f"cloth_state{a.state}_{'frames%d' % len(frames) if frames else 'steps%d' % a.steps}_t{a.time:g}.json"
        out = {"input": first, "frames": frames, "steps": None if frames else a.steps, "est_bits": a.est_bits,
               "output": {"previous": con.arr(o, 0xA0), "current": con.arr(o, 0xD0), "velocity": con.arr(o, 0x160),
                          "control_points": con.arr(o, 0x40) if frames else None, "time": c.rf(o + 0x2C0),
                          "phase": c.rf(o + 0x2C4), "accumulator": c.rf(o + 0x2CC), "counter": c.u32(o + 0x2D4),
                          "lattice_time": con.lattice_calls[-1] if con.lattice_calls else None}}  # fmt: skip
        with open(os.path.join(a.json, name), "w") as f:
            json.dump(out, f)
        print("wrote", name)
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
