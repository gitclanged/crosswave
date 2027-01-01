# 0002: Firmware data never leaves the user's PC

Date: 2026-12-31. Status: accepted.

## Context

The wave's colours, textures, tuning values and shaders belong to Sony. Crosswave cannot ship them. Sony offers the
PS3 system software as a free download.

## Decision

The installer asks the user for their own `PS3UPDAT.PUP`, verifies it, reads the one resource file it needs
(`lines.qrc`) and writes the required members to `wave.cwpack` in the install folder. Nothing is uploaded, and the
PUP is not modified or copied. The repository and the release files contain no Sony data. `.gitignore` blocks the
relevant file types, and tests that need real firmware read its location from an environment variable and skip
themselves without it.

The package inside a PUP is encrypted with fixed, publicly known constants that every open-source PUP tool and
emulator contains. Crosswave contains them too, because the file cannot be read without them.

## Consequences

- Setup needs a 200 MB file that the user has to find. The installer links to Sony's page and explains each problem.
- The Wallpaper Engine build contains extracted data, so it is for personal use and must not be published.
- Anyone who distributes Crosswave should check whether including those constants is acceptable where they live.
