#!/usr/bin/env python3
"""Offline MinikFS v1 -> v2 copy. Never write the source or replace an output."""
import argparse
import os
from pathlib import Path
import struct

NODES = 32
DATA = 2560
CAPACITY = 4096
BYTES = 261 * 512


def checksum(data):
    value = 0xcbf29ce484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001b3) & ((1 << 64) - 1)
    return value


def validate_v1(image):
    """Same strict structural contract as the guest; no repairing or guessing."""
    if len(image) < BYTES or image[:8] != b"MINIKFS\0":
        raise ValueError("not a complete MinikFS image")
    if struct.unpack_from("<6I", image, 8) != (1, 512, 261, 32, 4096, 1):
        raise ValueError("requires a clean, supported v1 image")
    generation, stored = struct.unpack_from("<QQ", image, 32)
    if not 0 < generation < (1 << 64) - 1 or any(image[48:512]):
        raise ValueError("invalid generation or reserved header")
    if stored != checksum(image[512:BYTES]):
        raise ValueError("payload checksum mismatch")
    nodes = []
    unused = False
    for index in range(NODES):
        record = image[512 + index * 64:512 + (index + 1) * 64]
        data = image[DATA + index * CAPACITY:DATA + (index + 1) * CAPACITY]
        kind, length, parent, size = struct.unpack_from("<BBHI", record)
        if kind == 0:
            unused = True
            if index == 0 or any(record) or any(data):
                raise ValueError("invalid unused node")
            nodes.append(None)
            continue
        if (unused or kind not in (1, 2) or length >= 48 or size > CAPACITY
                or any(record[8 + length:]) or any(data[size:])
                or (kind == 2 and size != 0)):
            raise ValueError("invalid node record or extent")
        name = bytes(record[8:8 + length])
        name.decode("utf-8", errors="strict")
        if index == 0:
            if kind != 2 or length != 0 or parent != 0:
                raise ValueError("invalid root")
            path = b"/data"
        else:
            if (not name or name in (b".", b"..") or b"/" in name or b"\0" in name
                    or parent >= index or nodes[parent][0] != 2):
                raise ValueError("invalid name or parent")
            if any(n is not None and n[1] == parent and n[2] == name for n in nodes[1:]):
                raise ValueError("duplicate sibling")
            path = nodes[parent][3] + b"/" + name
            if len(path) > 128:
                raise ValueError("path too long")
        nodes.append((kind, parent, name, path))
    return nodes


def upgrade(source, output):
    source, output = Path(source), Path(output)
    original = source.read_bytes()
    nodes = validate_v1(original)
    converted = bytearray(original)
    struct.pack_into("<I", converted, 8, 2)
    struct.pack_into("<Q", converted, 32, struct.unpack_from("<Q", original, 32)[0] + 1)
    for index, node in enumerate(nodes):
        if node is not None:
            struct.pack_into("<4I", converted, DATA + index * 16,
                             0, 0, 0o755 if node[0] == 2 else 0o644, 0)
    struct.pack_into("<Q", converted, 40, checksum(converted[512:BYTES]))
    with output.open("xb") as image:
        image.write(converted)
        image.flush()
        os.fsync(image.fileno())
    return bytes(converted)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="stopped guest's v1 image; retained as backup")
    parser.add_argument("output", type=Path, help="new v2 path; must not exist")
    args = parser.parse_args()
    try:
        upgrade(args.source, args.output)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Upgrade failed: {error}\n")
    print(f"Created {args.output}; original backup remains unchanged at {args.source}. "
          "Owners are root:root; directories 755, files 644. Boot/verify the copy before use.")


if __name__ == "__main__":
    main()
