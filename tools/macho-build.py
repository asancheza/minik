#!/usr/bin/env python3
"""Build a freestanding Mach-O, with GNU assembly and no Apple dependencies."""
import argparse
from pathlib import Path
import struct
import subprocess

ROOT = Path(__file__).resolve().parent.parent
BASE = 0x400000
CODE = 4096


def executable(code, data=False):
    segment = struct.pack(
        "<II16sQQQQIIII", 0x19, 72, b"__TEXT", BASE, 8192, 0,
        CODE + len(code), 5, 5, 0, 0)
    registers = [0] * 21
    registers[16] = BASE + CODE
    thread = struct.pack("<IIII21Q", 5, 184, 4, 42, *registers)
    if data:
        segment += struct.pack("<II16sQQQQIIII", 0x19, 72, b"__DATA",
                               0x500000, 4096, 0, 0, 3, 3, 0, 0)
    commands = segment + thread
    header = struct.pack("<8I", 0xfeedfacf, 0x01000007, 3, 2,
                         3 if data else 2, len(commands), 1, 0)
    if not code or len(code) > 4096:
        raise ValueError("example text must occupy one nonempty page")
    return (header + commands).ljust(CODE, b"\0") + code


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "build/macho")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    for name, defines in (("hello", []), ("probe", ["-DMACHO_PROBE"]),
                          ("seven", ["-DMACHO_EXIT=7"]), ("repeat", ["-DMACHO_REPEAT"])):
        obj = args.output / f"{name}.o"
        raw = args.output / f"{name}.text"
        subprocess.run(["x86_64-linux-gnu-gcc", "-c", "-nostdlib", *defines,
                        str(ROOT / "user/examples/macho-hello.S"), "-o", str(obj)], check=True)
        subprocess.run(["x86_64-linux-gnu-objcopy", "-O", "binary", "--only-section=.text",
                        str(obj), str(raw)], check=True)
        (args.output / name).write_bytes(executable(raw.read_bytes(), data=name == "probe"))


if __name__ == "__main__":
    main()
