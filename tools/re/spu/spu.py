"""SPU task harness, no dependencies beyond Python and the adjacent Rust core."""
from collections import deque
from ctypes import CDLL, POINTER, Structure, c_uint8, c_uint32, c_uint64
from functools import cache
import hashlib
from pathlib import Path
import platform
import struct
import subprocess
import sys
import tempfile

if __package__:
    from .disasm import disasm, load_elf
else:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from disasm import disasm, load_elf


class State(Structure):
    _fields_ = [('r', c_uint32 * 4 * 128), ('pc', c_uint32),
                ('ch', c_uint32 * 128), ('count', c_uint64),
                ('ls', c_uint8 * 0x40000), ('hooks', c_uint8 * 0x10000)]


@cache
def build():
    here = Path(__file__).resolve().parent
    src = here / 'core.rs'
    suffix = {'win32':'.dll', 'darwin':'.dylib'}.get(sys.platform,'.so')
    # A DLL loaded by a sibling process cannot be overwritten on Windows.
    revision = hashlib.sha256(src.read_bytes()).hexdigest()[:16]
    lib = here / f'spu_core.{platform.machine()}.{revision}{suffix}'
    if not lib.exists():
        with tempfile.TemporaryDirectory(dir=here) as tmp:
            output = Path(tmp) / ('spu_core' + suffix)
            subprocess.run(['rustc','-O','--edition','2024','--crate-type','cdylib',str(src),
                            '-o',str(output)], cwd=tmp, check=True)
            try:
                output.replace(lib)
            except PermissionError:
                if not lib.is_file():
                    raise
    core = CDLL(str(lib))
    core.execute.argtypes = [POINTER(State), c_uint64]
    core.execute.restype = c_uint32
    return core


class SPU:
    """One task with strict, disjoint EA mappings. Word 0 is the preferred slot."""
    def __init__(self, elf):
        self.core = build()
        self.state = State()
        self.r = self.state.r
        self.ls = memoryview(self.state.ls).cast('B')
        self.pc, image = load_elf(elf)
        self.entry = self.pc
        self.ls[:] = image
        self.maps = {}
        self.hooks = {}
        self.dma = []
        self.events = []
        self.mailbox = deque()
        self.reservation = None

    pc = property(lambda self: self.state.pc,
                  lambda self, addr: setattr(self.state,'pc',addr))
    count = property(lambda self: self.state.count)

    def set(self, reg, *words):
        self.r[reg][:] = (*words, *(0,)*(4-len(words)))

    def map(self, ea, data):
        buf = bytearray(data)
        if any(k < ea+len(buf) and ea < k+len(v) for k,v in self.maps.items()):
            raise ValueError(f'overlapping mapping at {ea:#x}')
        self.maps[ea] = buf
        return buf

    def mem(self, ea, length):
        for base, data in self.maps.items():
            if base <= ea and ea+length <= base+len(data):
                return memoryview(data)[ea-base:ea-base+length]
        raise KeyError(f'unmapped EA {ea:#x} size {length:#x} DMA {self.dma[-1:]}')

    def _move(self, get, tag, ls, ea, size):
        if not size:
            return
        self.dma.append((self.pc-4,'GET' if get else 'PUT',tag,ls,ea,size))
        buf = self.mem(ea,size)
        if get:
            self.ls[ls:ls+size] = buf
        else:
            buf[:] = self.ls[ls:ls+size]

    def _channel(self):
        ch = self.state.ch
        chan = struct.unpack_from('>I',self.ls,self.pc-4)[0] >> 7 & 127
        if chan != 21:
            self.events.append(('mail',chan,ch[chan]))
            self.mailbox.append((chan,ch[chan]))
            return
        ls,hi,lo,size,tag,cmd = ch[16:22]
        cmd &= 255
        ea = (hi<<32)|lo
        if cmd in (0xd0,0xb4,0xb0,0xb8):
            # GETLLAR, PUTLLC, PUTLLUC and PUTQLLUC. Single agent.
            if cmd == 0xd0:
                self._move(True,tag,ls,ea,128)
                self.reservation = ea,bytes(self.mem(ea,128))
                ch[27] = 4
            elif cmd == 0xb4 and self.reservation != (ea,bytes(self.mem(ea,128))):
                self.reservation = None
                ch[27] = 1
            else:
                self._move(False,tag,ls,ea,128)
                self.reservation = None
                if cmd != 0xb8:
                    ch[27] = 0 if cmd == 0xb4 else 2
        elif cmd & ~7 in (0x20,0x40):
            get = bool(cmd & 0x40)
            if cmd & 4:
                for at in range(lo,lo+size,8):
                    flags,n,addr = struct.unpack_from('>HHI',self.ls,at)
                    if flags & 0x8000:
                        raise RuntimeError('DMA list stall requested')
                    self._move(get,tag,(ls & ~15)+(addr & 15),(hi<<32)|addr,n)
                    if n:
                        ls += max(n,16)
            else:
                self._move(get,tag,ls,ea,size)
        elif cmd not in (0xc0,0xc8,0xcc):
            raise RuntimeError(f'unknown DMA command {cmd:#x} at {self.pc-4:#x}')

    def hook(self, addr, callback):
        """Before instruction. Return a string to pause, change pc to skip, or just observe."""
        self.state.hooks[addr>>2] = int(callback is not None)
        self.hooks[addr] = callback

    def ret(self, *words):
        self.set(3,*words)
        self.pc = self.r[0][0]

    def task(self, control, jobs, frames=1):
        """Start a 4.93 task at its ELF entry, delivering frame events then shutdown."""
        self.pc = self.entry
        self.set(3,control,jobs)
        self.pending = deque([16]*frames + [32])
        def wait(cpu):
            val = cpu.pending.popleft()
            cpu.events.append(('wait',val))
            cpu.ret(val)
        def signal(cpu):
            cpu.events.append(('signal',cpu.r[4][0]))
            cpu.ret(0)
        def exit_task(cpu):
            cpu.events.append(('policy',cpu.r[3][0]))
            return 'exit'
        main = 0x30dc + 4*((struct.unpack_from('>I',self.ls,0x30dc)[0]>>7)&65535)
        wait_pc, clear_pc, set_pc = {0x5ec8:(0x38b0,0x3900,0x5950),
                                     0x80e8:(0x3968,0x39b8,0x6608)}[main]
        self.hook(wait_pc,wait)
        self.hook(clear_pc,lambda cpu: cpu.ret(0))
        self.hook(set_pc,signal)
        struct.pack_into('>I',self.ls,0x2fb8,0x2000)
        struct.pack_into('>I',self.ls,0x20c4,0x2100)
        self.hook(0x2100,exit_task)

    def insn(self, pc=None):
        pc = self.pc if pc is None else pc
        return disasm(pc,struct.unpack_from('>I',self.ls,pc)[0])

    def run(self, budget=100_000_000):
        """Run until STOP, policy exit, pause hook or an exception. Budget counts instructions."""
        end = self.count + budget
        single = False
        while self.count < end:
            if single:
                at = self.pc>>2
                self.state.hooks[at] = 0
                why = self.core.execute(self.state,self.count+1)
                self.state.hooks[at] = int(self.hooks.get(at*4) is not None)
                single = False
                if why == 6:
                    continue
            else:
                why = self.core.execute(self.state,end)
            if why == 1:
                return 'stop'
            if why == 2:
                self._channel()
            elif why == 5:
                before = self.pc
                reason = self.hooks[before](self)
                if reason is not None:
                    return reason
                single = before == self.pc
            elif why == 6:
                break
            else:
                addr = (self.pc-4) & 0x3ffff
                raise RuntimeError(f'trap {why} at {addr:#x}: {self.insn(addr)}')
        raise TimeoutError(f'budget reached at {self.pc:#x}: {self.insn()}')
