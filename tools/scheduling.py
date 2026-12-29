#!/usr/bin/env python3
"""Native sibling job progress/retirement and additive scheduling ABI regression."""
import argparse
import socket
from pathlib import Path
import runpy
import tempfile

from smoke import Minik, ROOT, free_pages


def run(cpus):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as first, \
            socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as second:
        first.bind(("127.0.0.1", 0))
        second.bind(("127.0.0.1", 0))
        ports = [first.getsockname()[1], second.getsockname()[1]]
    forwarding = ",".join(
        f"hostfwd=udp:127.0.0.1:{port}-10.0.2.15:{45000 + index}"
        for index, port in enumerate(ports)
    )
    guest = Minik(cpus=cpus, netdev=f"user,id=net0,{forwarding}")
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        output = guest.command("probe scheduling")
        assert "scheduler classes, latency and default inheritance OK" in output, output
        assert "scheduler permissions OK" in guest.command("probe scheduling-denied")
        assert "desktop wait masks, deadlines, copy validation and completion OK" in guest.command("probe scheduling-desktop")
        assert free_pages(guest.command("mem")) == baseline
        for mode, status in (("progress", None), ("exit", 37), ("fault", 134)) * 2:
            guest.process.stdin.write(f"probe scheduling-siblings 45000 {mode}\r".encode())
            guest.process.stdin.flush()
            guest.until("probe: sibling receives armed", timeout=2)
            if mode == "progress":
                with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as peer:
                    peer.sendto(b"B", ("127.0.0.1", ports[1]))
                    output = guest.until("probe: second sibling completed before first release", timeout=2)
                    assert "FAILED" not in output, output
                    peer.sendto(b"A", ("127.0.0.1", ports[0]))
                output = guest.until("minik> ", timeout=3)
                assert "sibling concurrency and exact joins OK" in output, output
            else:
                # Both started receives must drain through their original 5 s deadlines.
                output = guest.until("minik> ", timeout=7)
                assert "retiring; draining pending I/O" in output, output
                assert f"sh: exit status {status}" in output, output
                assert "retired sibling never returns" not in output, output
            assert "FAILED" not in output, output
            assert free_pages(guest.command("mem")) == baseline
        guest.halt()
    finally:
        (ROOT / f"build/scheduling-{cpus}.log").write_bytes(guest.transcript)
        guest.close()
    print(f"PASS: {cpus} CPUs, independent held sibling handles, drain-all exit/fault, exact resources")

def aliases(cpus):
    support = runpy.run_path(str(ROOT / "tools/io-disk-progress.py"))
    provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
    with tempfile.TemporaryDirectory(prefix="scheduling-alias-", dir=ROOT / "build") as directory:
        root = Path(directory)
        image = root / "data.img"
        provision(image, version=3)
        guest = Minik(cpus=cpus, network=False, disk=f"blkdebug::{image}", qmp=root / "qmp.sock")
        monitor = None
        try:
            guest.until("minik> ", timeout=90)
            monitor = support["Monitor"](root / "qmp.sock")
            guest.command("touch /data/io-pending")
            baseline = free_pages(guest.command("mem"))
            monitor.hmp('qemu-io data "break pwritev held-alias"')
            guest.process.stdin.write(b"probe scheduling-alias\r")
            guest.process.stdin.flush()
            guest.until("probe: alias disk jobs ready", timeout=2)
            if b"blkdebug: Suspended request 'held-alias'" not in guest.transcript:
                guest.until("blkdebug: Suspended request 'held-alias'", timeout=1)
            monitor.hmp('qemu-io data "wait_break held-alias"')
            guest.process.stdin.write(b"G")
            guest.process.stdin.flush()
            guest.until("probe: alias sibling leaf progress while disk held", timeout=1)
            monitor.hmp('qemu-io data "resume held-alias"')
            output = guest.until("minik> ", timeout=10)
            assert "shared OFD aliases preserve serialization and exact offsets OK" in output, output
            assert "FAILED" not in output and "sh: exit status" not in output, output
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
        finally:
            if monitor is not None:
                monitor.close()
            (ROOT / f"build/scheduling-alias-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
    print(f"PASS: {cpus} CPUs, real held disk write, FD aliases share OFD lease and exact offsets")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, nargs="+", choices=(1, 2, 4), default=(1, 2, 4))
    parser.add_argument("--disk", action="store_true", help="also hold a real backend write across sibling FD aliases")
    args = parser.parse_args()
    for cpus in args.cpus:
        run(cpus)
        if args.disk:
            aliases(cpus)


if __name__ == "__main__":
    main()
