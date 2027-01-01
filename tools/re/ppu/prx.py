"""Loader for decrypted PS3 PRX modules (ELF64 big-endian, PowerPC64).

Produces a flat memory image with the module's own relocations applied at a
chosen base, plus the import and export tables. Standard library only.
"""

import struct
from dataclasses import dataclass, field

R_ADDR32, R_ADDR16_LO, R_ADDR16_HI, R_ADDR16_HA = 1, 4, 5, 6
R_REL24, R_REL14, R_ADDR64, R_REL64, R_ADDR16_LO_DS = 10, 11, 38, 44, 57


@dataclass
class Segment:
    vaddr: int
    filesz: int
    memsz: int
    offset: int
    flags: int


@dataclass
class Library:
    name: str
    funcs: dict = field(default_factory=dict)  # nid -> address
    vars: dict = field(default_factory=dict)


@dataclass
class Prx:
    mem: bytearray
    segs: list
    name: str
    toc: int
    exports: list
    imports: list
    relocs: dict  # address -> (type, target value)
    stubs: dict  # stub code address -> "lib:nid"

    def u32(self, a):
        return struct.unpack_from(">I", self.mem, a)[0]

    def f32(self, a):
        return struct.unpack_from(">f", self.mem, a)[0]

    def cstr(self, a):
        end = self.mem.find(b"\0", a)
        return bytes(self.mem[a:end])


def load(path, slack=0x10000, base=0):
    """`base` moves the whole module, so several can share one memory image."""
    data = open(path, "rb").read()
    if data[:4] != b"\x7fELF" or data[4:6] != b"\x02\x02":
        raise ValueError("not a big-endian ELF64 file")
    phoff = struct.unpack_from(">Q", data, 32)[0]
    phnum = struct.unpack_from(">H", data, 56)[0]
    segs, reloc_ph, info_off = [], [], None
    for i in range(phnum):
        ptype, flags, off, va, pa, fs, ms, _ = struct.unpack_from(">IIQQQQQQ", data, phoff + 56 * i)
        if ptype == 1:
            if not segs:
                info_off = pa
            segs.append(Segment(va + base, fs, ms, off, flags))
        elif ptype == 0x700000A4:
            reloc_ph.append((off, fs))
    size = max(s.vaddr + s.memsz for s in segs) + slack
    mem = bytearray(size)
    for s in segs:
        mem[s.vaddr : s.vaddr + s.filesz] = data[s.offset : s.offset + s.filesz]

    relocs = {}
    for off, fs in reloc_ph:
        for o in range(off, off + fs, 24):
            r_off, _unk, iv, ia, rtype, ptr = struct.unpack_from(">QHBBIQ", data, o)
            where = segs[ia].vaddr + r_off
            value = ptr if iv == 0xFF else segs[iv].vaddr + ptr
            relocs[where] = (rtype, value)
            _apply(mem, where, rtype, value)

    info = segs[0].vaddr + (info_off - segs[0].offset)
    name = bytes(mem[info + 4 : info + 32]).split(b"\0")[0].decode()
    toc, es, ee, is_, ie = struct.unpack_from(">5I", mem, info + 32)
    u32 = lambda a: struct.unpack_from(">I", mem, a)[0]
    exports, imports, stubs = [], [], {}

    def text(a):
        return bytes(mem[a : mem.find(b"\0", a)]).decode("latin-1") if a else ""

    a = es
    while a < ee:
        n = mem[a] or 0x1C
        nf, nv = struct.unpack_from(">HH", mem, a + 6)
        nm, nids, addrs = struct.unpack_from(">3I", mem, a + 16)
        lib = Library(text(nm))
        for i in range(nf):
            lib.funcs[u32(nids + 4 * i)] = u32(addrs + 4 * i)
        for i in range(nf, nf + nv):
            lib.vars[u32(nids + 4 * i)] = u32(addrs + 4 * i)
        exports.append(lib)
        a += n
    a = is_
    while a < ie:
        n = mem[a] or 0x2C
        nf, nv = struct.unpack_from(">HH", mem, a + 6)
        nm, nids, addrs, vn, vs = struct.unpack_from(">5I", mem, a + 16)
        lib = Library(text(nm))
        for i in range(nf):
            nid, slot = u32(nids + 4 * i), addrs + 4 * i
            lib.funcs[nid] = slot
            stubs[u32(slot)] = f"{lib.name}:{nid:08x}"
        for i in range(nv):
            lib.vars[u32(vn + 4 * i)] = vs + 4 * i
        imports.append(lib)
        a += n
    return Prx(mem, segs, name, toc, exports, imports, relocs, stubs)


def _apply(mem, a, t, v):
    if t == R_ADDR32:
        struct.pack_into(">I", mem, a, v & 0xFFFFFFFF)
    elif t == R_ADDR16_LO:
        struct.pack_into(">H", mem, a, v & 0xFFFF)
    elif t == R_ADDR16_HI:
        struct.pack_into(">H", mem, a, (v >> 16) & 0xFFFF)
    elif t == R_ADDR16_HA:
        struct.pack_into(">H", mem, a, ((v + 0x8000) >> 16) & 0xFFFF)
    elif t == R_REL24:
        w = struct.unpack_from(">I", mem, a)[0]
        struct.pack_into(">I", mem, a, (w & ~0x03FFFFFC) | ((v - a) & 0x03FFFFFC))
    elif t == R_REL14:
        w = struct.unpack_from(">I", mem, a)[0]
        struct.pack_into(">I", mem, a, (w & ~0xFFFC) | ((v - a) & 0xFFFC))
    elif t == R_ADDR64:
        struct.pack_into(">Q", mem, a, v)
    elif t == R_REL64:
        struct.pack_into(">Q", mem, a, (v - a) & (2**64 - 1))
    elif t == R_ADDR16_LO_DS:
        h = struct.unpack_from(">H", mem, a)[0]
        struct.pack_into(">H", mem, a, (h & 3) | (v & 0xFFFC))
    else:
        raise ValueError(f"unsupported relocation type {t} at {a:#x}")
