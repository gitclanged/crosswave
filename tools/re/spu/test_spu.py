"""Device and instruction smoke tests. Point at the local research directory."""
from pathlib import Path
import struct
import sys
import unittest

sys.path.insert(0,str(Path(__file__).resolve().parent))
from spu import SPU

root = Path('research/lines/spurs')
spline = root/'moyou/spline/spline.elf'
particles = root/'particles/particles/particles.elf'


def rr(op, t, a=0, b=0):
    return (op<<21)|(b<<14)|(a<<7)|t


class SPUTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not spline.is_file() or not particles.is_file():
            raise unittest.SkipTest('private task images not present')

    def setUp(self):
        self.cpu = SPU(spline)

    def execute(self,*words):
        self.cpu.pc = 0x1000
        struct.pack_into(f'>{len(words)+1}I',self.cpu.ls,0x1000,*words,0)
        self.assertEqual(self.cpu.run(32),'stop')

    def dma(self, cmd, ls=0x2000, ea=0x10000, size=128):
        for i,v in enumerate((ls,ea>>32,ea,size,3,cmd)):
            self.cpu.set(i,v)
        self.execute(*(rr(0x10d,i,16+i) for i in range(6)))

    def test_opcodes(self):
        for elf,end in [(spline,0x8758),(particles,0xa9e8)]:
            cpu = SPU(elf)
            code = bytes(cpu.ls[0x3010:end])
            names = set()
            for w, in struct.iter_unpack('>I',code):
                # Probe only the dispatcher, no DMA side effects or taken branches.
                cpu.pc = 0x1000
                struct.pack_into('>I',cpu.ls,cpu.pc,w)
                name = cpu.insn().split()[0]
                self.assertNotEqual(name,'.long')
                self.assertNotEqual(cpu.core.execute(cpu.state,cpu.count+1),3,name)
                names.add(name)
            print(elf.name, len(code)//4, 'words,',len(names),'mnemonics')

    def test_single(self):
        cpu = self.cpu
        cpu.set(1,0x3f800000,0x7f800000,0xffffffff,0x007fffff)
        cpu.set(2,0x80800000,0x7f800000,0xffffffff,0x007fffff)
        self.execute(rr(0x2c4,3,1,2))
        self.assertEqual(cpu.r[3][:],[0x3f7fffff,0x7fffffff,0xffffffff,0])
        # (1+2^-23)^2 - (1+2^-22) = 2^-46 only if the multiply is fused.
        cpu.set(1,0x3f800001)
        cpu.set(2,0xbf800002)
        self.execute(rr(0x700+3,2,1,1))
        self.assertEqual(cpu.r[3][0],(127-46)<<23)

    def test_lists_and_tags(self):
        cpu = self.cpu
        data = cpu.map(0x10000,bytes(range(128)))
        struct.pack_into('>HHIHHI',cpu.ls,0x1800,0,16,0x10010,0,16,0x10040)
        self.dma(0x46,ea=0x1800,size=16)
        self.assertEqual(cpu.ls[0x2000:0x2020],data[16:32]+data[64:80])
        cpu.ls[0x2000:0x2020] = bytes(32)
        self.dma(0x25,ea=0x1800,size=16)
        self.assertEqual(data[16:32]+data[64:80],bytes(32))
        cpu.set(1,8)
        cpu.set(2,2)
        self.execute(rr(0x10d,1,22),rr(0x10d,2,23),rr(0xd,3,24))
        self.assertEqual(cpu.r[3][0],8)

    def test_reservation(self):
        buf = self.cpu.map(0x10000,128)
        self.dma(0xd0)
        buf[0] = 3
        self.dma(0xb4)
        self.assertEqual(self.cpu.state.ch[27],1)
        self.assertEqual(buf[0],3)
        self.dma(0xd0)
        self.cpu.ls[0x2000] = 4
        self.dma(0xb4)
        self.assertEqual(self.cpu.state.ch[27],0)
        self.assertEqual(buf[0],4)

    def test_events(self):
        for elf,size in [(spline,256),(particles,640)]:
            cpu = SPU(elf)
            cpu.map(0x10000,128)
            cpu.map(0x20000,size)
            cpu.task(0x10000,0x20000,2)
            self.assertEqual(cpu.run(10000),'exit')
            self.assertEqual(cpu.events,[('wait',16),('signal',8)]*2+[('wait',32),('policy',0)])

    def test_decrementer(self):
        self.cpu.set(1,100)
        self.execute(rr(0x10d,1,7),rr(0xd,2,8))
        self.assertEqual(self.cpu.r[2][0],99)


if __name__ == '__main__':
    root = Path(sys.argv.pop(1))/'lines/spurs'
    spline = root/'moyou/spline/spline.elf'
    particles = root/'particles/particles/particles.elf'
    if not (spline.is_file() and particles.is_file()):
        sys.exit('expected both task images under ' + str(root))
    unittest.main()
