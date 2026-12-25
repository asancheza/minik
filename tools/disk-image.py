#!/usr/bin/env python3
"""Exclusively create a MinikFS provisioning image, never format an existing file."""
import argparse
import os
from pathlib import Path

SECTORS = 131078
RECOVERY_SECTORS = SECTORS + 1 + 6 + 4096


def provision(path, version=3, size=64 * 1024 * 1024, nodes=128):
    if version == 5:
        from minikfs5 import provision as provision5
        return provision5(path, size, nodes)
    if version not in (2, 3, 4):
        raise ValueError("unsupported provisioning format")
    with Path(path).open("xb") as image:
        image.write(b"MINIKN04" if version == 4 else b"MINIKNEW")
        image.truncate((261 if version == 2 else RECOVERY_SECTORS if version == 4 else SECTORS) * 512)
        image.flush()
        os.fsync(image.fileno())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--if-missing", action="store_true")
    parser.add_argument("--format", type=int, choices=(2, 3, 4, 5), default=3)
    parser.add_argument("--size-mib", type=int, default=64, help="v5 only: disk capacity in MiB")
    parser.add_argument("--nodes", type=int, default=128, help="v5 only: deliberate inode quota (64..65536)")
    args = parser.parse_args()
    # lexists also rejects dangling symlinks. Do not follow an existing path.
    if args.if_missing and os.path.lexists(args.image):
        if not args.image.is_file() or args.image.is_symlink():
            parser.error("existing disk must be a regular file, not a symlink")
        print(f"Preserving existing disk image: {args.image}")
        return
    if args.format != 5 and (args.size_mib != 64 or args.nodes != 128):
        parser.error("size/quota options require --format 5")
    provision(args.image, args.format, args.size_mib * 1024 * 1024, args.nodes)
    print(f"Created new MinikFS provisioning image: {args.image}")


if __name__ == "__main__":
    main()
