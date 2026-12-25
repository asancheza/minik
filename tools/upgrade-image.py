#!/usr/bin/env python3
"""Validate/copy clean MinikFS images to a NEW v2/v3/v4/v5 image; retain the stopped source."""
import argparse
import os
from pathlib import Path
import struct

NODES = 32
DATA = 2560
CAPACITY = 4096
BYTES = 261 * 512
LARGE_CAPACITY = 2 * 1024 * 1024
METADATA = DATA + NODES * 16
LARGE_BYTES = METADATA + NODES * LARGE_CAPACITY
RECOVERY_BYTES = LARGE_BYTES + 512 + METADATA + LARGE_CAPACITY


def checksum(data):
    value = 0xcbf29ce484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001b3) & ((1 << 64) - 1)
    return value


def validate_image(image):
    """Same strict structural contract as the guest; no repairing or guessing."""
    if len(image) < 512 or image[:8] != b"MINIKFS\0":
        raise ValueError("not a complete MinikFS image")
    version = struct.unpack_from("<I", image, 8)[0]
    capacity = LARGE_CAPACITY if version >= 3 else CAPACITY
    size = RECOVERY_BYTES if version == 4 else LARGE_BYTES if version == 3 else BYTES
    if (version not in (1, 2, 3, 4) or len(image) < size
            or struct.unpack_from("<5I", image, 12) != (512, size // 512, 32, capacity, 1)):
        raise ValueError("requires a complete, clean, supported image")
    generation, stored = struct.unpack_from("<QQ", image, 32)
    if not 0 < generation < (1 << 64) - 1 or any(image[48:512]):
        raise ValueError("invalid generation or reserved header")
    if version == 4 and any(image[LARGE_BYTES:LARGE_BYTES + 512]):
        raise ValueError("pending recovery: boot/recover a private copy before conversion")
    if stored != checksum(image[512:METADATA if version >= 3 else BYTES]):
        raise ValueError("payload checksum mismatch")
    nodes = []
    unused = False
    for index in range(NODES):
        record = image[512 + index * 64:512 + (index + 1) * 64]
        start = (METADATA if version >= 3 else DATA) + index * capacity
        data = image[start:start + capacity]
        kind, length, parent, size = struct.unpack_from("<BBHI", record)
        if kind == 0:
            unused = True
            if (index == 0 or any(record) or (version < 3 and any(data))
                    or (version >= 2 and any(image[DATA + index * 16:DATA + (index + 1) * 16]))):
                raise ValueError("invalid unused node")
            nodes.append(None)
            continue
        if ((unused and version != 4) or kind not in (1, 2) or length >= 48 or size > capacity
                or any(record[8 + length:56 if version >= 3 else 64])
                or (version < 3 and any(data[NODES * 16 if index == 0 and version == 2 else size:]))
                or (kind == 2 and size != 0)):
            raise ValueError("invalid node record or extent")
        if version >= 3 and struct.unpack_from("<Q", record, 56)[0] != (
                checksum(data[:size]) if kind == 1 else 0):
            raise ValueError("file checksum mismatch")
        if version >= 2:
            uid, gid, mode, reserved = struct.unpack_from("<4I", image, DATA + index * 16)
            if mode & ~0o777 or reserved:
                raise ValueError("invalid attributes")
        name = bytes(record[8:8 + length])
        name.decode("utf-8", errors="strict")
        if index == 0:
            if kind != 2 or length != 0 or parent != 0:
                raise ValueError("invalid root")
            path = b"/data"
        else:
            if (not name or name in (b".", b"..") or b"/" in name or b"\0" in name
                    or parent >= NODES or (version != 4 and parent >= index)
                    or image[512 + parent * 64] != 2):
                raise ValueError("invalid name or parent")
            if any(n is not None and n[1] == parent and n[2] == name for n in nodes[1:]):
                raise ValueError("duplicate sibling")
            path = (nodes[parent][3] + b"/" + name) if version != 4 else b""
            if len(path) > 128:
                raise ValueError("path too long")
        nodes.append((kind, parent, name, path))
    if version == 4:
        for index, node in enumerate(nodes):
            if node is None:
                continue
            components = []
            current = index
            seen = set()
            while current:
                if current in seen or nodes[current] is None:
                    raise ValueError("cyclic or absent ancestor")
                seen.add(current)
                components.append(nodes[current][2])
                current = nodes[current][1]
            path = b"/data" + b"".join(b"/" + n for n in reversed(components))
            if len(path) > 128:
                raise ValueError("path too long")
            nodes[index] = (*node[:3], path)
    return nodes


def validate_v1(image):
    if len(image) < 512 or struct.unpack_from("<I", image, 8)[0] != 1:
        raise ValueError("requires a v1 image")
    return validate_image(image)


def upgrade(source, output, version=3, additions=(), size=64 * 1024 * 1024, nodes=128):
    if version == 5:
        from minikfs5 import convert
        return convert(source, output, globals(), additions, size, nodes)
    source, output = Path(source), Path(output)
    if source.is_symlink() or not source.is_file():
        raise ValueError("source must be a regular image file, not a symlink or device")
    original = source.read_bytes()
    nodes = validate_image(original)
    old_version = struct.unpack_from("<I", original, 8)[0]
    if version not in (2, 3, 4):
        raise ValueError("unsupported output format")
    if old_version == 4 and version != 4:
        raise ValueError("v4 downgrade is not supported")
    if version == 2 and old_version != 1:
        raise ValueError("v2 conversion only supports v1 sources")
    capacity = LARGE_CAPACITY if version >= 3 else CAPACITY
    data_start = METADATA if version >= 3 else DATA
    converted = bytearray(RECOVERY_BYTES if version == 4 else LARGE_BYTES if version == 3 else BYTES)
    converted[:DATA] = original[:DATA]
    struct.pack_into("<6I", converted, 8, version, 512, len(converted) // 512, NODES, capacity, 1)
    generation = struct.unpack_from("<Q", original, 32)[0] + 1
    if generation >= (1 << 64) - 1:
        raise ValueError("generation exhausted")
    struct.pack_into("<Q", converted, 32, generation)
    for index, node in enumerate(nodes):
        if node is not None:
            if old_version >= 2:
                converted[DATA + index * 16:DATA + (index + 1) * 16] = original[
                    DATA + index * 16:DATA + (index + 1) * 16]
            else:
                struct.pack_into("<4I", converted, DATA + index * 16,
                                 0, 0, 0o755 if node[0] == 2 else 0o644, 0)
            if node[0] == 1:
                length = struct.unpack_from("<I", original, 512 + index * 64 + 4)[0]
                start = (METADATA if old_version >= 3 else DATA) + index * (
                    LARGE_CAPACITY if old_version >= 3 else CAPACITY)
                contents = original[start:start + length]
                target = data_start + index * capacity
                converted[target:target + length] = contents
                if version >= 3:
                    struct.pack_into("<Q", converted, 512 + index * 64 + 56, checksum(contents))
    for specification in additions:
        if version < 3:
            raise ValueError("file installation requires v3/v4")
        path, host = specification.split("=", 1)
        encoded = path.encode()
        if not path.startswith("/data/") or len(encoded) > 128:
            raise ValueError("installation path must be under /data and at most 128 bytes")
        parent = 0
        parts = path[len("/data/"):].split("/")
        for ordinal, part in enumerate(parts):
            name = part.encode()
            if not name or len(name) >= 48 or name in (b".", b"..") or b"\0" in name:
                raise ValueError("invalid path component")
            final = ordinal == len(parts) - 1
            existing = next((i for i, n in enumerate(nodes) if n and n[1] == parent
                             and n[2] == name and i != 0), None)
            if existing is not None:
                if final or nodes[existing][0] != 2:
                    raise ValueError(f"refusing to overwrite {path}")
                parent = existing
                continue
            try:
                index = nodes.index(None)
            except ValueError as error:
                raise ValueError("filesystem node table full") from error
            contents = b""
            if final:
                host_path = Path(host)
                if host_path.is_symlink() or not host_path.is_file():
                    raise ValueError("installed input must be a regular file, not a symlink or device")
                if host_path.stat().st_size > capacity:
                    raise ValueError("file exceeds 2MiB persistent capacity")
                contents = host_path.read_bytes()
                if len(contents) > capacity:
                    raise ValueError("file grew beyond persistent capacity while reading")
            kind = 1 if final else 2
            nodes[index] = (kind, parent, name, b"")
            offset = 512 + index * 64
            struct.pack_into("<BBHI", converted, offset, kind, len(name), parent, len(contents))
            converted[offset + 8:offset + 8 + len(name)] = name
            struct.pack_into("<4I", converted, DATA + index * 16, 0, 0, 0o755, 0)
            if final:
                target = data_start + index * capacity
                converted[target:target + len(contents)] = contents
                struct.pack_into("<Q", converted, offset + 56, checksum(contents))
            parent = index
    struct.pack_into("<Q", converted, 40, checksum(converted[512:METADATA if version >= 3 else BYTES]))
    validate_image(converted)
    with output.open("xb") as image:
        image.write(converted)
        image.flush()
        os.fsync(image.fileno())
    return bytes(converted)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="stopped guest's image; retained unchanged")
    parser.add_argument("output", type=Path, help="new output path; must not exist")
    parser.add_argument("--add", action="append", default=[], metavar="/data/PATH=HOST_FILE",
                        help="install a new root-owned mode-755 file; may repeat, never overwrite")
    parser.add_argument("--format", type=int, choices=(2, 3, 4, 5), default=3)
    parser.add_argument("--size-mib", type=int, default=64, help="v5 output capacity in MiB")
    parser.add_argument("--nodes", type=int, default=128, help="v5 output inode quota")
    parser.add_argument("--source-stopped", action="store_true", help="affirm that the source guest is stopped (required for v5)")
    args = parser.parse_args()
    try:
        if args.format == 5 and not args.source_stopped:
            parser.error("v5 conversion requires --source-stopped; never convert a live disk")
        if args.format != 5 and (args.size_mib != 64 or args.nodes != 128):
            parser.error("size/quota options require --format 5")
        upgrade(args.source, args.output, args.format, args.add, args.size_mib * 1024 * 1024, args.nodes)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Upgrade failed: {error}\n")
    print(f"Created {args.output}; original backup remains unchanged at {args.source}. "
          "Existing owners/modes retained (v1 gets root:root, 755/644). "
          "New installed files are root:root 755. Boot/verify the copy before use.")


if __name__ == "__main__":
    main()
