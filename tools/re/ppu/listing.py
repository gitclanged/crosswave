"""Write an annotated listing of a PRX's code: functions, calls, data
references (relocated lis/addi pairs, TOC loads), strings and floats.

    python -I listing.py MODULE.prx OUT.lst

The output contains the vendor's code: keep it outside the repository.
"""

import bisect
import os
import re
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ppcdis  # noqa: E402
import prx  # noqa: E402


class Module:
    def __init__(self, path):
        self.p = p = prx.load(path)
        self.opd = {}  # opd address -> code address
        for a, (t, v) in p.relocs.items():
            if t == 1 and p.u32(a + 4) == p.toc and (a + 4) in p.relocs:
                self.opd[a] = v
        self.text_end = self._text_end()
        self.calls, self.datarefs = {}, {}
        self.ins = {}
        self._scan()
        self.funcs = sorted(self._functions())
        self.names = {}
        self._import_stubs()

    def _text_end(self):
        hi = max(self.opd.values())
        a = hi
        last = hi
        while a < self.p.segs[0].vaddr + self.p.segs[0].filesz:
            w = self.p.u32(a)
            if w == 0x4E800020:
                last = a
            if a - last > 0x4000:
                break
            a += 4
        return last + 4

    def _scan(self):
        for a in range(0, self.text_end, 4):
            w = self.p.u32(a)
            m, o = ppcdis.decode(w, a)
            self.ins[a] = (w, m, o)
            if m == "bl":
                self.calls.setdefault(int(o, 16), []).append(a)
            for off in (a + 2, a):
                r = self.p.relocs.get(off)
                if r and r[0] in (4, 57, 1):
                    self.datarefs.setdefault(r[1], []).append(a)

    def _functions(self):
        f = set(self.opd.values()) | {t for t in self.calls if t < self.text_end}
        return {x for x in f if x < self.text_end}

    def _import_stubs(self):
        for lib in self.p.imports:
            for nid, slot in lib.funcs.items():
                stub = self.p.u32(slot)
                # slot holds the OPD/stub; code stubs load the slot address
                self.names[slot] = f"{lib.name}.{nid:08x}"
        for f in list(self.funcs):
            for a in range(f, f + 24, 4):
                for off in (a + 2,):
                    r = self.p.relocs.get(off)
                    if r and r[1] in self.names and r[1] not in self.opd:
                        self.names[f] = "imp." + self.names[r[1]]

    def func_of(self, a):
        i = bisect.bisect_right(self.funcs, a) - 1
        return self.funcs[i]

    def describe(self, v):
        p = self.p
        if v in self.names:
            return self.names[v]
        if v in self.opd:
            return f"opd->{self.opd[v]:#x}"
        if v < self.text_end:
            return f"code {v:#x}"
        end = max(s.vaddr + s.filesz for s in p.segs)
        if v >= end:
            return "bss"
        s = p.cstr(v)
        if len(s) >= 2 and all(32 <= c < 127 or c in (9, 10, 13) for c in s):
            return repr(s.decode())
        if v % 4 == 0:
            w = p.u32(v)
            return f"[{w:#x} {p.f32(v):.9g}]"
        return ""

    def note(self, a):
        w, m, o = self.ins[a]
        r = self.p.relocs.get(a + 2)
        if r and r[0] in (4, 57):
            return f"{r[1]:#x} {self.describe(r[1])}"
        if r and r[0] == 6:
            return f"ha {r[1]:#x}"
        mm = re.search(r", (-?\w+)\(r2\)$", o)
        if mm and m in ("lwz", "ld", "lfs", "lfd"):
            slot = self.p.toc + int(mm.group(1), 0)
            v = self.p.u32(slot)
            return f"toc[{slot:#x}]={v:#x} {self.describe(v)}"
        if m == "bl":
            t = int(o, 16)
            return self.names.get(t, "")
        return ""

    def write(self, out):
        fs = set(self.funcs)
        targets = set()
        for a, (w, m, o) in self.ins.items():
            if m.startswith("b") and m != "bl" and "0x" in o:
                targets.add(int(o.split(", ")[-1], 16))
        rev = {}
        for k, v in self.opd.items():
            rev.setdefault(v, []).append(k)
        with open(out, "w", encoding="utf-8", newline="\n") as f:
            for a in range(0, self.text_end, 4):
                w, m, o = self.ins[a]
                if a in fs:
                    c = self.calls.get(a, [])
                    f.write(f"\n### {a:#x} {self.names.get(a, '')} callers={[hex(x) for x in c[:12]]}")
                    for k in rev.get(a, []):
                        refs = [hex(x) for x, (t, v) in self.p.relocs.items() if v == k and t == 1]
                        f.write(f" opd={k:#x} refs={[hex(x) for x in self.datarefs.get(k, [])][:6]} ptrs={refs[:6]}")
                    f.write("\n")
                lab = ">" if a in targets else " "
                n = self.note(a)
                f.write(f"{a:06x}{lab} {m:9s} {o:34s}{' ; ' + n if n else ''}\n")


if __name__ == "__main__":
    m = Module(sys.argv[1])
    print(f"{m.p.name}: toc={m.p.toc:#x} text_end={m.text_end:#x} functions={len(m.funcs)}")
    bad = sum(1 for a, (w, n, o) in m.ins.items() if n == ".long" and w)
    print(f"undecoded non-zero words: {bad}")
    m.write(sys.argv[2])
