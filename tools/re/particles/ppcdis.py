"""Small PowerPC 64 + AltiVec disassembler for decrypted PRX plugins (own code, from the public ISA books).

Usage: python -I ppcdis.py plugin.prx start_hex end_hex
Applies the PRX relocations first, and annotates lis/addi pairs, strings and float constants.
"""
import struct
import sys


class Prx:
    """Loads a decrypted ELF64 PRX at base 0 and applies its relocations."""

    def __init__(self, path):
        d = open(path, 'rb').read()
        ph = struct.unpack_from('>Q', d, 32)[0]
        n = struct.unpack_from('>H', d, 56)[0]
        heads = [struct.unpack_from('>IIQQQQQQ', d, ph + i * 56) for i in range(n)]
        self.segs = [(p[3], p[6]) for p in heads if p[0] == 1]
        self.m = bytearray(max(a + b for a, b in self.segs))
        for p in heads:
            if p[0] == 1:
                self.m[p[3]:p[3] + p[5]] = d[p[2]:p[2] + p[5]]
        info = heads[0][4] - heads[0][2]
        self.toc = struct.unpack_from('>I', self.m, info + 32)[0]
        self.rel = {}
        for p in heads:
            if p[0] != 0x700000a4:
                continue
            for o in range(p[2], p[2] + p[5], 24):
                off, _, iv, ia, ty, ptr = struct.unpack_from('>QHBBIQ', d, o)
                a = self.segs[ia][0] + off
                v = (self.segs[iv][0] if iv != 0xff else 0) + ptr
                self.rel[a] = (ty, v)
                if ty == 1:
                    struct.pack_into('>I', self.m, a, v & 0xffffffff)
                elif ty == 4:
                    struct.pack_into('>H', self.m, a, v & 0xffff)
                elif ty == 6:
                    struct.pack_into('>H', self.m, a, (v + 0x8000) >> 16 & 0xffff)
                elif ty == 57:
                    low = struct.unpack_from('>H', self.m, a)[0] & 3
                    struct.pack_into('>H', self.m, a, (v & 0xfffc) | low)

    def u32(self, a):
        return struct.unpack_from('>I', self.m, a)[0]

    def f32(self, a):
        return struct.unpack_from('>f', self.m, a)[0]

    def note(self, a):
        """Short description of what lives at address a."""
        if not 0 <= a < len(self.m) - 4:
            return ''
        raw = bytes(self.m[a:a + 40]).split(b'\0')[0]
        if len(raw) >= 3 and all(32 <= c < 127 for c in raw):
            return f'"{raw.decode()}"'
        w = self.u32(a)
        f = self.f32(a)
        s = f'[{w:#x}'
        if w and 1e-7 < abs(f) < 1e7:
            s += f' = {f:.9g}f'
        return s + ']'


def s16(v):
    return v - 0x10000 if v & 0x8000 else v


D = {32: 'lwz', 33: 'lwzu', 34: 'lbz', 35: 'lbzu', 36: 'stw', 37: 'stwu', 38: 'stb', 39: 'stbu', 40: 'lhz', 41: 'lhzu',
     42: 'lha', 43: 'lhau', 44: 'sth', 45: 'sthu', 46: 'lmw', 47: 'stmw'}
DF = {48: 'lfs', 49: 'lfsu', 50: 'lfd', 51: 'lfdu', 52: 'stfs', 53: 'stfsu', 54: 'stfd', 55: 'stfdu'}
# opcode 31 extended, format: (name, kind)
X31 = {0: ('cmp', 'cmp'), 32: ('cmpl', 'cmp'), 8: ('subfc', 'tab'), 10: ('addc', 'tab'), 11: ('mulhwu', 'tab'),
       9: ('mulhdu', 'tab'), 73: ('mulhd', 'tab'), 75: ('mulhw', 'tab'), 40: ('subf', 'tab'), 104: ('neg', 'ta'),
       136: ('subfe', 'tab'), 138: ('adde', 'tab'), 200: ('subfze', 'ta'), 202: ('addze', 'ta'), 232: ('subfme', 'ta'),
       233: ('mulld', 'tab'), 234: ('addme', 'ta'), 235: ('mullw', 'tab'), 266: ('add', 'tab'), 457: ('divdu', 'tab'),
       459: ('divwu', 'tab'), 489: ('divd', 'tab'), 491: ('divw', 'tab'),
       24: ('slw', 'asb'), 27: ('sld', 'asb'), 28: ('and', 'asb'), 60: ('andc', 'asb'), 124: ('nor', 'asb'),
       284: ('eqv', 'asb'), 316: ('xor', 'asb'), 412: ('orc', 'asb'), 444: ('or', 'asb'), 476: ('nand', 'asb'),
       536: ('srw', 'asb'), 539: ('srd', 'asb'), 792: ('sraw', 'asb'), 794: ('srad', 'asb'),
       26: ('cntlzw', 'as'), 58: ('cntlzd', 'as'), 922: ('extsh', 'as'), 954: ('extsb', 'as'), 986: ('extsw', 'as'),
       824: ('srawi', 'ash'), 20: ('lwarx', 'mem'), 84: ('ldarx', 'mem'), 21: ('ldx', 'mem'), 23: ('lwzx', 'mem'),
       53: ('ldux', 'mem'), 55: ('lwzux', 'mem'), 87: ('lbzx', 'mem'), 119: ('lbzux', 'mem'), 149: ('stdx', 'mem'),
       150: ('stwcx.', 'mem'), 151: ('stwx', 'mem'), 181: ('stdux', 'mem'), 183: ('stwux', 'mem'), 214: ('stdcx.', 'mem'),
       215: ('stbx', 'mem'), 247: ('stbux', 'mem'), 279: ('lhzx', 'mem'), 311: ('lhzux', 'mem'), 341: ('lwax', 'mem'),
       343: ('lhax', 'mem'), 373: ('lwaux', 'mem'), 375: ('lhaux', 'mem'), 407: ('sthx', 'mem'), 439: ('sthux', 'mem'),
       535: ('lfsx', 'fmem'), 567: ('lfsux', 'fmem'), 599: ('lfdx', 'fmem'), 631: ('lfdux', 'fmem'),
       663: ('stfsx', 'fmem'), 695: ('stfsux', 'fmem'), 727: ('stfdx', 'fmem'), 759: ('stfdux', 'fmem'),
       983: ('stfiwx', 'fmem'), 534: ('lwbrx', 'mem'), 662: ('stwbrx', 'mem'), 532: ('ldbrx', 'mem'),
       7: ('lvebx', 'vmem'), 39: ('lvehx', 'vmem'), 71: ('lvewx', 'vmem'), 103: ('lvx', 'vmem'), 359: ('lvxl', 'vmem'),
       135: ('stvebx', 'vmem'), 167: ('stvehx', 'vmem'), 199: ('stvewx', 'vmem'), 231: ('stvx', 'vmem'),
       487: ('stvxl', 'vmem'), 6: ('lvsl', 'vmem'), 38: ('lvsr', 'vmem'), 519: ('lvlx', 'vmem'), 551: ('lvrx', 'vmem'),
       647: ('stvlx', 'vmem'), 679: ('stvrx', 'vmem'), 342: ('dst', 'mem'), 822: ('dss', 'none'),
       598: ('sync', 'none'), 854: ('eieio', 'none'), 278: ('dcbt', 'mem'), 246: ('dcbtst', 'mem'), 1014: ('dcbz', 'mem'),
       54: ('dcbst', 'mem'), 86: ('dcbf', 'mem'), 982: ('icbi', 'mem'), 19: ('mfcr', 't'), 144: ('mtcrf', 't'),
       339: ('mfspr', 'spr'), 467: ('mtspr', 'spr'), 371: ('mftb', 'spr'), 4: ('tw', 'tab'), 68: ('td', 'tab'),
       83: ('mfmsr', 't')}
VX = {0: 'vaddubm', 64: 'vadduhm', 128: 'vadduwm', 10: 'vaddfp', 74: 'vsubfp', 1024: 'vsububm', 1088: 'vsubuhm',
      1152: 'vsubuwm', 384: 'vaddcuw', 1408: 'vsubcuw', 1028: 'vand', 1092: 'vandc', 1156: 'vor', 1220: 'vxor',
      1284: 'vnor', 266: 'vrefp', 330: 'vrsqrtefp', 394: 'vexptefp', 458: 'vlogefp', 1034: 'vmaxfp', 1098: 'vminfp',
      522: 'vrfin', 586: 'vrfiz', 650: 'vrfip', 714: 'vrfim', 12: 'vmrghb', 76: 'vmrghh', 140: 'vmrghw',
      268: 'vmrglb', 332: 'vmrglh', 396: 'vmrglw', 524: 'vspltb', 588: 'vsplth', 652: 'vspltw', 780: 'vspltisb',
      844: 'vspltish', 908: 'vspltisw', 778: 'vcfux', 842: 'vcfsx', 906: 'vctuxs', 970: 'vctsxs', 260: 'vslb',
      324: 'vslh', 388: 'vslw', 452: 'vsl', 516: 'vsrb', 580: 'vsrh', 644: 'vsrw', 708: 'vsr', 772: 'vsrab',
      836: 'vsrah', 900: 'vsraw', 4: 'vrlb', 68: 'vrlh', 132: 'vrlw', 1036: 'vslo', 1100: 'vsro', 14: 'vpkuhum',
      78: 'vpkuwum', 142: 'vpkuhus', 206: 'vpkuwus', 270: 'vpkshus', 334: 'vpkswus', 398: 'vpkshss', 462: 'vpkswss',
      526: 'vupkhsb', 590: 'vupkhsh', 654: 'vupklsb', 718: 'vupklsh', 8: 'vmuloub', 72: 'vmulouh', 264: 'vmulosb',
      328: 'vmulosh', 520: 'vmuleub', 584: 'vmuleuh', 776: 'vmulesb', 840: 'vmulesh', 130: 'vmaxuw', 386: 'vmaxsw',
      642: 'vminuw', 898: 'vminsw', 640: 'vadduws', 896: 'vaddsws', 1664: 'vsubuws', 1920: 'vsubsws', 1540: 'mfvscr',
      1604: 'mtvscr', 322: 'vmaxsh', 834: 'vminsh', 66: 'vmaxuh', 578: 'vminuh', 2: 'vmaxub', 514: 'vminub'}
VC = {966: 'vcmpbfp', 198: 'vcmpeqfp', 454: 'vcmpgefp', 710: 'vcmpgtfp', 6: 'vcmpequb', 70: 'vcmpequh', 134: 'vcmpequw',
      774: 'vcmpgtsb', 838: 'vcmpgtsh', 902: 'vcmpgtsw', 518: 'vcmpgtub', 582: 'vcmpgtuh', 646: 'vcmpgtuw'}
VA = {46: 'vmaddfp', 47: 'vnmsubfp', 43: 'vperm', 42: 'vsel', 44: 'vsldoi', 34: 'vmladduhm', 36: 'vmsumubm',
      37: 'vmsummbm', 38: 'vmsumuhm', 40: 'vmsumshm', 32: 'vmhaddshs', 33: 'vmhraddshs'}
FA = {18: 'fdiv', 20: 'fsub', 21: 'fadd', 22: 'fsqrt', 23: 'fsel', 24: 'fre', 25: 'fmul', 26: 'frsqrte', 28: 'fmsub',
      29: 'fmadd', 30: 'fnmsub', 31: 'fnmadd'}
FX = {0: 'fcmpu', 32: 'fcmpo', 12: 'frsp', 14: 'fctiw', 15: 'fctiwz', 40: 'fneg', 72: 'fmr', 136: 'fnabs', 264: 'fabs',
      814: 'fctid', 815: 'fctidz', 846: 'fcfid', 583: 'mffs', 711: 'mtfsf', 70: 'mtfsb0', 38: 'mtfsb1', 134: 'mtfsfi'}
CRB = ['lt', 'gt', 'eq', 'so']


def dis(pc, w):
    op = w >> 26
    t, a, b, c = w >> 21 & 31, w >> 16 & 31, w >> 11 & 31, w >> 6 & 31
    si = s16(w & 0xffff)
    rc = '.' if w & 1 else ''
    if op == 14:
        return f'li      r{t}, {si}' if a == 0 else f'addi    r{t}, r{a}, {si}'
    if op == 15:
        return f'lis     r{t}, {w & 0xffff:#x}' if a == 0 else f'addis   r{t}, r{a}, {si}'
    if op in D:
        return f'{D[op]:8}r{t}, {si:#x}(r{a})'
    if op in DF:
        return f'{DF[op]:8}f{t}, {si:#x}(r{a})'
    if op == 58:
        return f'{("ld", "ldu", "lwa", "?")[w & 3]:8}r{t}, {s16(w & 0xfffc):#x}(r{a})'
    if op == 62:
        return f'{("std", "stdu", "?", "?")[w & 3]:8}r{t}, {s16(w & 0xfffc):#x}(r{a})'
    if op in (7, 8, 12, 13):
        return f'{ {7: "mulli", 8: "subfic", 12: "addic", 13: "addic."}[op]:8}r{t}, r{a}, {si}'
    if op in (10, 11):
        n = ('cmpl' if op == 10 else 'cmp') + ('di' if t & 1 else 'wi')
        return f'{n:8}cr{t >> 2}, r{a}, {si if op == 11 else w & 0xffff}'
    if op in (24, 25, 26, 27, 28, 29):
        if w == 0x60000000:
            return 'nop'
        n = {24: 'ori', 25: 'oris', 26: 'xori', 27: 'xoris', 28: 'andi.', 29: 'andis.'}[op]
        return f'{n:8}r{a}, r{t}, {w & 0xffff:#x}'
    if op == 18:
        li = (w & 0x3fffffc) - (0x4000000 if w & 0x2000000 else 0)
        return f'{"bl" if w & 1 else "b":8}{(li if w & 2 else pc + li) & 0xffffffff:#x}'
    if op == 16:
        tgt = pc + s16(w & 0xfffc)
        cr = f'cr{a >> 2}'
        bit = CRB[a & 3]
        lk = 'l' if w & 1 else ''
        if t & 0x14 == 0x14:
            return f'b{lk:7}{tgt:#x}'
        if t & 0x10:
            return f'{("bdz" if t & 2 else "bdnz") + lk:8}{tgt:#x}'
        if not t & 4:
            return f'bd{"z" if t & 2 else "nz"}{"t" if t & 8 else "f"}{lk} {cr}.{bit}, {tgt:#x}'
        n = {'lt': ('bge', 'blt'), 'gt': ('ble', 'bgt'), 'eq': ('bne', 'beq'), 'so': ('bns', 'bso')}[bit][t >> 3 & 1]
        return f'{n + lk:8}{cr}, {tgt:#x}'
    if op == 19:
        x = w >> 1 & 0x3ff
        if x in (16, 528):
            n = ('blr', 'bctr')[x == 528] + ('l' if w & 1 else '')
            if t & 0x14 == 0x14:
                return n
            return f'b{"" if t & 8 else "n"}{CRB[a & 3]}{n[1:]} cr{a >> 2}'
        n = {0: 'mcrf', 33: 'crnor', 129: 'crandc', 150: 'isync', 193: 'crxor', 225: 'crnand', 257: 'crand',
             289: 'creqv', 417: 'crorc', 449: 'cror'}.get(x, f'op19.{x}')
        return f'{n:8}{t}, {a}, {b}'
    if op in (20, 21, 23):
        n = {20: 'rlwimi', 21: 'rlwinm', 23: 'rlwnm'}[op]
        return f'{n + rc:8}r{a}, r{t}, {"r" if op == 23 else ""}{b}, {c}, {w >> 1 & 31}'
    if op == 30:
        x = w >> 2 & 7
        sh = b | (w >> 1 & 1) << 5
        mb = c | (w >> 5 & 1) << 5
        if x < 4:
            return f'{("rldicl", "rldicr", "rldic", "rldimi")[x] + rc:8}r{a}, r{t}, {sh}, {mb}'
        return f'{("rldcl", "rldcr")[w >> 1 & 1] + rc:8}r{a}, r{t}, r{b}, {mb}'
    if op == 31:
        x = w >> 1 & 0x3ff
        if x >> 1 == 413:
            return f'sradi{rc:3}r{a}, r{t}, {b | (w >> 1 & 1) << 5}'
        e = X31.get(x) or X31.get(x & 0x1ff)
        if not e:
            return f'.long   {w:#010x}'
        n, k = e
        if k == 'cmp':
            return f'{n + ("d" if t & 1 else "w"):8}cr{t >> 2}, r{a}, r{b}'
        if k == 'tab':
            return f'{n + rc:8}r{t}, r{a}, r{b}'
        if k == 'ta':
            return f'{n + rc:8}r{t}, r{a}'
        if k == 'asb':
            return f'mr{rc:6}r{a}, r{t}' if n == 'or' and t == b else f'{n + rc:8}r{a}, r{t}, r{b}'
        if k == 'as':
            return f'{n + rc:8}r{a}, r{t}'
        if k == 'ash':
            return f'{n + rc:8}r{a}, r{t}, {b}'
        if k == 'spr':
            s = a | b << 5
            nm = {8: 'lr', 9: 'ctr', 256: 'vrsave', 268: 'tb'}.get(s, f'spr{s}')
            return f'{n:8}r{t}, {nm}'
        if k == 't':
            return f'{n:8}r{t}'
        if k == 'none':
            return n
        pre = {'mem': 'r', 'fmem': 'f', 'vmem': 'v'}[k]
        return f'{n:8}{pre}{t}, r{a}, r{b}' if a else f'{n:8}{pre}{t}, 0, r{b}'
    if op in (59, 63):
        x5 = w >> 1 & 31
        s = 's' if op == 59 else ''
        if x5 in FA and x5 >= 18:
            n = FA[x5] + s + rc
            if x5 in (18, 20, 21):
                return f'{n:8}f{t}, f{a}, f{b}'
            if x5 in (22, 24, 26):
                return f'{n:8}f{t}, f{b}'
            if x5 == 25:
                return f'{n:8}f{t}, f{a}, f{c}'
            return f'{n:8}f{t}, f{a}, f{c}, f{b}'
        n = FX.get(w >> 1 & 0x3ff, f'fp.{w >> 1 & 0x3ff}')
        if n.startswith('fcmp'):
            return f'{n:8}cr{t >> 2}, f{a}, f{b}'
        return f'{n + rc:8}f{t}, f{b}'
    if op == 4:
        x6 = w & 63
        if x6 in VA:
            if x6 == 44:
                return f'vsldoi  v{t}, v{a}, v{b}, {c & 15}'
            if x6 in (46, 47):
                return f'{VA[x6]:8}v{t}, v{a}, v{c}, v{b}'   # a*c +/- b
            return f'{VA[x6]:8}v{t}, v{a}, v{b}, v{c}'
        x = w & 0x7ff
        if x & 0x3ff in VC and x & 63 == 6:
            return f'{VC[x & 0x3ff] + ("." if x & 0x400 else ""):8}v{t}, v{a}, v{b}'
        n = VX.get(x)
        if n in ('vspltisb', 'vspltish', 'vspltisw'):
            return f'{n:8}v{t}, {a - 32 if a > 15 else a}'
        if n in ('vspltw', 'vsplth', 'vspltb', 'vcfux', 'vcfsx', 'vctuxs', 'vctsxs'):
            return f'{n:8}v{t}, v{b}, {a}'
        if n in ('vrefp', 'vrsqrtefp', 'vexptefp', 'vlogefp', 'vrfin', 'vrfiz', 'vrfip', 'vrfim', 'vupkhsb', 'vupkhsh',
                 'vupklsb', 'vupklsh'):
            return f'{n:8}v{t}, v{b}'
        if n == 'vor' and a == b:
            return f'vmr     v{t}, v{a}'
        if n:
            return f'{n:8}v{t}, v{a}, v{b}'
        return f'vx.{x:#x} v{t}, v{a}, v{b}'
    if op in (2, 3):
        return f'{"tdi" if op == 2 else "twi":8}{t}, r{a}, {si}'
    if op == 17:
        return 'sc'
    return f'.long   {w:#010x}'


def listing(p, start, end):
    names = {}
    for pc in range(start, end, 4):
        s = dis(pc, p.u32(pc))
        r = p.rel.get(pc + 2)
        if r:
            s += f'   ; {"hi" if r[0] == 6 else "lo"} {r[1]:#x}'
            if r[0] != 6:
                s += ' ' + p.note(r[1])
        elif '(r2)' in s:
            off = s16(p.u32(pc) & 0xffff)
            s += f'   ; toc {p.toc + off:#x} {p.note(p.toc + off)}'
        yield pc, s, names


def main():
    p = Prx(sys.argv[1])
    for pc, s, _ in listing(p, int(sys.argv[2], 16), int(sys.argv[3], 16)):
        print(f'{pc:05x} {s}')


if __name__ == '__main__':
    main()
