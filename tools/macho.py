#!/usr/bin/env python3
"""Run actual Darwin SYSCALL instructions and malformed Mach-O files in QEMU."""
from pathlib import Path
import os
import runpy
import struct
import tempfile

from smoke import ROOT, contains, free_pages
import storage
from darwin import prepare

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]


def persistent_checks(examples, root):
    iso = ROOT / os.environ.get("MINIK_TEST_ISO", "build/minik.iso")
    disk = root / "persistent.img"
    prepare(disk, iso, examples)
    with storage.boot(disk) as (guest, _):
        storage.okay(guest, "write /data/keep preserved-across-preparation")
        guest.halt()
    before = disk.read_bytes()
    prepare(disk, iso, examples)
    assert disk.read_bytes() == before, "repeat preparation modified the persistent disk"
    with storage.boot(disk) as (guest, _):
        contains(guest.command("cat /data/keep"), "preserved-across-preparation")
        storage.okay(guest, "write /data/hello different-existing-data")
        guest.halt()
    before = disk.read_bytes()
    try:
        prepare(disk, iso, examples)
    except ValueError as error:
        assert "/data/hello differs" in str(error), error
    else:
        raise AssertionError("preparer accepted incompatible existing data")
    assert disk.read_bytes() == before, "preparer overwrote incompatible existing data"
    for forbidden in (ROOT / "build/minik-data.img", root / "linked.img"):
        if forbidden.name == "linked.img":
            forbidden.symlink_to(disk)
        try:
            prepare(forbidden, iso, examples)
        except ValueError:
            pass
        else:
            raise AssertionError(f"preparer accepted protected disk {forbidden}")
    assert disk.read_bytes() == before, "preparer followed a disk symlink"


def main():
    storage.LOG = ROOT / "build/macho-test.log"
    storage.LOG.write_bytes(b"")
    examples = ROOT / "build/macho"
    hello = (examples / "hello").read_bytes()
    default = ROOT / "build/minik-data.img"
    original = default.read_bytes() if default.exists() else None
    with tempfile.TemporaryDirectory(prefix="macho-test-", dir=ROOT / "build") as directory:
        root = Path(directory)
        blank = root / "blank.img"
        provision(blank)
        with storage.boot(blank) as (guest, _):
            guest.halt()
        additions = [f"/data/{name}={examples / name}"
                     for name in ("hello", "probe", "seven", "repeat")]
        malformed = {
            "truncated": (64, None, None),
            "arm": (4, "<I", 0x0100000c),
            "fat": (0, "<I", 0xcafebabe),
            "pie": (24, "<I", 0x200001),
            "commands": (20, "<I", 0xffffffff),
            "count": (16, "<I", 17),
            "command-size": (36, "<I", 0),
            "command-overrun": (36, "<I", 0xfffffff8),
            "dylib": (32, "<I", 0x80000018),
            "wx": (32 + 60, "<I", 7),
            "max-protection": (32 + 56, "<I", 1),
            "file-overflow": (32 + 40, "<Q", (1 << 64) - 1),
            "file-size": (32 + 48, "<Q", 8193),
            "address": (32 + 24, "<Q", 0x100000000),
            "unaligned": (32 + 24, "<Q", 0x400001),
            "section-size": (32 + 64, "<I", 1),
            "main": (104, "<I", 0x80000028),
            "thread-flavor": (104 + 8, "<I", 1),
            "thread-count": (104 + 12, "<I", 41),
            "entry": (104 + 144, "<Q", 0x500000),
            "zero-fill-entry": (104 + 144, "<Q", 0x401fff),
        }
        for name, (offset, fmt, value) in malformed.items():
            content = bytearray(hello)
            if fmt is None:
                del content[offset:]
            else:
                struct.pack_into(fmt, content, offset, value)
            path = root / name
            path.write_bytes(content)
            additions.append(f"/data/{name}={path}")
        overlap = bytearray((examples / "probe").read_bytes())
        struct.pack_into("<Q", overlap, 104 + 24, 0x400000)
        (root / "overlap").write_bytes(overlap)
        additions.append(f"/data/overlap={root / 'overlap'}")
        disk = root / "programs.img"
        upgrade(blank, disk, additions=additions)
        with storage.boot(disk) as (guest, _):
            baseline = free_pages(guest.command("mem"))
            contains(guest.command("/data/hello"), "Mach-O: hello from Darwin syscalls on Minik\n")
            contains(guest.command("/data/probe"), "Mach-O: errors, carry and zero-fill OK\n")
            storage.okay(guest, "/data/hello > /data/output")
            contains(guest.command("cat /data/output"),
                     "Mach-O: hello from Darwin syscalls on Minik\n")
            storage.okay(guest, "write /tmp/macho-status /data/seven")
            contains(guest.command("source /tmp/macho-status"), "exit status 7")
            output = guest.command("/data/repeat | cat", timeout=60)
            assert output == "Mach-O: hello from Darwin syscalls on Minik\n" * 200 + "minik> ", output
            for name in (*malformed, "overlap"):
                contains(guest.command(f"/data/{name}"), "invalid argument")
            assert free_pages(guest.command("mem")) == baseline, "Mach-O execution/rejection leaked frames"
            contains(guest.command("/bin/echo native-ELF-still-works"),
                     "native-ELF-still-works\n")
            guest.halt()
        persistent_checks(examples, root)
        with storage.boot(disk) as (guest, _):
            contains(guest.command("/data/hello"), "Mach-O: hello from Darwin syscalls on Minik\n")
            contains(guest.command("cat /data/output"),
                     "Mach-O: hello from Darwin syscalls on Minik\n")
            guest.halt()
    assert (default.read_bytes() if default.exists() else None) == original, "default disk changed"
    print("Mach-O: Darwin write/exit, errors, redirection, reboot and rejection checks passed")


if __name__ == "__main__":
    main()
