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
        output = guest.command("probe fs-ram")
        contains(output, "atomic no-replace collision/move/restore/contenders OK")
        contains(output, "filesystem rename/unlink/cwd/leases/resources OK")
        contains(guest.command("probe fs-permissions"), "filesystem ancestor DAC OK")
        contains(guest.command("probe fs-no-replace-jail"), "no-replace jail bounds/retirement OK")
        if disk:
            output = guest.command("probe fs-disk")
            contains(output, "atomic no-replace collision/move/restore/contenders OK")
            contains(output, "filesystem rename/unlink/cwd/leases/resources OK")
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
        readonly = Path(directory) / "readonly.img"
        readonly.write_bytes(original)
        guest = Minik(network=False, disk=readonly, disk_options=",readonly=on")
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            contains(guest.command("probe fs-no-replace-unsupported readonly"),
                     "no-replace unsupported/readonly unchanged OK")
            guest.halt()
        finally:
            guest.close()
        assert readonly.read_bytes() == original, "readonly rejection modified disk"
        for version in (3, 5):
            unsupported = Path(directory) / f"unsupported-v{version}.img"
            provision(unsupported, version=version)
            guest = Minik(network=False, disk=unsupported)
            try:
                contains(guest.until("minik> "), f"/data mounted (v{version}")
                guest.command("write /data/old retained")
                before = unsupported.read_bytes()
                contains(guest.command("probe fs-no-replace-unsupported"),
                         "no-replace unsupported/readonly unchanged OK")
                assert unsupported.read_bytes() == before, "unsupported rejection modified disk"
                guest.halt()
            finally:
                guest.close()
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
    print("Filesystem: real RAMFS/v4 atomic no-replace contenders/identity/restore, normal replacement, leases, cwd, DAC/jail, readonly/unsupported rejection, exact resources and reboot OK")


if __name__ == "__main__":
    main()
