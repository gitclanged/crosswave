"""Big-endian SPU disassembler for the two task images."""
import struct
import sys
from pathlib import Path


def opcodes():
    table = {}
    def group(start, step, names):
        for i, name in enumerate(names.split()):
            if name != '-':
                for op in range(start+i*step, start+(i+1)*step):
                    table[op] = name

    group(0, 1, 'stop lnop sync dsync')
    group(0xd, 1, 'rdch - rchcnt')
    group(0x20, 8, 'ori orhi orbi')
    group(0x40, 1, 'sf or')
    group(0x49, 1, 'nor')
    group(0x58, 1, 'rot rotm rotma shl')
    group(0x60, 8, 'sfi')
    group(0x78, 1, 'roti rotmi rotmai shli rothi rothmi rotmahi shlhi')
    group(0x90, 16, 'hbrr')
    group(0xa0, 8, 'andi andhi andbi')
    group(0xc0, 1, 'a and cg')
    group(0xe0, 8, 'ai ahi')
    group(0x100, 4, 'brz stqa brnz - brhz - brhnz stqr')
    group(0x10d, 1, 'wrch')
    group(0x120, 8, 'stqd')
    group(0x128, 1, 'biz binz')
    group(0x144, 1, 'stqx')
    group(0x184, 4, 'lqa - - br fsmbi brsl lqr')
    group(0x1a0, 8, 'lqd')
    group(0x1a8, 1, 'bi bisl - - hbr - - - gb gbh - - fsm fsmh - - frest frsqest')
    group(0x1c4, 1, 'lqx')
    group(0x1cc, 1, 'rotqbybi rotqmbybi')
    group(0x1d4, 1, 'cbx chx cwx cdx rotqbi rotqmbi - shlqbi rotqby rotqmby - shlqby')
    group(0x1f0, 1, 'orx')
    group(0x1f4, 1, 'cbd chd cwd cdd rotqbii rotqmbii - shlqbii rotqbyi rotqmbyi - shlqbyi')
    group(0x201, 1, 'nop')
    group(0x204, 4, 'il ilhu ilh')
    group(0x210, 16, 'ila')
    group(0x220, 8, 'xori')
    group(0x240, 1, 'cgt xor')
    group(0x260, 8, 'cgti')
    group(0x2a5, 1, 'clz')
    group(0x2ae, 1, 'xshw')
    group(0x2b6, 1, 'xsbh')
    group(0x2c0, 1, 'clgt andc fcgt - fa fs fm - - - fcmgt')
    group(0x2e0, 8, 'clgti clgthi clgtbi')
    group(0x304, 4, 'iohl')
    group(0x340, 1, 'addx')
    group(0x3a8, 8, 'mpyui')
    group(0x3b0, 2, 'cflts cfltu csflt cuflt')
    group(0x3c0, 1, 'ceq - fceq - mpy mpyh - - ceqh - - - mpyu - mpyhhu')
    group(0x3d4, 1, 'fi')
    group(0x3e0, 8, 'ceqi ceqhi ceqbi heqi')
    group(0x400, 128, 'selb - - shufb - fnms fma fms')
    return table


OPS = opcodes()


def signed(x, n):
    return (x ^ (1 << (n-1))) - (1 << (n-1))


def disasm(pc, w):
    op = w >> 21
    name = OPS.get(op)
    t, a, b, c = (w >> n & 127 for n in (0, 7, 14, 21))
    i = w >> 7 & 65535
    args = f'r{t},r{a},r{b}'
    if not name:
        return f'.long {w:#010x}'
    if op >= 0x400:
        args = f'r{c},r{a},r{b},r{t}'
    elif name in ('hbr','hbrr'):
        high = (w >> (14 if name == 'hbr' else 23)) & 3
        branch = (pc + signed(high*128 + t,9)*4) & 0x3ffff
        target = f'r{a}' if name == 'hbr' else f'{(pc + signed(i,16)*4) & 0x3ffff:#06x}'
        args = f'{branch:#06x},{target}'
    elif name in ('br','brsl','brnz','brz','brhz','brhnz','lqr','stqr','lqa','stqa'):
        addr = ((0 if name in ('lqa','stqa') else pc) + signed(i,16)*4) & 0x3ffff
        args = ('' if name == 'br' else f'r{t},') + f'{addr:#06x}'
    elif name in ('il','ilhu','ilh','fsmbi','iohl','ila'):
        val = (w >> 7 & 0x3ffff) if name == 'ila' else i
        args = f'r{t},' + (str(signed(i,16)) if name == 'il' else hex(val))
    elif name in ('rdch','rchcnt','wrch'):
        args = f'ch{a},r{t}' if name == 'wrch' else f'r{t},ch{a}'
    elif name == 'bi':
        args = f'r{a}'
    elif name in ('gb','gbh','clz','xshw','xsbh','frest','frsqest','orx','fsm','fsmh','bisl','binz','biz'):
        args = f'r{t},r{a}'
    elif name in ('nop','lnop','dsync','sync','stop'):
        args = hex(w & 16383) if name == 'stop' else ''
    elif 0x3b0 <= op < 0x3b8:
        args = f'r{t},r{a},{(173 if op < 0x3b4 else 155)-(w>>14 & 255)}'
    elif 0x1f4 <= op <= 0x1ff or 0x78 <= op <= 0x7f:
        args = f'r{t},r{a},{signed(b,7)}'
    elif name in ('ai','ahi','sfi','ori','orbi','orhi','andi','andbi','andhi','xori',
                  'heqi','cgti','clgti','clgthi','clgtbi','ceqi','ceqhi','ceqbi',
                  'mpyui','lqd','stqd'):
        n = signed(w>>14 & 1023,10)
        args = f'r{t},{16*n}(r{a})' if name.endswith('qd') else f'r{t},r{a},{n}'
    return f'{name:10}{args}'.rstrip()


def load_elf(path):
    data = Path(path).read_bytes()
    if data[:6] != b'\x7fELF\x01\x02' or data[18:20] != b'\x00\x17':
        raise ValueError('Expected ELF32 BE for SPU')
    entry, ph = struct.unpack_from('>II', data, 24)
    size, count = struct.unpack_from('>HH', data, 42)
    ls = bytearray(0x40000)
    for j in range(count):
        kind, offset, addr, _, n, mem = struct.unpack_from('>6I', data, ph+size*j)
        if kind == 1:
            if addr+mem > len(ls) or n > mem or offset+n > len(data):
                raise ValueError('Invalid load segment')
            ls[addr:addr+n] = data[offset:offset+n]
    return entry, ls


if __name__ == '__main__':
    entry, ls = load_elf(sys.argv[1])
    start, end = (int(arg, 16) for arg in sys.argv[2:4])
    for pc in range(start,end,4):
        print(f'{pc:05x}', disasm(pc,struct.unpack_from('>I',ls,pc)[0]))
