#!/usr/bin/env python3
"""Offline MinikWM asset conversion. Requires Pillow only on the conversion host."""
import argparse
from pathlib import Path
import struct


def wallpaper(source, target):
    from PIL import Image, ImageOps
    image = ImageOps.fit(Image.open(source).convert("RGB"), (320, 200),
                         method=Image.Resampling.LANCZOS, centering=(0.5, 1.0))
    data = bytearray(b"MWP1" + struct.pack("<HH", *image.size))
    for r, g, b in image.get_flattened_data():
        data.extend(struct.pack("<H", (r >> 3) << 11 | (g >> 2) << 5 | b >> 3))
    target.write_bytes(data)


def packed(data):
    levels = [(v + 8) // 17 for v in data]
    return bytes((levels[i] << 4) | levels[i+1] for i in range(0,len(levels),2))


def font(source, target):
    from PIL import Image, ImageDraw, ImageFont
    data = bytearray()
    for size in (8, 12, 16, 24, 32):
        width, height = (size * 3 + 4) // 5, size + (size + 3) // 4
        face = ImageFont.truetype(str(source), size)
        for code in range(32, 127):
            image = Image.new("L", (width, height))
            ImageDraw.Draw(image).text((0, 0), chr(code), font=face, fill=255)
            data.extend(image.tobytes())
    target.write_bytes(packed(data))

def inter(source, target):
    from PIL import Image, ImageDraw, ImageFont
    face = ImageFont.truetype(str(source), 16)
    advances = bytes(round(face.getlength(chr(code))) for code in range(32, 127))
    data = bytearray()
    for code in range(32, 127):
        image = Image.new("L", (20, 20))
        ImageDraw.Draw(image).text((0, 0), chr(code), font=face, fill=255)
        data.extend(image.tobytes())
    target.write_bytes(advances + packed(data))

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=("font", "inter", "wallpaper"))
    parser.add_argument("source", type=Path)
    parser.add_argument("target", type=Path)
    args = parser.parse_args()
    globals()[args.kind](args.source, args.target)
