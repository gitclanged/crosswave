"""Runs the firmware's own fragment programs and compares them with refframe.rs.

    rustc -O --edition 2024 -o refframe refframe.rs
    python -I -B verify.py LINES_DIR path/to/refframe [cases]

LINES_DIR is an unpacked lines.qrc from your own firmware file. Programs and settings are read from it. Random inputs,
fixed seed. Prints the largest differences in output steps (1/255). Standard library only.
"""

import math
import os
import random
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import presets  # noqa: E402
from rsxdis import Shader  # noqa: E402
from rsxfp import run  # noqa: E402


def ask(exe, requests):
    text = "\n".join(" ".join(map(str, r)) for r in requests) + "\n"
    out = subprocess.run([exe, "eval"], input=text, capture_output=True, text=True, check=True).stdout
    return [[float(v) for v in line.split()] for line in out.splitlines()]


def table_samplers(exe, hdr):
    """Both 128 x 128 tables as the plug-in fills them: see the table section of frame-pipeline.md."""
    rows = ask(exe, [("table", *hdr, i) for i in range(127)])
    tone, bright = [r[0] for r in rows], [r[1] for r in rows]

    def bilinear(texel):
        def sample(s, t):
            u, v = s - 0.5, t - 0.5
            i, j = math.floor(u), math.floor(v)
            fu, fv = u - i, v - j
            at = lambda a, b: texel(min(max(a, 0), 126), min(max(b, 0), 126))
            a, b, c, d = at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)
            return [(p * (1 - fu) + q * fu) * (1 - fv) + (r * (1 - fu) + w * fu) * fv for p, q, r, w in zip(a, b, c, d)]
        return sample

    first = bilinear(lambda col, row: (tone[col], tone[row], tone[col], tone[row]))
    second = bilinear(lambda col, row: (tone[col], bright[max(col, row)], tone[col], bright[max(col, row)]))
    return first, second


def main():
    lines, exe = sys.argv[1], os.path.abspath(sys.argv[2])
    cases = int(sys.argv[3]) if len(sys.argv) > 3 else 400
    rng = random.Random(1)
    load = lambda name: Shader(os.path.join(lines, "lib", *name.split("/")))

    composite = load("moyou/LinesController.fpo")
    settings = {name: presets.hdr(lines, name) for name in ("day", "night")}
    for name, preset in settings.items():
        hdr = (preset["EXPOSURE"], preset["WHITE"], preset["THRESH"])
        first, second = table_samplers(exe, hdr)
        asked, got = [], []
        for _ in range(cases):
            low, high, n = rng.random(), rng.random(), rng.randrange(8)
            d = 0.5 * high + low / 32
            back = [rng.random() for _ in range(3)]
            h, v = [rng.random() for _ in range(3)], [rng.random() for _ in range(3)]
            light = [d * h[k] + back[k] * v[k] for k in range(3)]
            if max(light) < 0.19:
                continue  # below this the real table mixes in its NaN entry
            asked.append(("composite", *hdr, *light, n))
            out = run(composite, {"WPOS": (10.5, 20.5, 0, 1), "TC0": (0.5, 0.5, 0, 1), "TC2": (*v, 1), "TC3": (*h, 1)},
                      {"_ScreenOffset": (0.25, 0.25), "_ScreenSizeRecip": (1 / 1280, 1 / 720)},
                      {0: lambda s, t: (low, high, 0, 0), 1: lambda s, t: (*back, 1),
                       13: lambda s, t: (n / 255, n / 255, n / 255, 0), 14: second, 15: first})[0]
            got.append(out)
        want = ask(exe, asked)
        colour = max(abs(a[k] - b[k]) for a, b in zip(got, want) for k in range(3))
        alpha = max(abs(a[3] - b[3]) for a, b in zip(got, want))
        print(f"composite, {name}: {len(got)} cases, colour {colour * 255:.4f}, strength {alpha * 255:.4f}")

    day = settings["day"]
    source = load("glutils/GlareSourcePre.fpo")
    uniforms = {"_Exposure": day["EXPOSURE"], "_WhiteSqrRcp": 1 / day["WHITE"] ** 2}
    texels = [[rng.random() for _ in range(4)] for _ in range(cases)]
    want = ask(exe, [("source", *t) for t in texels])
    worst = 0.0
    for t, w in zip(texels, want):
        out = run(source, {"TC0": (0.5, 0.5, 0, 1)}, uniforms, {0: lambda s, _: t})[0]
        worst = max(worst, *(abs(out[k] - w[k]) for k in range(3)))
    print(f"glare source: {cases} cases, {worst * 255:.4f}")

    gaussian = load("glutils/Gaussian.fpo")
    halves = ask(exe, [("kernel", day[channel]) for channel in "RGB"])
    uniforms = {f"_Weights{i}": tuple(h[i] if i < len(h) else 0.0 for h in halves) + (0.0,) for i in range(8)}
    print("kernels, centre first:", [[round(v, 6) for v in h] for h in halves])
    worst = 0.0
    for _ in range(max(1, cases // 10)):
        strip = [[rng.random() for _ in range(3)] for _ in range(15)]
        step = 1 / 128
        taps = {"TC0": (0.0, 0.0, 0, 1)} | {f"TC{i}": (i * step, 0.0, -i * step, 0.0) for i in range(1, 8)}
        out = run(gaussian, taps, uniforms, {0: lambda s, t: (*strip[round(s / step) + 7], 0.0)})[0]
        for k, h in enumerate(halves):
            total = sum(h[abs(i)] * strip[i + 7][k] for i in range(1 - len(h), len(h)))
            worst = max(worst, abs(out[k] - total))
    print(f"blur: {worst * 255:.4f}")

    weights = ask(exe, [("weights", day["LEVEL"], day["POW"])])[0]
    accumulate, apply = load("glutils/AccGlare.fpo"), load("glutils/ToneApplyDisplay.fpo")
    worst = [0.0, 0.0]
    for _ in range(cases):
        g, n, w = [rng.random() for _ in range(3)], rng.randrange(8), rng.choice(weights)
        out = run(accumulate, {"TC0": (0.5, 0.5, 0, 1)}, {"_Weight": w}, {0: lambda s, t: (*g, 0.0)})[0]
        worst[0] = max(worst[0], *(abs(out[k] - w * g[k]) for k in range(3)))
        out = run(apply, {"TC0": (0.5, 0.5, 0, 1), "WPOS": (3.5, 4.5, 0, 1)}, {"_GlareWeight": 1.0},
                  {1: lambda s, t: (*g, 0.0), 13: lambda s, t: (n / 255, n / 255, n / 255, 0)})[0]
        worst[1] = max(worst[1], *(abs(out[k] - (g[k] - n / 8 / 255)) for k in range(3)))
    print("level weights, day:", [round(w, 6) for w in weights])
    print(f"accumulate: {worst[0] * 255:.4f}, final addition: {worst[1] * 255:.4f}")


if __name__ == "__main__":
    main()
