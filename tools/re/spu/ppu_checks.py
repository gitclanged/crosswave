"""Execute the PRX's lattice preparation, coordinate and strip loops in isolation.

Small PowerPC subset for these loops only. Uses the live bytes of the local
plugin, including branch displacements and constants. The float append call
is intercepted. No relocations, OS or graphics context needed.
"""
import struct
import math


def signed(x, width):
    high = 1 << (width-1)
    return ((x & (high*2-1)) ^ high) - high


def fp32(x):
    return struct.unpack('>f', struct.pack('>f', x))[0]


class Loop:
    def __init__(self, plugin):
        self.r = [0]*32
        self.f = [0.]*32
        self.v = [(0.,)*4]*32
        self.cr = [False]*32
        self.ctr = 0
        self.mem = bytearray(0x200000)
        self.mem[:0x9c010] = plugin[0xf0:0x9c100]
        self.r[1] = 0x100000
        self.stream = []
        self.count = 0

    def compare(self, field, a, b):
        self.cr[field:field+3] = [a<b,a>b,a==b]

    def run(self, pc, end):
        r,f,v,m = self.r,self.f,self.v,self.mem
        while pc != end:
            self.count += 1
            if self.count > 2_000_000:
                raise TimeoutError(f'loop at {pc:#x}')
            w = struct.unpack_from('>I',m,pc)[0]
            op = w >> 26
            t,a,b,c = (w>>21)&31,(w>>16)&31,(w>>11)&31,(w>>6)&31
            imm = signed(w,16)
            xo = (w>>1)&1023
            ea = (r[a] if a else 0)+imm
            target = pc+4
            if op == 14:
                r[t] = ea
            elif op == 15:
                r[t] = (r[a] if a else 0)+(imm<<16)
            elif op == 7:
                r[t] = r[a]*imm
            elif op == 10:
                self.compare(t,r[a]&0xffffffff,w&65535)
            elif op == 11:
                self.compare(t,r[a],imm)
            elif op == 16:
                if t in (16,25):
                    self.ctr -= 1
                    take = self.ctr != 0
                elif t in (4,12):
                    take = self.cr[a] == (t==12)
                else:
                    raise ValueError(f'branch options {t}')
                if take:
                    target = pc+(imm&~3)
            elif op == 18:
                target = pc+signed(w & ~3,26)
                if w&1:
                    if target != 0x47c0c:
                        raise ValueError(f'unhandled call {target:#x}')
                    self.stream.append(f[1])
                    target = pc+4
            elif op == 21 and c == 0 and (w>>1)&31 == 31-b:
                r[a] = (r[t]<<b)&0xffffffff
            elif op == 30 and b == 0 and w&2047 == 32:
                r[a] = r[t]&0xffffffff
            elif op == 31 and xo == 0:
                self.compare(t,signed(r[a],32),signed(r[b],32))
            elif op == 31 and xo == 266:
                r[t] = r[a]+r[b]
            elif op == 31 and xo == 444:
                r[a] = r[t]|r[b]
            elif op == 31 and xo == 235:
                r[t] = r[a]*r[b]
            elif op == 31 and xo == 467 and a == 9:
                self.ctr = r[t]
            elif op == 31 and xo == 986:
                r[a] = signed(r[t],32)
            elif op == 31 and xo == 824:
                assert r[t] >= 0
                r[a] = r[t]>>b
            elif op == 31 and xo == 202:
                # addze following a nonnegative srawi in the strip loop
                r[t] = r[a]
            elif op == 31 and xo in (103,231):
                addr = ((r[a] if a else 0)+r[b]) & ~15
                if xo == 103:
                    v[t] = struct.unpack_from('>4f',m,addr)
                else:
                    struct.pack_into('>4f',m,addr,*v[t])
            elif op == 4 and w&63 == 46:
                v[t] = tuple(fp32(math.fma(x,y,z)) for x,y,z in zip(v[a],v[c],v[b]))
            elif op == 32:
                r[t] = struct.unpack_from('>I',m,ea)[0]
            elif op == 36:
                struct.pack_into('>I',m,ea,r[t]&0xffffffff)
            elif op == 62 and not w&3:
                struct.pack_into('>q',m,ea,r[t])
            elif op == 48:
                f[t] = struct.unpack_from('>f',m,ea)[0]
            elif op == 52:
                struct.pack_into('>f',m,ea,f[t])
            elif op == 50:
                # All lfd in this loop load a doubleword for fcfid.
                f[t] = struct.unpack_from('>q',m,ea)[0]
            elif op == 63 and xo == 846:
                f[t] = float(f[b])
            elif op == 63 and xo == 12:
                f[t] = fp32(f[b])
            elif op == 63 and xo == 264:
                f[t] = abs(f[b])
            elif op == 63 and xo == 72:
                f[t] = f[b]
            elif op == 63 and xo == 0:
                self.compare(t,f[a],f[b])
            elif op == 59 and xo == 18:
                f[t] = fp32(f[a]/f[b])
            elif op == 59 and xo == 20:
                f[t] = fp32(f[a]-f[b])
            elif op == 59 and xo&31 == 25:
                f[t] = fp32(f[a]*f[c])
            else:
                raise ValueError(f'unhandled PowerPC instruction at {pc:#x}, {op=} {xo=}')
            pc = target


def streams(plugin):
    p = Loop(plugin)
    p.r[31] = 0x110000
    struct.pack_into('>II',p.mem,p.r[31]+0x2b0,128,128)
    p.run(0x4d1f4,0x4d2f0)
    crd = list(zip(p.stream[::2],p.stream[1::2],strict=True))
    p.r[28] = 0  # output cursor initialized before allocation (0x4d448)
    p.r[3] = 0x120000
    p.run(0x4d450,0x4d5a8)
    indices = struct.unpack_from('>35306I',p.mem,0x120000)
    return crd,indices,p.count


def prepare(plugin, samples, scale1, offset):
    p = Loop(plugin)
    obj, raw, points, padded = 0x110000,0x120000,0x130000,0x140000
    p.r[30] = p.r[31] = obj
    p.r[3] = raw
    struct.pack_into('>I',p.mem,obj+0x24,points)
    struct.pack_into('>I',p.mem,obj+0x54,padded)
    struct.pack_into('>4f',p.mem,obj+0x60,*scale1)
    struct.pack_into('>4f',p.mem,obj+0x80,*offset)
    for j,point in enumerate(samples):
        struct.pack_into('>4f',p.mem,raw+16*j,*point)
    p.run(0x4a854,0x4a8c4)
    p.r[3] = obj
    p.run(0x47b1c,0x47c08)
    return list(struct.iter_unpack('>4f',p.mem[padded:padded+539*16])),p.count
