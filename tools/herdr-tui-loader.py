#!/usr/bin/env python3
"""Record genuine original-TUI loader rejection under the frozen native profile."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import struct
import subprocess

from smoke import Minik, ROOT, contains, free_pages


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--elf", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--unstripped", type=Path, help="verify matching original main's local stack reservation")
    args = parser.parse_args()
    elf = args.elf.resolve()
    output = args.out.resolve()
    if not elf.is_relative_to(ROOT / "build") or not output.is_relative_to(ROOT / "build"):
        raise ValueError("artifacts must stay in the private build directory")
    data = elf.read_bytes()
    if data[:7] != b"\x7fELF\x02\x01\x01" or struct.unpack_from("<H", data, 18)[0] != 62:
        raise ValueError("expected the actual native ELF64 executable")
    entry, offset = struct.unpack_from("<QQ", data, 24)
    width, count = struct.unpack_from("<HH", data, 54)
    if width != 56:
        raise ValueError("unexpected ELF program-header size")
    loads = []
    pages = set()
    for index in range(count):
        kind, flags, file_offset, address, _, size, memory, _ = struct.unpack_from("<IIQQQQQQ", data, offset + index * width)
        if kind != 1:
            continue
        if size > memory or file_offset + size > len(data):
            raise ValueError("invalid native load segment")
        loads.append({"address": address, "file_bytes": size, "memory_bytes": memory, "flags": flags})
        pages.update(range(address // 4096, (address + memory + 4095) // 4096))
    if not loads or not any(load["flags"] & 1 and load["address"] <= entry < load["address"] + load["memory_bytes"] for load in loads):
        raise ValueError("missing genuine executable entry/load segments")
    if len(data) <= 4 * 1024 * 1024:
        raise ValueError("this rejection proof requires an ELF above the frozen 4MiB cap")
    stack = None
    stack_assembly = None
    if args.unstripped is not None:
        unstripped = args.unstripped.resolve()
        if not unstripped.is_relative_to(ROOT / "build"):
            raise ValueError("unstripped artifact must stay in the private build directory")
        original = unstripped.read_bytes()
        if original[:7] != data[:7] or struct.unpack_from("<Q", original, 24)[0] != entry:
            raise ValueError("unstripped executable does not match the stripped entry")
        original_offset = struct.unpack_from("<Q", original, 32)[0]
        original_width, original_count = struct.unpack_from("<HH", original, 54)
        if original_width != width or original_count != count:
            raise ValueError("unstripped program headers differ")
        for index in range(count):
            header = struct.unpack_from("<IIQQQQQQ", data, offset + index * width)
            previous = struct.unpack_from("<IIQQQQQQ", original, original_offset + index * width)
            if header[0] != 1:
                continue
            if header != previous:
                raise ValueError("unstripped load segments differ")
            start, size = header[2], header[5]
            if data[start:start + size] != original[start:start + size]:
                raise ValueError("unstripped executable contains different loaded code/data")
        names = subprocess.run(["x86_64-linux-gnu-nm", "--defined-only", str(unstripped)],
                               check=True, capture_output=True, text=True).stdout
        main_names = [line.split()[-1] for line in names.splitlines()
                      if line.split() and line.split()[-1].endswith("_5herdr4main")]
        if len(main_names) != 1:
            raise ValueError("expected one original Herdr main symbol")
        disassembly = subprocess.run(["x86_64-linux-gnu-objdump", "-d",
                                     f"--disassemble={main_names[0]}", str(unstripped)],
                                    check=True, capture_output=True, text=True).stdout
        reservation = max((int(value, 16) for value in
                           re.findall(r"sub\s+\$0x([0-9a-f]+),%rsp", disassembly)), default=0)
        if reservation > 8192:
            raise ValueError(f"original main retains {reservation} bytes across long-lived dispatch")
        original_hash = hashlib.sha256(original).hexdigest()
        if digest(unstripped) != original_hash:
            raise ValueError("unstripped executable changed during disassembly")
        stack_assembly = disassembly
        stack = {"main_local_stack_reservation": reservation,
                 "unstripped_sha256": original_hash,
                 "scope": "static local reservation, not full runtime stack depth"}
    output.mkdir(exist_ok=False)
    if stack_assembly is not None:
        (output / "main.asm").write_text(stack_assembly)
    frozen = output / "herdr-tui"
    shutil.copyfile(elf, frozen)
    iso = ROOT / "build/herdr-self-runtime-source/build/large-runtime.iso"
    source = ROOT / "build/herdr-core-large-source-v4.img"
    source_hash = digest(source)
    seed = output / "seed.img"
    runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"](
        source, seed, 5, [f"/data/herdr-tui={frozen}"])
    results = []
    for cpus in (2, 4):
        disk = output / f"private-{cpus}.img"
        shutil.copyfile(seed, disk)
        guest = Minik(iso=iso, disk=disk, cpus=cpus, network=False)
        try:
            guest.until("minik> ", timeout=120)
            baseline = free_pages(guest.command("mem"))
            reply = guest.command("control profile large /data/herdr-tui --version", timeout=120)
            contains(reply, "control: profile spawn")
            contains(reply, "sh: exit status")
            assert "profile: wait kind=0 status=0 detail=0" not in reply
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
            results.append({"cpus": cpus, "guest_mib": 128, "reply": reply,
                            "free_pages_before_after": baseline})
        finally:
            (output / f"serial-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
    assert digest(source) == source_hash
    result = {"result": "BLOCKED", "reason": "original TUI rejected before entry under frozen 4MiB/2048-page profile",
              "elf_bytes": len(data), "elf_sha256": digest(frozen), "entry": entry,
              "pt_load": loads, "image_pages": len(pages), "iso_sha256": digest(iso),
              "source_sha256": source_hash, "results": results,
              "scope": "actual loader rejection, not successful TUI execution"}
    if stack is not None:
        result["static_stack"] = stack
    (output / "manifest.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
