"""Reads the glare and tone settings of a preset from the user's own unpacked lines.qrc."""

import os

# Names as in trace.py, and the keys of HDR.mnu.
KEYS = {"EXPOSURE": "EXPOSURE", "WHITE": "WHITE LEVEL", "LEVEL": "GLARE LEVEL", "THRESH": "GLARE THRESH",
        "R": "GAUSSIAN RAD R", "G": "GAUSSIAN RAD G", "B": "GAUSSIAN RAD B", "POW": "GLARE SUM POW"}


def hdr(lines_dir, preset):
    """The general file first, then the one in the preset's folder, which replaces the keys it contains."""
    values = {}
    for path in ("HDR.mnu", os.path.join("override", preset, "HDR.mnu")):
        with open(os.path.join(lines_dir, path), encoding="ascii") as file:
            rows = [line.strip().split(":") for line in file]
        values |= {row[0]: float(row[2]) for row in rows if len(row) == 3}
    return {name: values[key] for name, key in KEYS.items()}
