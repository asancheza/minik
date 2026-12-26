#!/usr/bin/env python3
"""Generate the bounded DejaVu Sans Mono supplement using ImageMagick/FreeType."""
import argparse
import re
from pathlib import Path
import subprocess

DECLARATION = re.search(r'^pub const LATIN_CHARACTERS: &str = "([^"]*)";$',
                       (Path(__file__).resolve().parent.parent / "apps/src/ui.rs").read_text(encoding="utf-8"),
                       re.MULTILINE)
if DECLARATION is None:
    raise ValueError("missing native Latin atlas character declaration")
CHARACTERS = DECLARATION[1]

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--font", type=Path, default=Path("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"))
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    coverage = bytearray()
    for size in (8, 12, 16, 24, 32):
        width, height = (size * 3 + 4) // 5, size + (size + 3) // 4
        command = ["convert", "-limit", "thread", "1", "-size", f"{width*len(CHARACTERS)}x{height}",
                   "xc:black", "-font", str(args.font), "-pointsize", str(size), "-fill", "white"]
        for i, character in enumerate(CHARACTERS):
            command += ["-annotate", f"+{i*width}+{size}", character]
        image = subprocess.check_output(command + ["-depth", "8", "gray:-"])
        assert len(image) == width * len(CHARACTERS) * height
        for index in range(len(CHARACTERS)):
            for y in range(height):
                coverage.extend(byte >> 4 for byte in
                                image[y*width*len(CHARACTERS)+index*width: y*width*len(CHARACTERS)+(index+1)*width])
    assert len(coverage) % 2 == 0
    args.out.write_bytes(bytes((a << 4) | b for a, b in zip(coverage[::2], coverage[1::2])))

if __name__ == "__main__":
    main()
