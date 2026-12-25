#!/usr/bin/env python3
"""Reject non-native editor ELF files and report actual PT_LOAD budgets."""
from pathlib import Path
import struct
import sys

for argument in sys.argv[1:]:
    path = Path(argument)
    data = path.read_bytes()
    if data[:7] != b"\x7fELF\x02\x01\x01":
        raise SystemExit(f"{path}: requires ELF64 little-endian")
    kind, machine = struct.unpack_from("<HH", data, 16)
    if kind != 2 or machine != 62:
        raise SystemExit(f"{path}: requires static x86_64 ET_EXEC")
    offset = struct.unpack_from("<Q", data, 32)[0]
    width, count = struct.unpack_from("<HH", data, 54)
    loaded = pages = 0
    for index in range(count):
        ptype, flags, _, address, _, filesz, memsz, _ = struct.unpack_from(
            "<IIQQQQQQ", data, offset + index * width
        )
        if ptype in (2, 3):
            raise SystemExit(f"{path}: dynamic loader/interpreter forbidden")
        if ptype == 1:
            if flags & 3 == 3 or filesz > memsz or address < 0x400000:
                raise SystemExit(f"{path}: unsafe load segment")
            loaded += memsz
            pages += ((address % 4096) + memsz + 4095) // 4096
    if pages + 384 + 24 > 512:
        raise SystemExit(f"{path}: ELF + allocator + stack exceed owned-frame budget")
    print(f"{path.name}: ELF={len(data)} PT_LOAD={loaded} load_pages={pages} "
          f"heap_cap=1572864 stack_reserve_pages=24 total_owned_cap={pages + 408}/512")
