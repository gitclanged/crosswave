# How the console draws the background

These notes describe firmware 4.93 in our own words. They contain no code, tables or pictures from it.

| Page | Topic |
|---|---|
| [firmware-formats.md](firmware-formats.md) | The way from `PS3UPDAT.PUP` to `lines.qrc` |
| [render-inputs.md](render-inputs.md) | Settings files, colours, clock, camera, uniforms |
| [wave-cloth.md](wave-cloth.md) | The cloth simulation on the main processor |
| [wave-surface.md](wave-surface.md) | The surface that an SPU program makes from it |
| [particles.md](particles.md) | The sparkles |
| [frame-pipeline.md](frame-pipeline.md) | Order of the passes, tone curve, glare, comparison with a console |
| [rsx-shaders.md](rsx-shaders.md) | Shader format and translation |

The scripts in [`tools/re`](../../tools/re) repeat the checks with your own decrypted firmware modules.
