"""PowerPC64 + VMX (Cell PPU) disassembler.

`decode(word, addr)` returns (mnemonic, operand-string). Written from the
public PowerPC ISA; covers the integer, floating-point, AltiVec and Cell
unaligned-vector instructions. Unknown words come back as ".long".
"""


def sx(v, bits):
    return v - (1 << bits) if v & (1 << (bits - 1)) else v


_X31 = {
    0: ("cmp", "cmp"), 32: ("cmpl", "cmp"), 4: ("tw", "trap"), 68: ("td", "trap"),
    19: ("mfcr", "mfcr"), 144: ("mtcrf", "mtcrf"), 339: ("mfspr", "mfspr"), 467: ("mtspr", "mtspr"),
    371: ("mftb", "mfspr"), 83: ("mfmsr", "d"),
    20: ("lwarx", "dab"), 84: ("ldarx", "dab"), 150: ("stwcx.", "dab"), 214: ("stdcx.", "dab"),
    21: ("ldx", "dab"), 53: ("ldux", "dab"), 23: ("lwzx", "dab"), 55: ("lwzux", "dab"),
    87: ("lbzx", "dab"), 119: ("lbzux", "dab"), 279: ("lhzx", "dab"), 311: ("lhzux", "dab"),
    343: ("lhax", "dab"), 375: ("lhaux", "dab"), 341: ("lwax", "dab"), 373: ("lwaux", "dab"),
    149: ("stdx", "dab"), 181: ("stdux", "dab"), 151: ("stwx", "dab"), 183: ("stwux", "dab"),
    215: ("stbx", "dab"), 247: ("stbux", "dab"), 407: ("sthx", "dab"), 439: ("sthux", "dab"),
    532: ("ldbrx", "dab"), 660: ("stdbrx", "dab"), 534: ("lwbrx", "dab"), 662: ("stwbrx", "dab"),
    790: ("lhbrx", "dab"), 918: ("sthbrx", "dab"), 597: ("lswi", "dab"), 725: ("stswi", "dab"),
    533: ("lswx", "dab"), 661: ("stswx", "dab"),
    535: ("lfsx", "fab"), 567: ("lfsux", "fab"), 599: ("lfdx", "fab"), 631: ("lfdux", "fab"),
    663: ("stfsx", "fab"), 695: ("stfsux", "fab"), 727: ("stfdx", "fab"), 759: ("stfdux", "fab"),
    983: ("stfiwx", "fab"),
    28: ("and", "asb"), 60: ("andc", "asb"), 124: ("nor", "asb"), 284: ("eqv", "asb"),
    316: ("xor", "asb"), 412: ("orc", "asb"), 444: ("or", "asb"), 476: ("nand", "asb"),
    24: ("slw", "asb"), 27: ("sld", "asb"), 536: ("srw", "asb"), 539: ("srd", "asb"),
    792: ("sraw", "asb"), 794: ("srad", "asb"), 824: ("srawi", "ash"),
    26: ("cntlzw", "as"), 58: ("cntlzd", "as"), 922: ("extsh", "as"), 954: ("extsb", "as"), 986: ("extsw", "as"),
    54: ("dcbst", "ab"), 86: ("dcbf", "ab"), 246: ("dcbtst", "ab"), 278: ("dcbt", "ab"), 1014: ("dcbz", "ab"),
    982: ("icbi", "ab"), 598: ("sync", "none"), 854: ("eieio", "none"),
    7: ("lvebx", "vab"), 39: ("lvehx", "vab"), 71: ("lvewx", "vab"), 103: ("lvx", "vab"), 359: ("lvxl", "vab"),
    135: ("stvebx", "vab"), 167: ("stvehx", "vab"), 199: ("stvewx", "vab"), 231: ("stvx", "vab"), 487: ("stvxl", "vab"),
    6: ("lvsl", "vab"), 38: ("lvsr", "vab"),
    519: ("lvlx", "vab"), 551: ("lvrx", "vab"), 647: ("stvlx", "vab"), 679: ("stvrx", "vab"),
    775: ("lvlxl", "vab"), 807: ("lvrxl", "vab"), 903: ("stvlxl", "vab"), 935: ("stvrxl", "vab"),
    342: ("dst", "ab"), 374: ("dstst", "ab"), 822: ("dss", "none"),
}
_XO31 = {
    8: ("subfc", 3), 10: ("addc", 3), 40: ("subf", 3), 104: ("neg", 2), 136: ("subfe", 3), 138: ("adde", 3),
    200: ("subfze", 2), 202: ("addze", 2), 232: ("subfme", 2), 234: ("addme", 2), 233: ("mulld", 3),
    235: ("mullw", 3), 266: ("add", 3), 457: ("divdu", 3), 459: ("divwu", 3), 489: ("divd", 3), 491: ("divw", 3),
    9: ("mulhdu", 3), 11: ("mulhwu", 3), 73: ("mulhd", 3), 75: ("mulhw", 3),
}
_D = {
    32: "lwz", 33: "lwzu", 34: "lbz", 35: "lbzu", 36: "stw", 37: "stwu", 38: "stb", 39: "stbu",
    40: "lhz", 41: "lhzu", 42: "lha", 43: "lhau", 44: "sth", 45: "sthu", 46: "lmw", 47: "stmw",
    48: "lfs", 49: "lfsu", 50: "lfd", 51: "lfdu", 52: "stfs", 53: "stfsu", 54: "stfd", 55: "stfdu",
}
_CR19 = {33: "crnor", 129: "crandc", 193: "crxor", 225: "crnand", 257: "crand", 289: "creqv", 417: "crorc", 449: "cror"}
_FPA = {18: ("fdiv", "ab"), 20: ("fsub", "ab"), 21: ("fadd", "ab"), 22: ("fsqrt", "b"), 23: ("fsel", "acb"),
        24: ("fre", "b"), 25: ("fmul", "ac"), 26: ("frsqrte", "b"), 28: ("fmsub", "acb"), 29: ("fmadd", "acb"),
        30: ("fnmsub", "acb"), 31: ("fnmadd", "acb")}
_FPX = {12: "frsp", 14: "fctiw", 15: "fctiwz", 40: "fneg", 72: "fmr", 136: "fnabs", 264: "fabs",
        814: "fctid", 815: "fctidz", 846: "fcfid"}
_VA = {32: "vmhaddshs", 33: "vmhraddshs", 34: "vmladduhm", 36: "vmsumubm", 37: "vmsummbm", 38: "vmsumuhm",
       39: "vmsumuhs", 40: "vmsumshm", 41: "vmsumshs", 42: "vsel", 43: "vperm", 44: "vsldoi", 46: "vmaddfp", 47: "vnmsubfp"}
_VX = {
    0: "vaddubm", 64: "vadduhm", 128: "vadduwm", 384: "vaddcuw", 512: "vaddubs", 576: "vadduhs", 640: "vadduws",
    768: "vaddsbs", 832: "vaddshs", 896: "vaddsws", 1024: "vsububm", 1088: "vsubuhm", 1152: "vsubuwm", 1408: "vsubcuw",
    1536: "vsububs", 1600: "vsubuhs", 1664: "vsubuws", 1792: "vsubsbs", 1856: "vsubshs", 1920: "vsubsws",
    2: "vmaxub", 66: "vmaxuh", 130: "vmaxuw", 258: "vmaxsb", 322: "vmaxsh", 386: "vmaxsw",
    514: "vminub", 578: "vminuh", 642: "vminuw", 770: "vminsb", 834: "vminsh", 898: "vminsw",
    1026: "vavgub", 1090: "vavguh", 1154: "vavguw", 1282: "vavgsb", 1346: "vavgsh", 1410: "vavgsw",
    4: "vrlb", 68: "vrlh", 132: "vrlw", 260: "vslb", 324: "vslh", 388: "vslw", 452: "vsl", 516: "vsrb", 580: "vsrh",
    644: "vsrw", 708: "vsr", 772: "vsrab", 836: "vsrah", 900: "vsraw", 1028: "vand", 1092: "vandc", 1156: "vor",
    1220: "vxor", 1284: "vnor", 1036: "vslo", 1100: "vsro",
    8: "vmuloub", 72: "vmulouh", 264: "vmulosb", 328: "vmulosh", 520: "vmuleub", 584: "vmuleuh", 776: "vmulesb",
    840: "vmulesh", 1544: "vsum4ubs", 1800: "vsum4sbs", 1608: "vsum4shs", 1672: "vsum2sws", 1928: "vsumsws",
    10: "vaddfp", 74: "vsubfp", 266: "vrefp", 330: "vrsqrtefp", 394: "vexptefp", 458: "vlogefp", 522: "vrfin",
    586: "vrfiz", 650: "vrfip", 714: "vrfim", 778: "vcfux", 842: "vcfsx", 906: "vctuxs", 970: "vctsxs",
    1034: "vmaxfp", 1098: "vminfp",
    12: "vmrghb", 76: "vmrghh", 140: "vmrghw", 268: "vmrglb", 332: "vmrglh", 396: "vmrglw",
    524: "vspltb", 588: "vsplth", 652: "vspltw", 780: "vspltisb", 844: "vspltish", 908: "vspltisw",
    14: "vpkuhum", 78: "vpkuwum", 142: "vpkuhus", 206: "vpkuwus", 270: "vpkshus", 334: "vpkswus", 398: "vpkshss",
    462: "vpkswss", 526: "vupkhsb", 590: "vupkhsh", 654: "vupklsb", 718: "vupklsh", 782: "vpkpx", 846: "vupkhpx", 974: "vupklpx",
    1540: "mfvscr", 1604: "mtvscr",
}
_VC = {6: "vcmpequb", 70: "vcmpequh", 134: "vcmpequw", 198: "vcmpeqfp", 454: "vcmpgefp", 518: "vcmpgtub",
       582: "vcmpgtuh", 646: "vcmpgtuw", 710: "vcmpgtfp", 774: "vcmpgtsb", 838: "vcmpgtsh", 902: "vcmpgtsw", 966: "vcmpbfp"}
_V1 = {"vrefp", "vrsqrtefp", "vexptefp", "vlogefp", "vrfin", "vrfiz", "vrfip", "vrfim", "vupkhsb", "vupkhsh",
       "vupklsb", "vupklsh", "vupkhpx", "vupklpx"}
_VSPL = {"vspltb", "vsplth", "vspltw", "vcfux", "vcfsx", "vctuxs", "vctsxs"}
_SPR = {1: "xer", 8: "lr", 9: "ctr", 256: "vrsave", 268: "tb", 269: "tbu"}
_CC = [("ge", "lt"), ("le", "gt"), ("ne", "eq"), ("ns", "so")]


def decode(w, pc=0):
    op = w >> 26
    d, a, b, c = (w >> 21) & 31, (w >> 16) & 31, (w >> 11) & 31, (w >> 6) & 31
    rc = "." if w & 1 else ""
    si, ui = sx(w & 0xFFFF, 16), w & 0xFFFF
    if op in _D:
        return _D[op], f"{'f' if op >= 48 else 'r'}{d}, {hexs(si)}(r{a})"
    if op == 14:
        return ("li", f"r{d}, {hexs(si)}") if a == 0 else ("addi", f"r{d}, r{a}, {hexs(si)}")
    if op == 15:
        return ("lis", f"r{d}, {hexs(si)}") if a == 0 else ("addis", f"r{d}, r{a}, {hexs(si)}")
    if op in (7, 8, 12, 13):
        return {7: "mulli", 8: "subfic", 12: "addic", 13: "addic."}[op], f"r{d}, r{a}, {hexs(si)}"
    if op in (10, 11):
        m = ("cmpl" if op == 10 else "cmp") + ("d" if d & 1 else "w") + "i"
        return m, f"cr{d >> 2}, r{a}, {hexs(ui if op == 10 else si)}"
    if op in (24, 25, 26, 27, 28, 29):
        if w == 0x60000000:
            return "nop", ""
        m = {24: "ori", 25: "oris", 26: "xori", 27: "xoris", 28: "andi.", 29: "andis."}[op]
        return m, f"r{a}, r{d}, {ui:#x}"
    if op == 18:
        t = sx(w & 0x03FFFFFC, 26) + (0 if w & 2 else pc)
        return "bl" if w & 1 else "b", f"{t:#x}"
    if op == 16:
        t = sx(w & 0xFFFC, 16) + (0 if w & 2 else pc)
        m, cr = _cond(d, a)
        return m + ("l" if w & 1 else ""), f"{cr}{t:#x}"
    if op == 17:
        return "sc", ""
    if op == 19:
        xo = (w >> 1) & 0x3FF
        if xo in (16, 528):
            m, cr = _cond(d, a)
            m = m if m != "b" else "b"
            return m + ("lr" if xo == 16 else "ctr") + ("l" if w & 1 else ""), cr.rstrip(", ")
        if xo in _CR19:
            return _CR19[xo], f"{d}, {a}, {b}"
        if xo == 0:
            return "mcrf", f"cr{d >> 2}, cr{a >> 2}"
        if xo == 150:
            return "isync", ""
    if op in (20, 21, 23):
        mb, me = c, (w >> 1) & 31
        if op == 21:
            if mb == 0 and me == 31 - b:
                return "slwi" + rc, f"r{a}, r{d}, {b}"
            if me == 31 and b == 32 - mb:
                return "srwi" + rc, f"r{a}, r{d}, {mb}"
            if b == 0 and me == 31:
                return "clrlwi" + rc, f"r{a}, r{d}, {mb}"
        m = {20: "rlwimi", 21: "rlwinm", 23: "rlwnm"}[op]
        return m + rc, f"r{a}, r{d}, {'r' if op == 23 else ''}{b}, {mb}, {me}"
    if op == 30:
        sh = b | ((w & 2) << 4)
        mb = ((w >> 6) & 31) | (w & 32)
        k = (w >> 2) & 7
        if k < 4:
            m = ("rldicl", "rldicr", "rldic", "rldimi")[k]
            if k == 0 and sh == 0:
                return "clrldi" + rc, f"r{a}, r{d}, {mb}"
            if k == 1 and mb == 63 - sh:
                return "sldi" + rc, f"r{a}, r{d}, {sh}"
            return m + rc, f"r{a}, r{d}, {sh}, {mb}"
        return ("rldcr" if (w >> 1) & 1 else "rldcl") + rc, f"r{a}, r{d}, r{b}, {mb}"
    if op == 31:
        return _op31(w, d, a, b, rc)
    if op in (58, 62):
        ds = sx(w & 0xFFFC, 16)
        m = {(58, 0): "ld", (58, 1): "ldu", (58, 2): "lwa", (62, 0): "std", (62, 1): "stdu"}.get((op, w & 3))
        if m:
            return m, f"r{d}, {hexs(ds)}(r{a})"
    if op in (59, 63):
        x5 = (w >> 1) & 31
        if x5 in _FPA:
            m, f = _FPA[x5]
            regs = {"a": a, "b": b, "c": c}
            m = m + ("s" if op == 59 and x5 != 23 else "")
            m = "fres" if m == "fres" else m
            return m + rc, ", ".join([f"f{d}"] + [f"f{regs[k]}" for k in f])
        if op == 63:
            xo = (w >> 1) & 0x3FF
            if xo in (0, 32):
                return ("fcmpu", "fcmpo")[xo // 32], f"cr{d >> 2}, f{a}, f{b}"
            if xo in _FPX:
                return _FPX[xo] + rc, f"f{d}, f{b}"
            if xo == 583:
                return "mffs" + rc, f"f{d}"
            if xo == 711:
                return "mtfsf" + rc, f"{(w >> 17) & 255:#x}, f{b}"
            if xo in (38, 70):
                return ("mtfsb1" if xo == 38 else "mtfsb0") + rc, f"{d}"
            if xo == 134:
                return "mtfsfi" + rc, f"cr{d >> 2}, {b >> 1}"
    if op == 4:
        return _op4(w, d, a, b, c)
    if op in (2, 3):
        return ("tdi", "twi")[op - 2], f"{d}, r{a}, {hexs(si)}"
    return ".long", f"{w:#010x}"


def _op31(w, d, a, b, rc):
    xo = (w >> 1) & 0x3FF
    if xo in (413 * 2, 413 * 2 + 1):  # sradi
        return "sradi" + rc, f"r{a}, r{d}, {b | ((w & 2) << 4)}"
    if xo & 0x1FF in _XO31 and xo not in _X31:
        m, n = _XO31[xo & 0x1FF]
        m += ("o" if w & 0x400 else "") + rc
        return m, f"r{d}, r{a}" + (f", r{b}" if n == 3 else "")
    if xo not in _X31:
        return ".long", f"{w:#010x}"
    m, f = _X31[xo]
    if f == "cmp":
        return m + ("d" if d & 1 else "w"), f"cr{d >> 2}, r{a}, r{b}"
    if f == "dab":
        ra = f"r{a}" if a else "0"
        return m, f"r{d}, {ra}, r{b}"
    if f == "fab":
        return m, f"f{d}, {f'r{a}' if a else '0'}, r{b}"
    if f == "vab":
        return m, f"v{d}, {f'r{a}' if a else '0'}, r{b}"
    if f == "asb":
        if m == "or" and d == b:
            return "mr" + rc, f"r{a}, r{d}"
        if m == "nor" and d == b:
            return "not" + rc, f"r{a}, r{d}"
        return m + rc, f"r{a}, r{d}, r{b}"
    if f == "ash":
        return m + rc, f"r{a}, r{d}, {b}"
    if f == "as":
        return m + rc, f"r{a}, r{d}"
    if f == "ab":
        return m, f"{f'r{a}' if a else '0'}, r{b}"
    if f in ("mfspr", "mtspr"):
        s = a | (b << 5)
        n = _SPR.get(s, str(s))
        return ("mf" if f[1] == "f" else "mt") + n, f"r{d}"
    if f == "mfcr":
        return ("mfocrf", f"r{d}, {(w >> 12) & 255:#x}") if w & 0x100000 else ("mfcr", f"r{d}")
    if f == "mtcrf":
        return "mtcrf", f"{(w >> 12) & 255:#x}, r{d}"
    if f == "trap":
        return m, f"{d}, r{a}, r{b}"
    return m, "" if f == "none" else f"r{d}"


def _op4(w, d, a, b, c):
    lo6, lo11, lo10 = w & 63, w & 0x7FF, w & 0x3FF
    if lo6 >= 32 and lo6 in _VA:
        m = _VA[lo6]
        if m == "vsldoi":
            return m, f"v{d}, v{a}, v{b}, {c & 15}"
        if m in ("vmaddfp", "vnmsubfp"):
            return m, f"v{d}, v{a}, v{c}, v{b}"
        return m, f"v{d}, v{a}, v{b}, v{c}"
    if lo6 == 6 and lo10 in _VC:
        return _VC[lo10] + ("." if w & 0x400 else ""), f"v{d}, v{a}, v{b}"
    if lo11 in _VX:
        m = _VX[lo11]
        if m == "vor" and a == b:
            return "vmr", f"v{d}, v{a}"
        if m in _VSPL:
            return m, f"v{d}, v{b}, {a}"
        if m.startswith("vspltis"):
            return m, f"v{d}, {sx(a, 5)}"
        if m in _V1:
            return m, f"v{d}, v{b}"
        return m, f"v{d}, v{a}, v{b}"
    return ".long", f"{w:#010x}"


def _cond(bo, bi):
    cr = f"cr{bi >> 2}, " if bi >> 2 else ""
    if bo & 20 == 20:
        return "b", ""
    if bo & 4:  # CTR not used
        return "b" + _CC[bi & 3][(bo >> 3) & 1], cr
    z = "z" if bo & 2 else "nz"
    if bo & 16:
        return "bd" + z, ""
    return "bd" + z + ("t" if bo & 8 else "f"), f"{bi}, "


def hexs(v):
    return str(v) if -10 < v < 10 else (f"-{-v:#x}" if v < 0 else f"{v:#x}")
