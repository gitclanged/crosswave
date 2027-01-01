"""Reproduce the wave comparisons locally. Inputs and optional vectors stay private."""
import argparse
import json
import math
from pathlib import Path
from random import Random
import struct
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from spu import SPU
import surface_ref as ref
import ppu_checks


def pack(points):
    return b''.join(struct.pack('>4f', *p) for p in points)


def check(name, actual, expected):
    assert len(actual) == len(expected)
    errors = [(abs(a-b), abs(a-b)/max(abs(a), 1.e-30))
              for left,right in zip(actual,expected)
              for a,b in zip(left,right,strict=True)]
    absolute = max(a for a,_ in errors)
    relative = max(r for _,r in errors)
    print(f'  {name}: {len(errors)} components, max abs {absolute:.8g}, rel {relative:.8g}')
    assert absolute == 0., name


def particles(elf):
    # A synthetic 512-slot batch. The record size is 56 bytes, preceded
    # by 128 bytes of common parameters. Use distinct source and output.
    cpu = SPU(elf)
    cpu.map(0x10000,128)
    jobs = cpu.map(0x20000,640)
    for addr in range(0x30000,0xc0000,0x10000):
        cpu.map(addr,0x10000)
    struct.pack_into('>I',jobs,464,1)
    struct.pack_into('>14I',jobs,128,0x30000,0x40000,1,0x50000,512,0x60000,0,
                     0x70000,0x80000,0x90000,0x1234,0xa0000,0,0)
    struct.pack_into('>3I',cpu.mem(0x60000,16),0,0xb0000,0,512)
    cpu.task(0x10000,0x20000)
    result = cpu.run(5_000_000)
    print(f'particles: {result}, {cpu.count} instructions, {len(cpu.dma)} DMA')
    assert result == 'exit' and cpu.dma[-1][4:] == (0x90000,4)
    assert cpu.events == [('wait',16),('signal',8),('wait',32),('policy',0)]
    assert cpu.mem(0x90000,4) == struct.pack('>I',0x1234)
    print('  completion bytes', cpu.mem(0x90000,4).hex())


def cases(lines, plugin):
    rng = Random(493)
    def vec(lo=-1.,hi=1.):
        return tuple(ref.f32(rng.uniform(lo,hi)) for _ in range(4))

    # Independent controls, non-affine matrix, negative and overshoot coordinates.
    yield 'random', [vec(-1.,2.) for _ in range(361)], [vec() for _ in range(539)], \
        [vec() for _ in range(4)], vec(.5,1.5), vec(1.,3.), vec(), None
    yield 'random_padded', [vec(-1.,2.) for _ in range(361)], None, \
        [vec() for _ in range(4)], vec(.5,1.5), vec(1.,3.), vec(), [vec() for _ in range(128)]

    # Mode 1 seed from the PPU initializer. Read the local data, never embed it.
    cloth = [(*struct.unpack_from('>3f',plugin,0xf0+0x97c18+12*j),1.) for j in range(361)]
    params = {}
    for line in (lines/'LINE1.mnu').read_text(encoding='ascii').splitlines():
        if ':float:' in line:
            key,val = line.split(':float:')
            params[key] = ref.f32(float(val))
    def xyz(key):
        return tuple(params[key+' '+k] for k in 'XYZ')
    s1,s2,off = [(*xyz(key),1.) for key in ('FFD SCALE1','FFD SCALE2','FFD OFFSET')]
    # Axis-angle pose from the menu. The projection is the one that ps3waves (https://github.com/aaslam12/ps3waves)
    # published from a captured frame. No live camera required.
    axis = xyz('ANG')
    x,y,z = (a/math.hypot(*axis) for a in axis)
    angle = math.radians(params['ANG ROT'])
    c,s = math.cos(angle),math.sin(angle)
    d = 1-c
    world = [(c+x*x*d,y*x*d+z*s,z*x*d-y*s,0.),
             (x*y*d-z*s,c+y*y*d,z*y*d+x*s,0.),
             (x*z*d+y*s,y*z*d-x*s,c+z*z*d,0.),
             (*xyz('POS'),1.)]
    def project(x,y,z,w):
        return tuple(map(ref.f32, (1.1282*x,2.00569*y,1.80038*w-1.0002*z,2*w-z)))
    matrix = [project(*column) for column in world]
    # Synthetic smooth readback. Use the quadratic x profile and an independent
    # oscillation in y. The test begins after the RSX fragment stage.
    def sample(u,w):
        return (ref.f32(.2*u+1.3*u*u-.15),
                ref.f32(.4*math.sin(7*u+.3)+.1*math.cos(6*w)),0.,0.)
    samples = [sample(i/8,k/4) for k in range(4) for _ in range(4) for i in range(8)]
    yield 'mode1',cloth,None,matrix,s1,s2,off,samples


def compare_fits(cloth, lattice, s1, s2, observed):
    """RMS error of three x shortcuts on the mode-1 profile (constant in y,z)."""
    linear = [p[0]*ref.reciprocal(s1[0]) for p in cloth]
    def displacement(t):
        cell = min(.9989999532699585,max(0,t))*8
        i = int(cell)
        return sum(a*lattice[i+j][0] for j,a in enumerate(ref.ffd_weights(cell-i)))
    for multiplier,shift in ((s1[0],0.),(0.,0.),(0.,.048)):
        predicted = (s2[0]*(multiplier*u+displacement(u+shift)) for u in linear)
        squared = [(x-v[0])**2 for x,v in zip(predicted,observed,strict=True)]
        rms = math.sqrt(sum(squared)/len(squared))
        print(f'  x multiplier {multiplier:g}, shift {shift:g}, RMS {rms:.5f}')


def verify(elf, plugin, uv, path, case):
    name,cloth,lat,matrix,s1,s2,off,raw = case
    print(name)
    if raw is not None:
        lat,n = ppu_checks.prepare(plugin,raw,s1,off)
        print(f'  PPU readback and padding: {n} instructions')
        check('expanded controls',lat,ref.prepare_lattice(raw,s1,off))
    cpu = SPU(elf)
    control = cpu.map(0x10000,128)
    struct.pack_into('>III',control,0,0,0x11000,0x12000)
    jobs = cpu.map(0x20000,256)
    struct.pack_into('>II',jobs,0,0x13000,1)
    struct.pack_into('>8I12f',jobs,16,0x100000,0x30000,1,0x40000,0x50000,0,0,0,
                     *s1,*s2,*off)
    cpu.map(0x30000,pack(cloth))
    cpu.map(0x40000,pack(matrix))
    cpu.map(0x50000,pack(lat)+struct.pack('>I',539)+bytes(76))
    out = cpu.map(0x100000,0x80000)
    snapshots = {}
    def snapshot(spu):
        snapshots[spu.pc] = bytes(spu.ls[0x9c00:0xb290])
    cpu.hook(0x54b8,snapshot)
    cpu.hook(0x54e0,snapshot)
    cpu.task(0x10000,0x20000)
    result = cpu.run(5_000_000)
    print(f'  spline: {result}, {cpu.count} instructions, {len(cpu.dma)} DMA')
    assert result == 'exit'
    assert cpu.events == [('wait',16),('signal',8),('wait',32),('policy',0)]
    assert sorted((a,n) for _,cmd,_,_,a,n in cpu.dma if cmd=='PUT') == [
        (0x100000+256*j,256) for j in range(2048)]
    for i in range(8):
        for addr,weights in zip((0xd600,0xde00),ref.basis(i)):
            assert struct.unpack_from('>4f',cpu.ls,addr+i*256)==weights
    net = [ref.deform(p,lat,s1,s2,off) for p in cloth]
    clip = [ref.transform(matrix,p) for p in net]
    for pc,points in ((0x54b8,net),(0x54e0,clip)):
        check(hex(pc),list(struct.iter_unpack('>4f',snapshots[pc])),points)
        assert snapshots[pc] == pack(points)
    if name == 'mode1':
        compare_fits(cloth,lat,s1,s2,net)
    actual = list(struct.iter_unpack('>8f',out))
    expected = list(ref.tessellate(clip))
    check('position',[v[:4] for v in actual],[p for p,n in expected])
    check('normal',[v[4:] for v in actual],[n for p,n in expected])
    assert out == pack(x for pair in expected for x in pair)
    if path is not None:
        path.mkdir(parents=True,exist_ok=True)
        probes = (0,1,7,8,127,128,129,1650,4095,8256,15480,16383)
        payload = dict(name=name, scale1=s1, scale2=s2, offset=off, matrix_columns=matrix,
                       cloth=cloth, raw_rgba=raw, lattice=lat,
                       controls=[dict(index=j,ffd=net[j],clip=clip[j])
                                 for j in (0,1,18,19,180,342,360)],
                       vertices=[dict(index=j,position=actual[j][:4],normal=actual[j][4:],
                                      crd=uv[j]) for j in probes])
        (path/(name+'.json')).write_text(json.dumps(payload,allow_nan=False)+'\n',encoding='utf8')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('research',type=Path,help='directory with lines/ and prx/')
    parser.add_argument('--vectors',type=Path,help='optional private output directory outside the repo')
    args = parser.parse_args()
    lines = args.research/'lines'
    plugin = (args.research/'prx/custom_render_plugin.prx').read_bytes()
    particles(lines/'spurs/particles/particles/particles.elf')
    uv,indices,steps = ppu_checks.streams(plugin)
    print(f'PPU static streams: {steps} instructions, {len(indices)} indices')
    assert indices == tuple(ref.strip())
    check('crd',uv,list(ref.crd()))
    for case in cases(lines,plugin):
        verify(lines/'spurs/moyou/spline/spline.elf',plugin,uv,args.vectors,case)


if __name__ == '__main__':
    main()
