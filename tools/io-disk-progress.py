#!/usr/bin/env python3
"""Suspend real virtio backend I/O with blkdebug, without suspending guest CPUs."""
import argparse
import json
from pathlib import Path
import runpy
import shutil
import socket
import struct
import tempfile
import time

from smoke import Minik, ROOT, free_pages


class Monitor:
    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX)
        deadline = time.monotonic() + 10
        while True:
            try:
                self.socket.connect(str(path))
                break
            except (FileNotFoundError, ConnectionRefusedError):
                assert time.monotonic() < deadline, "QMP did not start"
                time.sleep(0.01)
        self.socket.settimeout(10)
        self.stream = self.socket.makefile("rwb", buffering=0)
        assert "QMP" in json.loads(self.stream.readline())
        self.command("qmp_capabilities")

    def command(self, execute, arguments=None):
        request = {"execute": execute}
        if arguments is not None:
            request["arguments"] = arguments
        self.stream.write(json.dumps(request).encode() + b"\n")
        while True:
            response = json.loads(self.stream.readline())
            if "event" in response:
                continue
            assert "return" in response, response
            return response["return"]

    def hmp(self, command):
        return self.command("human-monitor-command", {"command-line": command})

    def close(self):
        self.stream.close()
        self.socket.close()


def run(cpus, timeout=False, event="pwritev", initialized_image=None, iso=None, version=3):
    provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
    with tempfile.TemporaryDirectory(prefix="io-disk-", dir=ROOT / "build") as directory:
        root = Path(directory)
        image = root / "data.img"
        if initialized_image is None:
            provision(image, version=version)
        else:
            shutil.copyfile(initialized_image, image)
        guest = Minik(cpus=cpus, network=False, disk=f"blkdebug::{image}", qmp=root / "qmp.sock", iso=iso)
        monitor = None
        try:
            guest.until("minik> ")
            monitor = Monitor(root / "qmp.sock")
            assert guest.command("touch /data/io-pending") == "minik> "
            assert guest.command("control chmod 777 /bin") == "minik> "
            baseline = free_pages(guest.command("mem"))
            monitor.hmp(f'qemu-io data "break {event} held-io"')
            command = f"probe io-disk {cpus}" + (" timeout" if timeout else "")
            guest.process.stdin.write(command.encode() + b"\r")
            guest.process.stdin.flush()
            guest.until("probe: disk jobs ready", timeout=10)
            evidence = "blkdebug: Suspended request 'held-io'"
            if evidence.encode() not in guest.transcript:
                guest.until(evidence, timeout=1)
            monitor.hmp('qemu-io data "wait_break held-io"')
            # wait_break confirms the observed real block coroutine is suspended.
            with image.open("rb") as source:
                header = source.read(3072)
            format5 = struct.unpack_from("<I", header, 8)[0] == 5
            if format5:
                with image.open("rb") as source:
                    source.seek(19 * 512 + 8)
                    assert struct.unpack("<Q", source.read(8))[0] == 0
            else:
                assert struct.unpack_from("<I", header, 512 + 64 + 4)[0] == 0
            assert struct.unpack_from("<I", header, 28)[0] == (
                1 if format5 else 0 if event == "flush_to_disk" else 1)
            start = time.monotonic()
            guest.process.stdin.write(b"G")
            guest.process.stdin.flush()
            progress = guest.until("probe: independent user/clock/cpu/memory/console progress", timeout=1.5)
            elapsed = time.monotonic() - start
            assert "absolute RAMFS/open/read/write/stat/readdir/rename/unlink/spawn progress with disk cwd" in progress, progress
            assert "jail: independent RAM-root/open/read/stat/rename/unlink/getcwd/spawn progress" in progress, progress
            assert "jail: global-root RAM paths remain independent" in progress, progress
            assert "pending disk jobs drained" not in progress, progress
            if timeout:
                finished = guest.until("minik> ", timeout=8)
                assert "probe: pending disk jobs drained" in finished, finished
                assert free_pages(guest.command("mem")) == baseline
                # Exercise reusable task/OFD slots while the old DMA is still pending.
                for _ in range(3):
                    assert "descriptor" in guest.command("probe io")
                monitor.hmp('qemu-io data "resume held-io"')
                barrier = guest.command("disk")
                assert "timed out" in barrier, barrier
                assert b"Resuming request 'held-io'" in guest.transcript
                assert "timed out" in guest.command("write /data/io-pending forbidden")
                assert free_pages(guest.command("mem")) == baseline
                with image.open("rb") as source:
                    assert struct.unpack_from("<I", source.read(512), 28)[0] == (1 if format5 else 0)
            else:
                monitor.hmp('qemu-io data "resume held-io"')
                finished = guest.until("minik> ", timeout=20)
                assert "probe: pending disk jobs drained" in finished, finished
                assert "ERROR" not in finished and "sh: exit status" not in finished, finished
                assert b"Could not" not in guest.transcript
                assert free_pages(guest.command("mem")) == baseline
                assert "mounted=1" in guest.command("disk")
            assert guest.command("control chmod 755 /bin") == "minik> "
            guest.halt()
            print(f"PASS: CPUs={cpus} {cpus} disk jobs, real {event} suspension; "
                  f"independent progress {elapsed:.3f}s; "
                  f"{'timeout, slot reuse and late DMA quarantined' if timeout else 'ordered exact completion'}")
        except Exception:
            print(guest.transcript.decode(errors="replace"))
            raise
        finally:
            prefix = "io-disk-v5" if version == 5 else "io-disk"
            (ROOT / f"build/{prefix}-{cpus}-{event}-{'timeout' if timeout else 'success'}.log").write_bytes(guest.transcript)
            if monitor:
                monitor.close()
            guest.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, choices=(1, 2, 4), nargs="+", default=[1, 2, 4])
    parser.add_argument("--format", type=int, choices=(3, 5), default=3)
    args = parser.parse_args()
    for cpus in args.cpus:
        run(cpus, version=args.format)
    run(args.cpus[-1], event="flush_to_disk", version=args.format)
    run(args.cpus[-1], timeout=True, version=args.format)
