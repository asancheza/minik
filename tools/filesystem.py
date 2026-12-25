#!/usr/bin/env python3
"""Real 128MiB QEMU namespace, cwd, open-description and v4 reboot checks."""
import runpy
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True
from smoke import Minik, ROOT, contains

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
validate = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["validate_image"]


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
    print("Filesystem: real RAMFS/v4 unlink, atomic replacement, open leases, cwd, DAC, reuse, resources and reboot OK")


if __name__ == "__main__":
    main()
