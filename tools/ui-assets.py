#!/usr/bin/env python3
"""Offline MinikWM asset conversion. Requires Pillow only on the conversion host."""
import argparse
import hashlib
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

def inter2(source, target):
    from PIL import Image, ImageDraw, ImageFont
    face = ImageFont.truetype(str(source), 32)
    data = bytearray()
    for code in range(32, 127):
        image = Image.new("L", (40, 40))
        ImageDraw.Draw(image).text((0, 0), chr(code), font=face, fill=255)
        data.extend(image.tobytes())
    target.write_bytes(packed(data))

def fontlarge(source, target):
    from PIL import Image, ImageDraw, ImageFont
    data = bytearray()
    for size in (48, 64):
        width, height = (size*3+4)//5, size+(size+3)//4
        face = ImageFont.truetype(str(source), size)
        for code in range(32,127):
            image = Image.new("L",(width,height))
            ImageDraw.Draw(image).text((0,0),chr(code),font=face,fill=255)
            data.extend(image.tobytes())
    target.write_bytes(packed(data))

def decoderdata(source, target):
    """Stage generated public Brotli decoder data, never a website font."""
    if source.stat().st_size != 122784:
        raise ValueError("Brotli dictionary must be exactly 122784 bytes")
    data = source.read_bytes()
    if hashlib.sha256(data).hexdigest() != "20e42eb1b511c21806d4d227d07e5dd06877d8ce7b3a817f378f313653f35c70":
        raise ValueError("Brotli dictionary SHA256 does not match the licensed decoder source")
    target.write_bytes(data)

def landscape(source, target):
    """Original mathematical dusk landscape, row-indexed RGB565 runs; no acquired art."""
    import math
    w, h = 2560, 1600
    rows = []
    for y in range(h):
        row = bytearray()
        previous, length = None, 0
        for x in range(w):
            u, v = x / w, y / h
            ridge = .65 + .06 * math.sin(u * 8) + .03 * math.sin(u * 21)
            if v > ridge:
                t = (v - ridge) / (1 - ridge)
                r, g, b = 18 + 13*t, 26 + 12*t, 48 + 15*t
            else:
                glow = math.exp(-((u-.72)**2/.11 + (v-.54)**2/.05))
                r, g, b = 19 + 70*v + 82*glow, 29 + 39*v + 22*glow, 68 + 39*v + 48*glow
            value = (int(r) >> 3) << 11 | (int(g) >> 2) << 5 | int(b) >> 3
            if value == previous:
                length += 1
            else:
                if length:
                    row.extend(struct.pack("<HH", length, previous))
                previous, length = value, 1
        row.extend(struct.pack("<HH", length, previous))
        rows.append(row)
    header = bytearray(b"MWP2" + struct.pack("<HH", w, h))
    offset = 8 + (h+1)*4
    for row in rows:
        header.extend(struct.pack("<I", offset))
        offset += len(row)
    header.extend(struct.pack("<I", offset))
    assert offset <= 1024*1024, "bounded optional resource must fit legacy artifact cap"
    target.write_bytes(header + b"".join(rows))

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=("font", "fontlarge", "inter", "inter2", "wallpaper", "landscape", "decoderdata"))
    parser.add_argument("source", type=Path)
    parser.add_argument("target", type=Path)
    args = parser.parse_args()
    globals()[args.kind](args.source, args.target)
