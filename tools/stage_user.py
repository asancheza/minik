#!/usr/bin/env python3
"""Stage stripped embedded ELFs without modifying the original debug artifacts."""
import argparse
from pathlib import Path
import struct
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def load_image(image):
    if len(image) < 64 or image[:7] != b"\x7fELF\x02\x01\x01":
        raise ValueError("expected little-endian ELF64")
    kind, machine, version, entry, offset = struct.unpack_from("<HHIQQ", image, 16)
    if (kind, machine, version) != (2, 62, 1):
        raise ValueError("expected static x86_64 ET_EXEC")
    size, count = struct.unpack_from("<HH", image, 54)
    if size != 56 or not 1 <= count <= 16 or offset + size * count > len(image):
        raise ValueError("invalid program header table")
    segments = []
    for index in range(count):
        kind, flags, start, address, physical, filesz, memsz, align = struct.unpack_from(
            "<IIQQQQQQ", image, offset + index * size)
        if kind in (2, 3):
            raise ValueError("dynamic/interpreted ELF is not supported")
        if kind != 1:
            continue
        if filesz > memsz or start + filesz > len(image):
            raise ValueError("invalid loadable segment")
        if align > 1 and (align & (align - 1) or start % align != address % align):
            raise ValueError("invalid loadable segment alignment")
        segments.append((address, physical, filesz, memsz, flags, align,
                         image[start:start + filesz]))
    if not segments or not any(flags & 1 and address <= entry < address + memsz
                               for address, _, _, memsz, flags, _, _ in segments):
        raise ValueError("entry is not in an executable segment")
    return entry, segments


def verify(original, staged):
    if load_image(original) != load_image(staged):
        raise ValueError("stripping changed entry, PT_LOAD layout/permissions or loadable bytes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--objcopy", default="x86_64-linux-gnu-objcopy")
    args = parser.parse_args()
    if args.source.resolve() == args.output.resolve():
        parser.error("output must be separate from original debug artifacts")
    args.output.mkdir(parents=True, exist_ok=True)
    names = sorted(path.stem for path in (ROOT / "user/src/bin").glob("*.rs")) + ["python", "pkg"]
    before = after = 0
    for name in names:
        source = args.source / name
        original = source.read_bytes()
        with tempfile.NamedTemporaryFile(dir=args.output, prefix=name + ".", delete=False) as file:
            temporary = Path(file.name)
        try:
            subprocess.run([args.objcopy, "--strip-all", str(source), str(temporary)], check=True)
            staged = temporary.read_bytes()
            verify(original, staged)
            if source.read_bytes() != original:
                raise ValueError(f"original debug artifact changed while staging: {source}")
            temporary.replace(args.output / name)
        finally:
            temporary.unlink(missing_ok=True)
        before += len(original)
        after += len(staged)
    print(f"Embedded ELFs: {len(names)} verified static images, {before} -> {after} bytes; "
          f"original debug artifacts retained in {args.source}")


if __name__ == "__main__":
    main()
