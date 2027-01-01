"""Small SPU (Cell BE synergistic processor) disassembler.

Own code, written from the public SPU ISA description.  Usage:
    python -I spudis.py program.elf [start_hex end_hex]
"""
import struct
import sys

# 11-bit opcodes, register-register: op rt, ra, rb
RR = {
    0x1c4: 'lqx', 0x144: 'stqx', 0x1d4: 'cbx', 0x1d5: 'chx', 0x1d6: 'cwx', 0x1d7: 'cdx',
    0x0c8: 'ah', 0x0c0: 'a', 0x048: 'sfh', 0x040: 'sf', 0x340: 'addx', 0x0c2: 'cg', 0x342: 'cgx',
    0x341: 'sfx', 0x042: 'bg', 0x343: 'bgx', 0x3c4: 'mpy', 0x3cc: 'mpyu', 0x3c5: 'mpyh', 0x3c7: 'mpys',
    0x3c6: 'mpyhh', 0x346: 'mpyhha', 0x3ce: 'mpyhhu', 0x34e: 'mpyhhau', 0x0d3: 'avgb', 0x053: 'absdb',
    0x253: 'sumb', 0x0c1: 'and', 0x2c1: 'andc', 0x041: 'or', 0x2c9: 'orc', 0x241: 'xor', 0x0c9: 'nand',
    0x049: 'nor', 0x249: 'eqv', 0x05f: 'shlh', 0x05b: 'shl', 0x1db: 'shlqbi', 0x1df: 'shlqby',
    0x1cf: 'shlqbybi', 0x05c: 'roth', 0x058: 'rot', 0x1dc: 'rotqby', 0x1cc: 'rotqbybi', 0x1d8: 'rotqbi',
    0x05d: 'rothm', 0x059: 'rotm', 0x1dd: 'rotqmby', 0x1cd: 'rotqmbybi', 0x1d9: 'rotqmbi', 0x05e: 'rotmah',
    0x05a: 'rotma', 0x3d8: 'heq', 0x258: 'hgt', 0x2d8: 'hlgt', 0x3d0: 'ceqb', 0x3c8: 'ceqh', 0x3c0: 'ceq',
    0x250: 'cgtb', 0x248: 'cgth', 0x240: 'cgt', 0x2d0: 'clgtb', 0x2c8: 'clgth', 0x2c0: 'clgt',
    0x2c4: 'fa', 0x2cc: 'dfa', 0x2c5: 'fs', 0x2cd: 'dfs', 0x2c6: 'fm', 0x2ce: 'dfm', 0x35c: 'dfma',
    0x35e: 'dfnms', 0x35d: 'dfms', 0x35f: 'dfnma', 0x3d4: 'fi', 0x3c2: 'fceq', 0x3ca: 'fcmeq',
    0x2c2: 'fcgt', 0x2ca: 'fcmgt', 0x3c3: 'dfceq', 0x2c3: 'dfcgt',
}
# 11-bit opcodes, one source: op rt, ra
R1 = {
    0x2a5: 'clz', 0x2b4: 'cntb', 0x1b6: 'fsmb', 0x1b5: 'fsmh', 0x1b4: 'fsm', 0x1b2: 'gbb', 0x1b1: 'gbh',
    0x1b0: 'gb', 0x2b6: 'xsbh', 0x2ae: 'xshw', 0x2a6: 'xswd', 0x1f0: 'orx', 0x1b8: 'frest',
    0x1b9: 'frsqest', 0x3b9: 'frds', 0x3b8: 'fesd',
}
# 11-bit opcodes with 7-bit immediate: op rt, ra, i7
RI7 = {
    0x1f4: 'cbd', 0x1f5: 'chd', 0x1f6: 'cwd', 0x1f7: 'cdd', 0x07f: 'shlhi', 0x07b: 'shli', 0x1fb: 'shlqbii',
    0x1ff: 'shlqbyi', 0x07c: 'rothi', 0x078: 'roti', 0x1fc: 'rotqbyi', 0x1f8: 'rotqbii', 0x07d: 'rothmi',
    0x079: 'rotmi', 0x1fd: 'rotqmbyi', 0x1f9: 'rotqmbii', 0x07e: 'rotmahi', 0x07a: 'rotmai', 0x3bf: 'dftsv',
}
# 8-bit opcodes with 10-bit immediate
RI10 = {
    0x34: 'lqd', 0x24: 'stqd', 0x1d: 'ahi', 0x1c: 'ai', 0x0d: 'sfhi', 0x0c: 'sfi', 0x74: 'mpyi', 0x75: 'mpyui',
    0x16: 'andbi', 0x15: 'andhi', 0x14: 'andi', 0x06: 'orbi', 0x05: 'orhi', 0x04: 'ori', 0x46: 'xorbi',
    0x45: 'xorhi', 0x44: 'xori', 0x7f: 'heqi', 0x4f: 'hgti', 0x5f: 'hlgti', 0x7e: 'ceqbi', 0x7d: 'ceqhi',
    0x7c: 'ceqi', 0x4e: 'cgtbi', 0x4d: 'cgthi', 0x4c: 'cgti', 0x5e: 'clgtbi', 0x5d: 'clgthi', 0x5c: 'clgti',
}
# 9-bit opcodes with 16-bit immediate
RI16 = {
    0x61: 'lqa', 0x67: 'lqr', 0x41: 'stqa', 0x47: 'stqr', 0x83: 'ilh', 0x82: 'ilhu', 0x81: 'il', 0xc1: 'iohl',
    0x65: 'fsmbi', 0x64: 'br', 0x60: 'bra', 0x66: 'brsl', 0x62: 'brasl', 0x42: 'brnz', 0x40: 'brz',
    0x46: 'brhnz', 0x44: 'brhz',
}
RI8 = {0x1da: 'csflt', 0x1d8: 'cflts', 0x1db: 'cuflt', 0x1d9: 'cfltu'}
RRR = {0xc: 'mpya', 0x8: 'selb', 0xb: 'shufb', 0xe: 'fma', 0xd: 'fnms', 0xf: 'fms'}
BR = {0x1a8: 'bi', 0x1a9: 'bisl', 0x1aa: 'iret', 0x1ab: 'bisled', 0x128: 'biz', 0x129: 'binz', 0x12a: 'bihz',
      0x12b: 'bihnz'}
SP = {0x000: 'stop', 0x140: 'stopd', 0x001: 'lnop', 0x201: 'nop', 0x002: 'sync', 0x003: 'dsync', 0x1ac: 'hbr',
      0x00d: 'rdch', 0x00f: 'rchcnt', 0x10d: 'wrch', 0x3ba: 'fscrwr', 0x398: 'fscrrd', 0x00c: 'mfspr',
      0x10c: 'mtspr'}


def sx(v, bits):
    return v - (1 << bits) if v >> (bits - 1) & 1 else v


def decode(w):
    """Return (name, kind, fields) where fields is a tuple of register numbers / immediates."""
    o4, o7, o8, o9, o10, o11 = w >> 28, w >> 25, w >> 24, w >> 23, w >> 22, w >> 21
    rt, ra, rb = w & 127, w >> 7 & 127, w >> 14 & 127
    if o4 in RRR:
        return RRR[o4], 'rrr', (w >> 21 & 127, ra, rb, rt)   # rt, ra, rb, rc
    if o11 in RR:
        return RR[o11], 'rr', (rt, ra, rb)
    if o11 in R1:
        return R1[o11], 'r1', (rt, ra)
    if o11 in RI7:
        return RI7[o11], 'ri7', (rt, ra, sx(rb, 7))
    if o11 in BR:
        return BR[o11], 'bi', (rt, ra)
    if o11 in SP:
        return SP[o11], 'sp', (rt, ra, rb)
    if o10 in RI8:
        return RI8[o10], 'ri8', (rt, ra, w >> 14 & 255)
    if o9 in RI16:
        return RI16[o9], 'ri16', (rt, sx(w >> 7 & 0xffff, 16))
    if o8 in RI10:
        return RI10[o8], 'ri10', (rt, ra, sx(w >> 14 & 0x3ff, 10))
    if o7 == 0x21:
        return 'ila', 'ri18', (rt, w >> 7 & 0x3ffff)
    if o7 in (8, 9):
        return ('hbra', 'hbrr')[o7 - 8], 'hb', (0, 0)
    return '.word', 'bad', (w,)


def text(pc, w):
    n, k, f = decode(w)
    if k == 'rrr':
        return f'{n:8}r{f[0]}, r{f[1]}, r{f[2]}, r{f[3]}'
    if k == 'rr':
        return f'{n:8}r{f[0]}, r{f[1]}, r{f[2]}'
    if k == 'r1':
        return f'{n:8}r{f[0]}, r{f[1]}'
    if k == 'ri7':
        return f'{n:8}r{f[0]}, r{f[1]}, {f[2]}'
    if k == 'ri8':
        return f'{n:8}r{f[0]}, r{f[1]}, scale {(155 if n in ("csflt", "cuflt") else 173) - f[2]}'
    if k == 'bi':
        return f'{n:8}r{f[1]}' if n == 'bi' else f'{n:8}r{f[0]}, r{f[1]}'
    if k == 'sp':
        if n in ('rdch', 'rchcnt', 'wrch'):
            return f'{n:8}ch{f[1]}, r{f[0]}' if n == 'wrch' else f'{n:8}r{f[0]}, ch{f[1]}'
        if n == 'stop':
            return f'{n:8}{w & 0x3fff:#x}'
        return n
    if k == 'ri16':
        if n in ('br', 'brz', 'brnz', 'brhz', 'brhnz', 'brsl', 'lqr', 'stqr'):
            t = (pc + f[1] * 4) & 0x3ffff
            return f'{n:8}{t:#07x}' if n == 'br' else f'{n:8}r{f[0]}, {t:#07x}'
        if n in ('bra', 'brasl', 'lqa', 'stqa'):
            return f'{n:8}r{f[0]}, {(f[1] * 4) & 0x3ffff:#07x}'
        return f'{n:8}r{f[0]}, {f[1] & 0xffff:#x}' if n in ('ilhu', 'iohl', 'fsmbi', 'ilh') else f'{n:8}r{f[0]}, {f[1]}'
    if k == 'ri10':
        if n in ('lqd', 'stqd'):
            return f'{n:8}r{f[0]}, {f[2] * 16:#x}(r{f[1]})'
        return f'{n:8}r{f[0]}, r{f[1]}, {f[2]}'
    if k == 'ri18':
        return f'{n:8}r{f[0]}, {f[1]:#x}'
    if k == 'hb':
        return n
    return f'.word   {w:#010x}'


def load(path):
    """Return (entry, {vaddr: bytes}, local store image)."""
    d = open(path, 'rb').read()
    entry, ph = struct.unpack('>II', d[24:32])
    phs, phn = struct.unpack('>HH', d[42:46])
    ls = bytearray(0x40000)
    for i in range(phn):
        t, off, va, _, fsz, _msz, _, _ = struct.unpack('>8I', d[ph + i * phs:ph + i * phs + 32])
        if t == 1:
            ls[va:va + fsz] = d[off:off + fsz]
    return entry, ls


def main():
    _, ls = load(sys.argv[1])
    a = int(sys.argv[2], 16) if len(sys.argv) > 2 else 0x3000
    b = int(sys.argv[3], 16) if len(sys.argv) > 3 else 0xaa00
    targets = {}
    for pc in range(a, b, 4):
        w = struct.unpack_from('>I', ls, pc)[0]
        n, k, f = decode(w)
        if k == 'ri16' and n.startswith('br'):
            t = (f[1] * 4 if n in ('bra', 'brasl') else pc + f[1] * 4) & 0x3ffff
            targets.setdefault(t, []).append((pc, n))
    for pc in range(a, b, 4):
        w = struct.unpack_from('>I', ls, pc)[0]
        if pc in targets:
            src = targets[pc]
            call = any(n in ('brsl', 'brasl') for _, n in src)
            print(('\nFUNC_' if call else 'L_') + f'{pc:05x}:   ; from ' + ' '.join(f'{p:x}' for p, _ in src[:12]))
        print(f'  {pc:05x}  {w:08x}  {text(pc, w)}')


if __name__ == '__main__':
    main()
