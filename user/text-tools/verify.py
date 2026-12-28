#!/usr/bin/env python3
"""Check native deliverables without executing Minik ABI binaries on Linux."""
from pathlib import Path
import re
import struct
import subprocess

for name in ("sed", "awk"):
    path = Path("build/text-tools/dist") / name
    image = path.read_bytes()
    assert image[:7] == b"\x7fELF\x02\x01\x01", path
    header = struct.unpack_from("<HHIQQQIHHHHHH", image, 16)
    kind, machine, _, entry, phoff = header[:5]
    phsize, phcount = header[8:10]
    assert (kind, machine, phsize) == (2, 62, 56), path
    assert len(image) <= 2 * 1024 * 1024, path
    pages = 0
    executable_entry = False
    for i in range(phcount):
        typ, flags, offset, address, _, filesz, memsz, align = struct.unpack_from(
            "<IIQQQQQQ", image, phoff + i * phsize)
        assert typ not in (2, 3), (path, "dynamic section or interpreter")
        if typ != 1:
            continue
        assert filesz <= memsz and offset + filesz <= len(image), path
        assert not (flags & 1 and flags & 2), (path, "writable executable segment")
        assert align == 4096 and offset % align == address % align, path
        pages += ((address % 4096) + memsz + 4095) // 4096
        executable_entry |= bool(flags & 1 and address <= entry < address + memsz)
    assert executable_entry and pages + 16 < 512, (path, pages)
    original = Path("build/text-tools/native") / name
    undefined = subprocess.check_output(
        ["x86_64-linux-gnu-nm", "-u", original], text=True)
    assert not undefined.strip(), (path, undefined)
    disassembly = subprocess.check_output(
        ["x86_64-linux-gnu-objdump", "-d", original], text=True)
    instructions = re.findall(r"^\s*[0-9a-f]+:\s+(?:[0-9a-f]{2}\s+)+([a-z0-9]+)",
                              disassembly, re.MULTILINE)
    assert not [op for op in instructions if op.startswith("v")
                and op not in ("verr", "verw")], (path, "AVX")
    print(f"{name}: static x86-64 ELF, {len(image)} bytes, "
          f"{pages} image pages, no unresolved symbols or AVX")
