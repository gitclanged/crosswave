# Firmware file formats

How `crates/crosswave-firmware` gets from `PS3UPDAT.PUP` to the files of `lines.qrc`. Everything here was checked
against the 4.93 update unless marked otherwise. Integers are big-endian except in DDS and TGA files.

```text
PS3UPDAT.PUP                        SCEUF container, HMAC-SHA1 per member
└─ member 0x300                     tar with 50 files
   └─ dev_flash_013.tar.aa.<date>   SCE package: AES, then zlib
      └─ third section              tar
         └─ dev_flash/vsh/resource/qgl/lines.qrc
            └─ QRCC (zlib) → QRCF   159 files
```

## Update file (`SCEUF`)

| Offset | Size | Field |
|---|---|---|
| 0x00 | 8 | `SCEUF\0\0\0` |
| 0x08 | 8 | Container version (1) |
| 0x10 | 8 | Build number (68500, the same as in the console's `version.txt`) |
| 0x18 | 8 | Member count *n* (9) |
| 0x20 | 8 | Header size: 0x30 + 0x40 × *n* + 0x20 |
| 0x28 | 8 | Size of all data after the header; header plus data is the exact file size |
| 0x30 | 0x20 × *n* | Members: id, offset, size, zero (8 bytes each) |
| … | 0x20 × *n* | Digests: member index (8), HMAC-SHA1 (20), zero (4) |
| … | 0x20 | HMAC-SHA1 of everything before it (20), zero (12) |

All digests use one fixed 64-byte key. Member 0x100 is the version as text (`4.93` and a line feed), 0x300 the system
files. The header is checked first, so a file that is too short for an intact header is an incomplete download and
any other mismatch is damage.

## Tar archives

The outer archive uses the old GNU header (`ustar`, two spaces). In that flavour the bytes at 345 are not a path
prefix. Of its 50 files, 23 are named `dev_flash_NNN.tar.aa.<date>` and one `dev_flash3_023.tar.aa.<date>`.
Together they hold 1153 entries, none with a path of 100 characters or more.

`lines.qrc` is entry 99 of package 013, 7.2 MB into an archive of 9.2 MB. The code tries that package first and then
all others, because other firmware versions may divide the files differently.

## System packages (`SCE\0`, type 3)

| Offset | Size | Field |
|---|---|---|
| 0x00 | 4 | `SCE\0` |
| 0x04 | 4 | Version (2) |
| 0x08 | 2 | Key revision (0; the top bit marks debug packages, which are not supported) |
| 0x0A | 2 | Type (3) |
| 0x0C | 4 | Distance from 0x20 to the metadata info (0) |
| 0x10 | 8 | Header size (0x280) |
| 0x18 | 8 | Size of the unpacked content plus 0x80 for the two description sections |

Decryption has three steps:

1. **Metadata info**, 64 bytes: AES-256-CBC with the fixed package key and IV. It holds a 16-byte key and a 16-byte
   IV, each followed by 16 zero bytes. The zeros show whether decryption worked.
2. **The rest of the header**: AES-128-CTR with that key and IV. It starts with a 32-byte header (section count at
   0x0C, key slot count at 0x10), then 48 bytes per section, then 16-byte key slots.
3. **Each section**: AES-128-CTR with the key and IV from the slots it names, if it is encrypted.

| Offset in section entry | Size | Field |
|---|---|---|
| 0x00 | 8 | Offset in the package |
| 0x08 | 8 | Stored size |
| 0x10 | 4 + 4 | Type, index |
| 0x18 | 4 | 2 if the section has a digest |
| 0x1C | 4 | First digest slot: HMAC-SHA1 (20 bytes in two slots), then its 64-byte key (four slots) |
| 0x20 | 4 | 3 if encrypted |
| 0x24 | 4 + 4 | Key slot, IV slot |
| 0x2C | 4 | 2 if compressed (zlib) |

The digest covers the decrypted but still compressed bytes. All 72 sections of the 24 packages match theirs. Every
package has three sections: two plain 64-byte descriptions and the encrypted, compressed tar. The code recognises the
tar by its content, not by its position.

The header's signature is not checked. It would prove that Sony made the package, whereas the digests only prove that
the file is undamaged: their keys are public or stored beside them.

## Resource archives (`QRCC`, `QRCF`)

`QRCC` is the magic, the unpacked size (4 bytes) and a zlib stream of a `QRCF` image. `icontex.qrc` is stored as plain
`QRCF`; the other seven archives in that folder are `QRCC`.

`QRCF` is a binary XML document. After the magic and version (0x110) come (offset, size) pairs for its tables:

| Header offset | Table |
|---|---|
| 0x08 | Tree |
| 0x10 | Ids |
| 0x18 | Strings |
| 0x20, 0x28 | Empty in every archive seen |
| 0x30 | File data |

A tree node is seven 32-bit words: name (string offset), attribute count, then the offsets of its parent, previous and
next sibling, and first and last child, with all ones for none. Its attributes follow, four words each: name, type and
two value words. Nodes are stored back to back in document order. The document is `qrc` › `file-table` › `file`, and each
`file` has:

- `src`, type 6: offset and **exact** size in the file data. Files start on 16-byte boundaries and the gap is zero.
- `id`, type 7: offset in the id table, which holds the offset of the owning node (4 bytes) and the path, ending in zero.
- In `icontex.qrc` only, a `size` attribute of type 1, which the code ignores.

## Settings (`.mnu`)

Text that starts with `#MNU_1.0`, then one `key:type:value` per line. Keys contain spaces and are case-sensitive. Both LF
and CRLF files occur. `override/yoake/HDR.mnu` has a trailing space after one value. All 69 files in `lines.qrc` use only
`int` and `float`, have a single `#` line and repeat no key. The files differ in which keys they have: some `BACKGROUND.mnu`
files add day and night blending, for example.

Two files in `icons.qrc` use an older `KEY=[value]` form without the `#MNU` line. They are not read.

The parser keeps repeated keys and lets the last one win. That is our choice; the console's behaviour is unknown.

## Textures

**DDS**: the 24 monthly backgrounds are 64 × 32 pixels, 32 bits, with five levels down to 4 × 2. Levels and rows are
tightly packed (128 + 10912 = 11040 bytes). The channel masks give B, G, R, A byte order, and alpha is always 255. The
pitch field differs: day files hold the size of the first level (8192) with the matching flag, night files hold the row
size (256) without a flag. Both have the same layout. Night levels are 2 × 2 averages to within 0.5 steps; the small levels
of the day files differ from that by up to 7.8 steps on average, so the stored levels must be used, not regenerated ones.

**TGA**: all six images are uncompressed true colour (type 2) and declare a bottom-left origin.

| File | Size | Bits | Notes |
|---|---|---|---|
| `textures/TGA/Noise.tga` | 64 × 64 | 24 | 1-byte image id; extension area after the pixels |
| `textures/TGA/freslut.tga`, `freslut2.tga` | 512 × 1 | 32 | Alpha always 255 |
| `textures/TGA/freslut0.tga`, `freslut1.tga` | 512 × 1 | 24 | |
| `particles/proc_iridescent.tga` | 128 × 128 | 32 | Header declares no alpha bits; alpha always 255 |

All have the 26-byte version 2 footer. Run-length encoding does not occur, but the reader supports it. The reader keeps
rows in file order and reports the declared origin. Whether the console flips them on upload is not established here.
