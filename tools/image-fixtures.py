#!/usr/bin/env python3
"""Generate our tiny RGBA fixture; macOS sips can encode its JPEG counterpart."""
import pathlib
import struct
import zlib

ROOT = pathlib.Path(__file__).resolve().parents[1]


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(
        ">I", zlib.crc32(kind + data)
    )


def main():
    folder = ROOT / "apps/image/fixtures"
    folder.mkdir(parents=True, exist_ok=True)
    rows = b"".join(
        b"\0" + bytes([220, 30, 40, 255]) * 16 for _ in range(16)
    )
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", 16, 16, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(rows))
    png += chunk(b"IEND", b"")
    (folder / "red.png").write_bytes(png)


if __name__ == "__main__":
    main()
