"""Independent scalar reference for the 4.93 wave mesh. No firmware tables.

Arguments are sequences of big-endian-decoded float4s, in memory order.
Use exact binary32 inputs. PPU preparation and SPU evaluation are separate.
"""
import math
import struct
from functools import cache


def f32(x):
    return struct.unpack('>f', struct.pack('>f', x))[0]


def rz(x):
    """SPU extended finite range, round toward zero; flush exponent zero."""
    m, e = math.frexp(x)
    if e < -125:
        return 0.
    if e > 129:
        return math.copysign(math.ldexp(16777215., 105), x)
    return math.ldexp(int(m * 16777216), e - 24)


def add(x, y):
    z = x + y
    v = rz(z)
    if z == v and z and x*y < 0:
        # An opposite-signed limb may be too small to move a binary64 sum.
        if abs(x) < abs(y):
            x, y = y, x
        if (y - (z - x))*z < 0:
            return rz(math.nextafter(z, 0))
    return v


def reciprocal(x):
    """Model of FREST followed by FI. Coefficients are estimated, see README."""
    if not x:
        return rz(2.**129)
    m, e = math.frexp(abs(x))
    j = int(64*m) - 32
    a = (32+j)/32
    lo, mid, hi = 2/a, 2/(a+1/64), 2/(a+1/32)
    slope = (lo-hi)*2
    intercept = lo - ((lo+hi)/2 - mid)/2 + (j%2)*slope/2
    base = round(intercept*8192)
    step = round(slope*8192)
    phase = (m*32) % 1
    return math.copysign(rz(math.ldexp((base-step*phase)/8192,-e)),x)


def prepare_lattice(samples, scale1, offset):
    """PPU readback and padding. 128 raw RGBA values in x-major (x fastest) order."""
    if len(samples) != 128:
        raise ValueError('expected 8 by 4 by 4 samples')
    points = [tuple(f32(a*b+c) for a,b,c in zip(s,scale1,offset)) for s in samples]
    def edge(i, n):
        return min(n-1,max(0,i-1))
    return [points[edge(x,8) + 8*(edge(y,4) + 4*edge(z,4))]
            for z in range(7) for y in range(7) for x in range(11)]


def transform(columns, p):
    # Matrix-vector and the four-way z blend use separate FM and FA.
    def component(row):
        x,y,z,w = (rz(a*b) for a,b in zip(row,p))
        return add(add(add(x,y),z),w)
    return tuple(component(row) for row in zip(*columns))


def ffd_weights(t):
    sq = rz(t*t)
    cube = rz(sq*t)
    sixth = rz(1/6)
    half = rz(3*sixth)
    unit = rz(6*sixth)
    return transform(((-sixth,half,-half,sixth), (half,-unit,half,0),
                      (-half,0,half,0), (sixth,4*sixth,sixth,0)), (cube,sq,t,1))


def deform(p, lattice, scale1, scale2, offset):
    linear = tuple(rz(add(x,-o)*reciprocal(s)) for x,o,s in zip(p,offset,scale1))
    upper = struct.unpack('>f',bytes.fromhex('3f7fbe76'))[0]
    coord = [min(upper,max(0,x))*n for x,n in zip(linear,(8,4,4))]
    i,j,k = map(int,coord)
    bx,by,bz = map(ffd_weights, (v-int(v) for v in coord))
    delta = (0.,)*4
    for x in (3,0,1,2):
        for y in (3,0,1,2):
            base = i+x+11*(j+y+7*k)
            zsum = transform([lattice[base+77*z] for z in range(4)],bz)
            weight = rz(bx[x]*by[y])
            delta = tuple(add(a,rz(weight*b)) for a,b in zip(delta,zsum))
    return tuple(rz(add(a,b)*s) for a,b,s in zip(linear,delta,scale2))


@cache
def basis(sample):
    """Eight phases used by each patch. Return position and first derivative."""
    t = 16*sample/127
    b = ((1-t)**3/6, 2/3-t*t+t**3/2, 1/6+t/2+t*t/2-t**3/2, t**3/6)
    d = (-.5*(1-t)**2, -2*t+1.5*t*t, .5+t-1.5*t*t, .5*t*t)
    return tuple(tuple(rz(round(x,6)) for x in row) for row in (b,d))


def blend(points, weights):
    # First multiply lane 1, then three fused multiply-adds.
    a,b,c,d = weights
    return tuple(add(w*d,add(z*c,add(x*a,rz(y*b)))) for x,y,z,w in zip(*points))


def tessellate(net):
    """Yield 128x128 (clip position4, normal4) in vertex buffer order."""
    # Collapse the fast, along-strand direction once per control row.
    lines = []
    for r in range(19):
        row = []
        for col in range(128):
            start = 19*r+col//8
            patch = net[start:start+4]
            b,d = basis(col%8)
            row.append((blend(patch,b),blend(patch,d)))
        lines.append(row)
    for row in range(128):
        b,d = basis(row%8)
        for controls in zip(*lines[row//8:row//8+4]):
            p,t = zip(*controls)
            pos = blend(p,b)
            across = blend(p,d)
            along = blend(t,b)
            normal = tuple(add(across[j]*along[k],-rz(across[k]*along[j]))
                           for j,k in ((1,2),(2,0),(0,1)))
            yield pos, (*normal,0.)


def surface(cloth, lattice, matrix, scale1, scale2, offset):
    if (len(cloth),len(lattice),len(matrix)) != (361,539,4):
        raise ValueError('expected 361 cloth points, 539 controls and 4 matrix columns')
    net = [transform(matrix,deform(p,lattice,scale1,scale2,offset)) for p in cloth]
    return tessellate(net)


def crd():
    """PPU binary32 UV stream, independent of mesh deformation."""
    axis = [f32(i/127) for i in range(128)]
    ramp = [min(1.,f32(10*f32(.5-abs(f32(.5-t))))) for t in axis]
    for i in range(128):
        for j in range(128):
            yield axis[i], f32(ramp[i]*ramp[j])


def strip():
    """PPU full-resolution strip including all-ones primitive restarts."""
    for start in range(0,128,16):
        for row in range(127):
            for col in range(start,min(start+17,128)):
                n = row*128+col
                yield n
                yield n+128
            yield 0xffffffff
