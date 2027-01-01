"""Runs the plug-in's real frame code in ppuemu.py and prints every command it would send to the graphics chip.

    python -I -B trace.py PRX_DIR LINES_DIR [1280x720] [day|night|KEY=VALUE ...]

PRX_DIR holds your own decrypted custom_render_plugin.prx and qglbase.prx (firmware 4.93), LINES_DIR an unpacked
lines.qrc, from which the settings of the preset are read. Nothing is drawn: the graphics library is replaced by a
recorder, so the trace shows targets, states, textures and uniforms, and the program objects are real. The display
buffer is made with the library calls and the description that the plug-in uses for it, inverted rows included. No
surface mesh exists, so the wave target is set up and cleared but receives no triangles. Neither the month pictures nor
the particles are loaded. Ends with a comparison of the tables in memory with the formulas in frame-pipeline.md. The
output describes vendor code: keep it outside the repository. Standard library only.
"""

import hashlib
import math
import os
import struct
import sys
from collections import Counter

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import presets  # noqa: E402
from ppuemu import M32, Emu, s32, sgl  # noqa: E402

QGL = 0x200000  # load address of qglbase.prx; the plug-in itself is loaded at 0

PRESETS = ("day", "night")
# Offsets of the setting objects inside the HDR menu object.
FIELDS = dict(ENABLED=0xC0, EXPOSURE=0x120, WHITE=0x180, LEVEL=0x1E0, THRESH=0x240, R=0x2A0, G=0x300, B=0x360,
              POW=0x3C0, TEXSIZE=0x420, MAXMIP=0x480, GLARE=0x4E0, GLARE_ONLY=0x540, TONEBEFORE=0x5A0, BLUR=0x600)
INTEGERS = {"ENABLED", "TEXSIZE", "MAXMIP", "GLARE", "GLARE_ONLY", "TONEBEFORE", "BLUR"}

TEXTURE_FORMATS = {0x85: "RGBA8", 0x9A: "RGBA16F", 0x9B: "RGBA32F", 0x9F: "RG16F"}
TARGET_FORMATS = {8: "RGBA8", 11: "RGBA16F", 12: "RGBA32F"}
WRAP = {1: "repeat", 2: "mirror", 3: "edge", 4: "border", 5: "clamp"}
MIN_FILTER = {1: "nearest", 2: "linear", 3: "nearest-mip", 5: "nearest-mip-linear", 6: "linear-mip", 7: "convolution"}
QUIET = {"NopCommand", "TimeStamp", "InvalidateVertexCache", "WriteBackEndLabel", "WriteCommandLabel", "WaitLabel",
         "FrequencyDividerOperation", "TextureBorderColor", "AntiAliasingControl", "ColorMaskMrt", "LogicOpEnable",
         "StencilTestEnable", "CullFaceEnable", "DepthTestEnable", "DepthMask"}

LIBC = """memcpy memmove memset memcmp memchr strlen strcmp strncmp powf sinf cosf tanf sqrtf expf logf floorf
acosf asinf atan2f ceilf fmodf pow _FSin _FLog sys_ppu_thread_get_id""".split()
GCM = ["cellGcm" + n for n in """AddressToOffset GetTiledPitchSize CgGetUCode CgInitProgram CgGetNamedParameter
CgGetParameterType CgGetParameterResource CgGetParameterReferenced GetControlRegister GetLabelAddress""".split()]
GCM_SET = ["cellGcmSet" + n for n in """AlphaFunc AlphaTestEnable AntiAliasingControl BlendEnable BlendEquation BlendFunc
ClearColor ClearSurface ColorMask ColorMaskMrt CullFaceEnable DepthFunc DepthMask DepthTestEnable DitherEnable
DrawArrays DrawIndexArray DrawInlineArray FragmentProgram FragmentProgramParameter FrequencyDividerOperation
InvalidateVertexCache LogicOpEnable NopCommand Scissor StencilTestEnable Surface Texture TextureAddress
TextureBorderColor TextureControl TextureFilter TimeStamp TransferImage VertexDataArray VertexProgram
VertexProgramParameter Viewport WaitLabel WriteBackEndLabel WriteCommandLabel""".split()]


def import_id(name):
    """Import numbers are a salted hash of the function name; every open PS3 toolchain computes them this way."""
    salt = bytes.fromhex("6759659904250490566427499489741A")
    return struct.unpack("<I", hashlib.sha1(name.encode() + salt).digest()[:4])[0]


def system_library(e, lines_dir):
    """The functions the two modules import from the system, as far as this path needs them."""
    hle = e.hle

    def arg(i):
        return e.r[3 + i] & M32

    def take(a, n):
        return bytes(e.m[a : a + n])

    def put(a, data):
        e.m[a : a + len(data)] = data

    def order(a, b):
        return (a > b) - (a < b)

    def maths(fn, single=True):
        def call(_):
            try:
                x = fn()
            except (ValueError, OverflowError):
                x = math.nan
            e.f[1] = sgl(x) if single else x
        return call

    hle["memcpy"] = hle["memmove"] = lambda _: put(arg(0), take(arg(1), arg(2)))
    hle["memset"] = lambda _: put(arg(0), bytes([arg(1) & 255]) * arg(2))
    hle["memcmp"] = lambda _: order(take(arg(0), arg(2)), take(arg(1), arg(2)))
    hle["strlen"] = lambda _: len(e.cstr(arg(0)))
    hle["strcmp"] = lambda _: order(e.cstr(arg(0)), e.cstr(arg(1)))
    hle["strncmp"] = lambda _: order(e.cstr(arg(0))[: arg(2)], e.cstr(arg(1))[: arg(2)])

    def memchr(_):
        i = take(arg(0), arg(2)).find(bytes([arg(1) & 255]))
        return 0 if i < 0 else arg(0) + i
    hle["memchr"] = memchr

    for name in ("sin", "cos", "tan", "sqrt", "exp", "log", "floor", "ceil", "acos", "asin"):
        hle[name + "f"] = maths(lambda fn=getattr(math, name): fn(e.f[1]))
    hle["powf"] = maths(lambda: e.f[1] ** e.f[2])
    hle["atan2f"] = maths(lambda: math.atan2(e.f[1], e.f[2]))
    hle["fmodf"] = maths(lambda: math.fmod(e.f[1], e.f[2]))
    hle["pow"] = maths(lambda: e.f[1] ** e.f[2], single=False)
    hle["_FSin"] = maths(lambda: math.sin(e.f[1] + math.pi / 2 * s32(e.r[3])))
    hle["_FLog"] = maths(lambda: math.log(e.f[1]))
    hle["sys_ppu_thread_get_id"] = lambda _: put(arg(0), (1).to_bytes(8, "big")) or 0

    def modf(_):
        fraction, whole = math.modf(e.f[1])
        struct.pack_into(">d", e.m, arg(1), whole)
        e.f[1] = fraction
    hle[0xA713F8CF] = modf

    # Allocators of several libraries. Nothing is ever freed.
    hle["allocator"] = lambda _, name: e.alloc(0x1000)
    for number in (0x83B2CC6F, 0xF58E83A5, 0xE27B3C01):
        hle[number] = lambda _: e.alloc(arg(0))
    hle[0xED3DA02B] = lambda _: e.alloc(arg(0), max(16, arg(1)))
    hle[0x4922A06A] = lambda _: e.alloc(min(arg(3), 0x800000), 0x100000)
    hle[0x4CE8E544] = lambda _: e.alloc(arg(2))
    hle[0x01DFD97E] = lambda _: e.alloc(max(arg(2), arg(3)), 128)
    hle[0xE7C34044] = lambda _: 1
    for number in (0xD84B3689, 0x045E124A, 0x6997B837, 0x8F29A4A4):
        hle[number] = lambda _: 0

    # Shaders and files come from the unpacked lines.qrc.
    e.shader_at, files = {}, {}

    def load_shader(_):
        name = e.cstr(arg(1))
        with open(os.path.join(lines_dir, name), "rb") as f:
            e.r[3] = e.put(f.read(), 128)
        e.shader_at[e.r[3]] = name

    def load_file(_):
        text = arg(2)
        name = e.cstr(text + 4 if e.u32(text + 24) <= 15 else e.u32(text + 4))
        if name not in files:
            path = os.path.join(lines_dir, name)
            files[name] = (0, 0)
            if os.path.isfile(path):
                with open(path, "rb") as f:
                    data = f.read()
                files[name] = (e.put(data, 128), len(data))
        e.w32(arg(0), files[name][0])
        e.w32(arg(0) + 4, files[name][1])

    e.hooks[QGL + 0x5EB78] = load_shader
    e.hooks[QGL + 0x497F4] = load_file

    def grow_pool(_):
        """The graphics heaps normally receive their memory from the system at start-up."""
        video = bool(e.u32(arg(2)) & 2)
        size, block, node = max(arg(1), 0x400000 if video else 0x200000), None, e.alloc(0x30, 16)
        block = e.alloc(size, 0x10000)
        e.w32(node + 0x10, block)
        e.w32(node + 0x14, block + size)
        if video:
            head = arg(0) + 0x34
            last = e.u32(head + 4)
            e.w32(node, head), e.w32(node + 4, last), e.w32(head + 4, node), e.w32(last, node)
            e.m[node + 0x18] = 1
            return "continue"
        head = arg(0) + 0x3C
        first = e.u32(head)
        e.w32(node, first), e.w32(node + 4, head), e.w32(head, node), e.w32(first + 4, node)
        e.r[3] = node
    e.hooks[QGL + 0x11F84] = grow_pool


def graphics_library(e):
    hle = e.hle
    control, labels = e.alloc(64), e.alloc(0x1000)

    def arg(i):
        return e.r[3 + i] & M32

    def named_parameter(_):
        program, name = arg(0), e.cstr(arg(1))
        for i in range(e.u32(program + 12)):
            p = program + e.u32(program + 16) + 48 * i
            if e.cstr(program + e.u32(p + 16)) == name:
                return p
        return 0

    def microcode(_):
        program = arg(0)
        e.w32(arg(1), program + e.u32(program + 28))
        e.w32(arg(2), e.u32(program + 24))

    def pitch(_):
        steps = [m << s for s in range(8, 14) for m in (2, 3, 4, 5, 6, 7)] + [0x10000]
        return min((p for p in steps if p >= arg(0)), default=0)

    hle["cellGcmAddressToOffset"] = lambda _: e.w32(arg(1), arg(0)) or 0
    hle["cellGcmGetTiledPitchSize"] = pitch
    hle["cellGcmCgGetUCode"] = microcode
    hle["cellGcmCgInitProgram"] = lambda _: 0
    hle["cellGcmCgGetNamedParameter"] = named_parameter
    for name, offset in (("Type", 0), ("Resource", 4), ("Referenced", 40)):
        hle["cellGcmCgGetParameter" + name] = lambda _, o=offset: e.u32(arg(1) + o) if arg(1) else 0
    hle["cellGcmGetControlRegister"] = lambda _: control
    hle["cellGcmGetLabelAddress"] = lambda _: labels + 16 * (arg(0) & 255)
    hle["sdk"] = lambda _, name: 0


class Recorder:
    def __init__(self, e, width, height):
        self.e, self.size, self.events, self.textures = e, (width, height), [], {}
        self.arrays = {}
        e.hle["sdk"] = self.command
        e.hooks[QGL + 0x21234] = self.marker
        e.hooks[QGL + 0x22598] = self.target
        e.hle[0x39B40DF9] = self.screen

    def add(self, name, *values):
        self.events.append((name, values))

    def marker(self, e):
        self.add("== " + e.cstr(e.r[4] & M32))
        return "continue"

    def target(self, e):
        self.add("-- next target", "rows inverted" if e.r[8] & 255 else "rows in order")
        return "continue"

    def corner(self):
        """Where the first corner of a full-screen quad lies and what it reads."""
        e, at = self.e, [self.arrays.get(k) for k in (0, 8)]
        return "corner {} {} reads {} {}".format(*(f"{v:g}" for a in at for v in e.f32(a, 2))) if all(at) else ""

    def screen(self, e):
        """The system's user interface makes its own picture the target again."""
        self.add("-- screen becomes the target", *self.size)
        e.w32(e.context + 0x190, self.size[0])
        e.w32(e.context + 0x194, self.size[1])
        e.call(QGL + 0x21A1C, e.context, *[e.u32(e.context + 0x90 + 4 * i) for i in range(4)])
        return 0

    def parameter(self, p):
        e = self.e
        for program in e.shader_at:
            if program <= p < program + e.u32(program + 8):
                return e.cstr(program + e.u32(p + 16))
        return hex(p)

    def command(self, e, name):
        r = [x & M32 for x in e.r[3:13]]
        name = name.removeprefix("cellGcmSet")
        if name.startswith(("sdk:", "cellGcm")) or name in QUIET:
            return 0
        if name == "Surface":
            p = r[1]
            self.add("Target", TARGET_FORMATS.get(e.m[p + 2], e.m[p + 2]), f"{e.u16(p + 52)}x{e.u16(p + 54)}",
                     f"at {e.u32(p + 8):#x}", "antialias", e.m[p + 1])
        elif name == "Texture":
            p = r[2]
            code = e.m[p]
            t = dict(format=TEXTURE_FORMATS.get(code & ~0x60, hex(code)), texels=bool(code & 0x40), levels=e.m[p + 1],
                     w=e.u16(p + 8), h=e.u16(p + 10), pitch=e.u32(p + 16), at=e.u32(p + 20), remap=hex(e.u32(p + 4)))
            self.textures[r[1]] = t
            self.add(f"Texture {r[1]}", t["format"], f"{t['w']}x{t['h']}", f"levels {t['levels']}", f"at {t['at']:#x}",
                     "texel coordinates" if t["texels"] else "", "remap", t["remap"])
        elif name == "TextureFilter":
            self.add(f"  filter {r[1]}", "min", MIN_FILTER.get(r[3], r[3]), "mag", MIN_FILTER.get(r[4], "convolution"),
                     "kernel", r[5])
        elif name == "TextureAddress":
            self.add(f"  wrap {r[1]}", *(WRAP.get(w, w) for w in r[2:4]))
        elif name == "TextureControl":
            self.add(f"  control {r[1]}", "anisotropy", (1, 2, 4, 6, 8, 10, 12, 16)[r[5] & 7])
        elif name in ("FragmentProgram", "VertexProgram"):
            self.add(name, e.shader_at.get(r[1], f"built into qglbase, {r[1]:#x}"))
        elif name in ("FragmentProgramParameter", "VertexProgramParameter"):
            p, v = (r[2], r[3]) if name[0] == "F" else (r[1], r[2])
            self.add("  " + self.parameter(p), *(f"{x:.6g}" for x in e.f32(v, 4)))
        elif name == "VertexDataArray":
            self.arrays[r[1]] = r[7] if r[4] and r[5] == 2 else None
        elif name in ("DrawArrays", "DrawIndexArray", "DrawInlineArray"):
            self.add(name, "mode", r[1], self.corner() if r[1] == 8 else "")
        elif name == "Viewport":
            self.add(name, *(s32(x) for x in r[1:5]), "scale", *e.f32(r[7], 2))
        elif name == "Scissor":
            self.add(name, *r[1:5])
        else:
            count = {"BlendFunc": 4, "AlphaFunc": 2, "ClearColor": 1, "ColorMask": 1, "ClearSurface": 1}.get(name, 1)
            self.add(name, *(hex(x) for x in r[1 : 1 + count]))
        return 0


def display_buffer(e, width, height):
    """Makes the screen the default target, with the library calls and the description that the plug-in uses at 0x6124."""
    allocator = e.call(QGL + 0x64E74)
    pitch = (width * 4 + 63) & ~63
    about, texture, target = e.alloc(0x38), e.alloc(0x40), e.alloc(0x20)
    memory = e.alloc(pitch * height)
    for offset, value in ((8, width), (12, height), (0x14, 0x8016), (0x1C, pitch), (0x24, memory), (0x28, memory)):
        e.w32(about + offset, value)
    e.m[about + 0x10] = 8  # eight bits per channel
    e.w32(about + 0x2C, 6)  # bit 2: rows inverted
    e.w32(texture + 0x34, allocator)
    e.call(QGL + 0x2D800, texture, about, 0)
    e.w32(texture + 8, 1000)  # reference count: nobody else owns it
    e.w32(target + 0x10, allocator)
    e.call(QGL + 0x1D900, target)
    e.w32(target + 8, 1000)
    link, handle = e.alloc(8), e.u32(texture + 4) or e.alloc(8)  # the library passes textures by handle
    e.w32(handle, texture), e.w32(handle + 4, 1000), e.w32(texture + 4, handle), e.w32(link, handle)
    e.call(QGL + 0x204A8, target, 0, link)
    e.call(QGL + 0x1E770, target)
    state = e.u32(target + 12)
    if not e.m[state + 0x7C]:
        sys.exit("the screen was not accepted as a target: " + e.cstr(e.u32(state + 0x78)))
    e.call(QGL + 0x1E048, e.context, target)


def start(prx_dir, lines_dir, width, height, settings):
    e = Emu()
    e.names.update({import_id(n): n for n in LIBC + GCM + GCM_SET})
    lib = e.load(os.path.join(prx_dir, "qglbase.prx"), QGL)
    plugin = e.load(os.path.join(prx_dir, "custom_render_plugin.prx"), 0)
    system_library(e, lines_dir)
    graphics_library(e)
    e.link()
    for module in (lib, plugin):
        e.call_opd(module.exports[("", 0xBC9A0086)], 0, 0)
    e.context = e.u32(QGL + 0x6FBDC)
    e.call(QGL + 0x24530, e.context, e.alloc(0x1000))

    heaps = Counter()

    def texture_made(_):
        heaps[e.u32(e.r[4] & M32)] += 1
        return "continue"
    e.hooks[QGL + 0x2AD20] = texture_made
    app = e.alloc(0x400)
    e.call(0x1B980, app)
    e.call(0x1B490, app, width, height)
    del e.hooks[QGL + 0x2AD20]
    e.blocks.clear()
    menu, hdr = e.u32(app + 0x2C), e.u32(app + 0x30)
    controller = e.u32(app + 0x1C) + 0x80
    if not e.u32(controller + 0x400):  # a heap the host provides by name
        heap = heaps.most_common(1)[0][0]
        e.w32(controller + 0x400, heap)
        e.w32(heap + 8, e.u32(heap + 8) + 1000)
    handle = e.alloc(8)
    e.w32(handle, hdr), e.w32(handle + 4, 1000)
    e.w32(menu + 0x6C0, handle)
    e.wf32(menu + 0x6C4, e.f32(app + 0x14))
    for key, offset in FIELDS.items():
        e.m[menu + offset + 0x30] = key in settings
        if key in settings:
            write = e.w32 if key in INTEGERS else e.wf32
            write(menu + offset + 0x38, settings[key])
    e.call(0x25C0C, menu)
    display_buffer(e, width, height)
    e.call(0x1B348, app, width, height)
    return e, app, hdr


def check_tables(e, recorder, hdr):
    exposure, white, threshold = e.f32(hdr + 0x29C), e.f32(hdr + 0x2A0), e.f32(hdr + 0x2A8)

    def tone(i):
        x = i / 127 * 16 * exposure
        return x * (1 + x / white**2) / (1 + x)

    def strength(i):
        return max(tone(i), 1) * (tone(i) - threshold) / 8

    def half(a):
        return struct.unpack(">e", e.m[a : a + 2])[0]

    worst = 0.0
    for unit, first in ((15, lambda c, r: tone(r)), (14, lambda c, r: strength(max(c, r)))):
        t = recorder.textures[unit]
        for row in range(127):
            for column in range(127):
                at = t["at"] + t["pitch"] * row + 4 * column
                for value, want in ((half(at), first(column, row)), (half(at + 2), tone(column))):
                    if value == value:
                        worst = max(worst, abs(value - want) / max(abs(want), 1e-3))
    bad = half(recorder.textures[14]["at"])
    print(f"tables: largest relative difference {worst:.2e}; strength entry 0 is {bad}")
    t = recorder.textures[13]
    texels = [bytes(e.m[t["at"] + t["pitch"] * y + 4 * x :][:4]) for y in range(32) for x in range(32)]
    print("noise bytes:", sorted({p[0] for p in texels}), "alpha:", sorted({p[3] for p in texels}),
          "r = g = b:", all(p[0] == p[1] == p[2] for p in texels))


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    width, height = 1280, 720
    settings = dict(presets.hdr(sys.argv[2], "day"), ENABLED=1, GLARE=1, GLARE_ONLY=0, TONEBEFORE=1, BLUR=0)
    for a in sys.argv[3:]:
        if a in PRESETS:
            settings.update(presets.hdr(sys.argv[2], a))
        elif "=" in a:
            key, value = a.split("=")
            settings[key] = int(value) if key in INTEGERS else float(value)
        else:
            width, height = map(int, a.split("x"))
    e, app, hdr = start(sys.argv[1], sys.argv[2], width, height, settings)
    print(f"glare {e.u32(hdr + 0x15C)}x{e.u32(hdr + 0x160)}, {e.u32(hdr + 0x1C4)} levels")
    recorder = Recorder(e, width, height)
    print("== background update")
    e.call(0x27D64, e.u32(app + 0x1C), f=(1 / 60,))
    recorder.add("== frame")
    e.call(0x1B184, app)
    for name, values in recorder.events:
        print(name, *(v for v in values if v != ""))
    check_tables(e, recorder, hdr)
    if e.unresolved:
        print("imports answered with 0:", dict(e.unresolved))


if __name__ == "__main__":
    main()
