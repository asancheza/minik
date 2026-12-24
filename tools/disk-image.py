#!/usr/bin/env python3
"""Exclusively create a MinikFS provisioning image, never format an existing file."""
import argparse
from pathlib import Path

SECTORS = 261


def provision(path):
    with Path(path).open("xb") as image:
        image.write(b"MINIKNEW")
        image.truncate(SECTORS * 512)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--if-missing", action="store_true")
    args = parser.parse_args()
    # lexists also rejects dangling symlinks. Do not follow an existing path.
    import os
    if args.if_missing and os.path.lexists(args.image):
        if not args.image.is_file() or args.image.is_symlink():
            parser.error("existing disk must be a regular file, not a symlink")
        print(f"Preserving existing disk image: {args.image}")
        return
    provision(args.image)
    print(f"Created new MinikFS provisioning image: {args.image}")


if __name__ == "__main__":
    main()
