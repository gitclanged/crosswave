# PowerPC tools for the wave's plug-in

Read and run single functions of `custom_render_plugin.prx`, and check our own formulas against them. Python 3.14,
standard library only. You need your own decrypted copies of the modules. **Listings and JSON output contain console
code or data: write them outside the repository.**

| File | Purpose |
| --- | --- |
| `prx.py` | Loads a decrypted PRX: relocations, imports, exports |
| `ppcdis.py`, `listing.py` | Disassembler; annotated listing of a whole module (about a minute) |
| `pseudo.py` | Folds one or more functions into short expressions |
| `ppcemu.py` | Interpreter for PowerPC and VMX. Unknown instructions stop it |
| `console.py` | The plug-in, the C library from `vsh.elf` and the graphics library `qglbase.prx` in one machine |
| `cloth.py` | **Our reference for the cloth**, rounded like the console |
| `clothcheck.py` | Runs the console's cloth next to `cloth.py` |
| `inputcheck.py` | Runs matrices, uniforms, textures, clock and transitions next to our formulas |

```text
python -I listing.py custom_render_plugin.prx <private>/plugin.lst
python -I pseudo.py custom_render_plugin.prx 4bce0
python -I clothcheck.py custom_render_plugin.prx --vsh vsh.elf --steps 2 --menu <unpacked>/override/day/LINE1.mnu
python -I clothcheck.py custom_render_plugin.prx --vsh vsh.elf --frames 0.0166667,0.05 --json <private>
python -I inputcheck.py custom_render_plugin.prx vsh.elf qglbase.prx
```

`pseudo.py` is a reading aid. Check anything important in the listing or by running it. One cloth step is about
660,000 instructions, which took 2 to 4 seconds here.

The estimate instructions (`vrsqrtefp` and similar) are hardware tables on the console. Here they return the correctly
rounded value. `--est-bits 12` shows how much a result depends on that.

Results are in [wave-cloth.md](../../../docs/reverse-engineering/wave-cloth.md) and
[render-inputs.md](../../../docs/reverse-engineering/render-inputs.md).
