#!/usr/bin/env python3
"""Real 128MiB QEMU namespace, cwd, open-description and v4 reboot checks."""
import runpy
import sys
import tempfile
import struct
from pathlib import Path

sys.dont_write_bytecode = True
from smoke import Minik, ROOT, contains

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
validate = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["validate_image"]
checksum = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["checksum"]


def exercise(disk=None):
    guest = Minik(network=False, disk=disk)
    try:
        startup = guest.until("minik> ")
        if disk:
            contains(startup, "/data mounted (v4")
        contains(guest.command("probe fs-ram"), "filesystem rename/unlink/cwd/leases/resources OK")
        contains(guest.command("probe fs-permissions"), "filesystem ancestor DAC OK")
        if disk:
            contains(guest.command("probe fs-disk"), "filesystem rename/unlink/cwd/leases/resources OK")
            contains(guest.command("disk"), "nodes=1/32")
            assert guest.command("write /data/ack acknowledged") == "minik> "
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        guest.close()


def main():
    exercise()
    with tempfile.TemporaryDirectory(prefix="filesystem-", dir=ROOT / "build") as directory:
        disk = Path(directory) / "private.img"
        provision(disk, version=4)
        exercise(disk)
        validate(disk.read_bytes())
        guest = Minik(network=False, disk=disk)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            contains(guest.command("cat /data/ack"), "acknowledged")
            contains(guest.command("disk"), "nodes=2/32")
            guest.halt()
        finally:
            guest.close()
        original = disk.read_bytes()
        for label, bad_name, bad_parent in (("future-parent", 1, 65535), ("future-name", 255, 0)):
            damaged = bytearray(original)
            struct.pack_into("<H", damaged, 512 + 64 + 2, 2)
            struct.pack_into("<BBHI", damaged, 512 + 2 * 64, 2, bad_name, bad_parent, 0)
            damaged[512 + 2 * 64 + 8] = ord("a")
            struct.pack_into("<4I", damaged, 2560 + 2 * 16, 0, 0, 0o755, 0)
            struct.pack_into("<Q", damaged, 40, checksum(damaged[512:3072]))
            rejected = Path(directory) / f"{label}.img"
            rejected.write_bytes(damaged)
            guest = Minik(network=False, disk=rejected)
            try:
                startup = guest.until("minik> ")
                contains(startup, "/data unavailable")
                assert "PANIC" not in startup, startup
                guest.halt()
            finally:
                guest.close()
            assert rejected.read_bytes() == damaged, "invalid future ancestor was modified"
    print("Filesystem: real RAMFS/v4 unlink, atomic replacement, open leases, cwd, DAC, reuse, resources and reboot OK")


if __name__ == "__main__":
    main()
