#!/usr/bin/env python3
"""Cache correctness on private real disks, including late-DMA quarantine."""
import argparse
import importlib.util
from pathlib import Path
import re
import runpy
import shutil
import tempfile
import time

from smoke import Minik, ROOT, contains

spec = importlib.util.spec_from_file_location("disk_progress", ROOT / "tools/io-disk-progress.py")
progress = importlib.util.module_from_spec(spec)
spec.loader.exec_module(progress)
seed = runpy.run_path(str(ROOT / "tools/filesystem-crash.py"))["seed"]


def entries(guest):
    output = guest.command("probe bench-info")
    match = re.search(r"BENCH_CACHE 1 65536 (\d+) (\d+)", output)
    assert match, output
    assert int(match[1]) == 65888, output
    return int(match[2])


def device_reads(guest):
    output = guest.command("probe bench-info")
    match = re.search(r"BENCH_DEVICE (\d+) (\d+) (\d+)", output)
    assert match, output
    return int(match[1])


def irq_info(guest):
    output = guest.command("probe irq")
    fields = {name: int(value) for name, value in re.findall(r"([\w-]+)=(\d+)", output)}
    assert set(fields) == {"network-line", "disk-line", "network", "disk", "spurious",
                           "halt-wakes", "early-polls", "network-status", "disk-status"}, output
    return fields


def resize_check(root, base, cpus, diagnostics_first, iso):
    disk = root / f"resize-{diagnostics_first}.img"
    shutil.copyfile(base, disk)
    guest = Minik(network=False, cpus=cpus, disk=disk, qmp=root / "resize.sock", iso=iso)
    monitor = None
    try:
        contains(guest.until("minik> "), "/data mounted (v4")
        monitor = progress.Monitor(root / "resize.sock")
        for _ in range(2):
            contains(guest.command("cat /data/old"), "O" * 1300)
        assert entries(guest) > 0
        reads = device_reads(guest)
        before = irq_info(guest)
        monitor.command("block_resize", {"device": "data", "size": disk.stat().st_size + 512})
        deadline = time.monotonic() + 1
        while True:
            after = irq_info(guest)
            if after["disk-status"] & 2 and after["disk"] > before["disk"]:
                break
            assert time.monotonic() < deadline, "no actual virtio config-change ISR"
        if diagnostics_first:
            guest.command("disk")
            assert device_reads(guest) == reads, "storage snapshot submitted device reads"
        output = guest.command("cat /data/old")
        contains(output, "storage I/O failed")
        assert "O" * 1300 not in output, "failed device returned stale cache bytes"
        assert entries(guest) == 0 and device_reads(guest) == reads
        guest.halt()
        print(f"PASS cache/IRQ: cpus={cpus}, real resize bit2, diagnostics-first={diagnostics_first}, no new reads/stale success")
    finally:
        if monitor:
            monitor.close()
        guest.close()
        (ROOT / f"build/cache-resize-{cpus}-{diagnostics_first}.log").write_bytes(guest.transcript)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1, 2, 4])
    parser.add_argument("--irq", action="store_true", help="Require integrated IRQ driver/probe; prove warm-cache config failure")
    parser.add_argument("--iso", type=Path, default=ROOT / "build/minik.iso")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="cache-", dir=ROOT / "build") as temporary:
        root = Path(temporary)
        base, _ = seed(root)
        formats = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
        empty = root / "empty-v3.img"
        formats["upgrade"](root / "v1.img", empty, version=3)
        for cpus in args.cpus:
            disk = root / "check.img"
            shutil.copyfile(base, disk)
            guest = Minik(network=False, disk=disk, cpus=cpus, iso=args.iso)
            try:
                contains(guest.until("minik> "), "/data mounted (v4")
                contains(guest.command("probe bench-check"), "bounded cache hits/misses")
                contains(guest.command("probe fs-ram"), "filesystem rename/unlink/cwd/leases/resources OK")
                assert guest.command("write /data/cache-ro warm") == "minik> "
                contains(guest.command("cat /data/cache-ro"), "warm")
                guest.halt()
            finally:
                guest.close()
                (ROOT / f"build/cache-{cpus}.log").write_bytes(guest.transcript)
            unchanged = disk.read_bytes()
            guest = Minik(network=False, disk=disk, cpus=cpus, disk_options=",readonly=on", iso=args.iso)
            try:
                contains(guest.until("minik> "), "/data mounted (v4")
                for _ in range(2):
                    contains(guest.command("cat /data/cache-ro"), "warm")
                contains(guest.command("write /data/cache-ro forbidden"), "read-only")
                contains(guest.command("cat /data/cache-ro"), "warm")
                guest.halt()
            finally:
                guest.close()
            assert disk.read_bytes() == unchanged, "read-only disk modified"
            print(f"PASS cache CPUs={cpus}: native exactness, namespace, read-only reboot")
            progress.run(cpus, initialized_image=empty, iso=args.iso)
        disk = root / "error.img"
        shutil.copyfile(base, disk)
        config = root / "error.conf"
        config.write_text('[inject-error]\nevent = "pwritev"\niotype = "write"\nerrno = "5"\n')
        guest = Minik(network=False, cpus=args.cpus[-1],
                      disk=f"blkdebug:{config}:{disk}", disk_options=",werror=report", iso=args.iso)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            contains(guest.command("cat /data/old"), "O" * 1300)
            assert entries(guest) > 0
            contains(guest.command("write /data/old forbidden"), "storage I/O failed")
            assert entries(guest) == 0
            contains(guest.command("cat /data/old"), "storage I/O failed")
            guest.halt()
            print("PASS cache: real backend write error clears warm entries")
        finally:
            guest.close()
            (ROOT / "build/cache-error.log").write_bytes(guest.transcript)
        disk = root / "failed.img"
        shutil.copyfile(base, disk)
        guest = Minik(network=False, cpus=args.cpus[-1], disk=f"blkdebug::{disk}", qmp=root / "qmp.sock", iso=args.iso)
        monitor = None
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            monitor = progress.Monitor(root / "qmp.sock")
            contains(guest.command("cat /data/old"), "O" * 1300)
            assert entries(guest) > 0
            monitor.hmp('qemu-io data "break pwritev cache-timeout"')
            guest.process.stdin.write(b"write /data/old changed\r")
            guest.process.stdin.flush()
            guest.until("blkdebug: Suspended request 'cache-timeout'", timeout=1)
            monitor.hmp('qemu-io data "wait_break cache-timeout"')
            contains(guest.until("minik> ", timeout=8), "timed out")
            assert entries(guest) == 0, "failed device retained warm entries"
            contains(guest.command("cat /data/old"), "timed out")
            monitor.hmp('qemu-io data "resume cache-timeout"')
            contains(guest.command("cat /data/old"), "timed out")
            assert entries(guest) == 0, "late DMA revived cache"
            guest.halt()
            print("PASS cache: warm reads invalidated on real timeout; late DMA cannot return stale success")
        finally:
            if monitor:
                monitor.close()
            guest.close()
            (ROOT / "build/cache-timeout.log").write_bytes(guest.transcript)
        if args.irq:
            for cpus in args.cpus:
                for diagnostics_first in (False, True):
                    resize_check(root, base, cpus, diagnostics_first, args.iso)


if __name__ == "__main__":
    main()
