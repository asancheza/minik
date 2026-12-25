#!/usr/bin/env python3
"""Real INTx/idle wake evidence; no synthetic event is counted as device progress."""
import argparse
import importlib.util
import re
import socket
import runpy
import tempfile
import time
from pathlib import Path

from smoke import Minik, ROOT, free_pages
from servers import unused_port


def snapshot(guest):
    output = guest.command("probe irq")
    values = dict((name, int(value)) for name, value in re.findall(r"([\w-]+)=(\d+)", output))
    assert len(values) == 9 and "ERROR" not in output, output
    return values


def network(cpus, sparse=False, iso=None):
    port = unused_port()
    guest = Minik(
        cpus=cpus, cpu_topology="sockets=2,cores=3,threads=1,maxcpus=6" if sparse else None,
        netdev=f"user,id=net0,hostfwd=tcp:127.0.0.1:{port}-10.0.2.15:44000",
        capture=f"device-irqs-{cpus}-{sparse}.pcap", iso=iso,
    )
    peer = None
    try:
        boot = guest.until("minik> ")
        assert "irq: ACPI IOAPIC" in boot and "irq: rtl8139 INTx" in boot, boot
        baseline = free_pages(guest.command("mem"))
        if sparse:
            topology = guest.command("probe smp 4", timeout=120)
            assert "FAILED" not in topology and "CPUs=4 user-CPUID-mask=0xf" in topology, topology
            assert {int(value) for value in re.findall(r"lapic=(\d+)", topology)} == {0, 1, 2, 4}, topology
            assert free_pages(guest.command("mem")) == baseline
        before = snapshot(guest)
        assert 3 <= before["network-line"] <= 15 and before["disk-line"] == 0, before
        guest.process.stdin.write(b"tcp --listen 44000 1\r")
        guest.process.stdin.flush()
        guest.until("TCP listening on")
        peer = socket.create_connection(("127.0.0.1", port), timeout=5)
        guest.until("TCP accepted ")
        time.sleep(0.15)  # The native receive is actually held without supplied payload.
        peer.sendall(b"IRQ-wakeup")
        peer.shutdown(socket.SHUT_WR)
        peer.settimeout(5)
        echo = bytearray()
        while chunk := peer.recv(4096):
            echo.extend(chunk)
        assert echo == b"IRQ-wakeup", echo
        guest.until("minik> ")
        after = snapshot(guest)
        assert after["network"] > before["network"], (before, after)
        assert (after["halt-wakes"] > before["halt-wakes"]
                or after["early-polls"] > before["early-polls"]), (before, after)
        assert after["network-status"] & 1, after
        assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        print(f"PASS actual RTL8139 held receive IRQ wake/reschedule: cpus={cpus} sparse={sparse} {after}")
    finally:
        (ROOT / f"build/device-irqs-{cpus}-{sparse}.log").write_bytes(guest.transcript)
        if peer:
            peer.close()
        guest.close()


def absent(cpus, iso=None):
    guest = Minik(cpus=cpus, network=False, iso=iso)
    try:
        boot = guest.until("minik> ")
        assert "network: unavailable" in boot, boot
        if iso:
            assert "irq-test: invalid/unregistered route and software spurious vector OK" in boot, boot
        baseline = free_pages(guest.command("mem"))
        info = snapshot(guest)
        assert info["network-line"] == info["disk-line"] == info["network"] == info["disk"] == 0, info
        assert info["spurious"] == (1 if iso else 0), info
        assert "network interface unavailable" in guest.command("ip")
        assert "storage device unavailable" in guest.command("disk").lower()
        assert "alive" in guest.command("echo alive")
        assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        print(f"PASS absent devices/invalid ABI/spurious isolation: cpus={cpus}")
    finally:
        (ROOT / f"build/device-irqs-absent-{cpus}.log").write_bytes(guest.transcript)
        guest.close()

def shared(cpus, iso=None):
    progress = runpy.run_path(str(ROOT / "tools/io-disk-progress.py"))
    with tempfile.TemporaryDirectory(prefix="irq-shared-", dir=ROOT / "build") as directory:
        root = Path(directory)
        image = root / "data.img"
        runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"](image, version=2)
        guest = Minik(cpus=cpus, disk=image, qmp=root / "qmp.sock", iso=iso,
                      capture=f"device-irqs-shared-{cpus}.pcap")
        monitor = None
        try:
            guest.until("minik> ")
            baseline = free_pages(guest.command("mem"))
            before = snapshot(guest)
            assert before["network-line"] == before["disk-line"] != 0, before
            assert "1 received" in guest.command("ping 10.0.2.2 1")
            assert guest.command("write /data/irq real-shared-irq") == "minik> "
            assert "real-shared-irq" in guest.command("cat /data/irq")
            assert "flush complete" in guest.command("disk flush")
            after = snapshot(guest)
            assert after["network"] > before["network"] and after["disk"] > before["disk"], (before, after)
            assert after["spurious"] == before["spurious"] and after["disk-status"] & 1, after
            monitor = progress["Monitor"](root / "qmp.sock")
            monitor.command("block_resize", {"device": "data", "size": image.stat().st_size + 512})
            time.sleep(0.1)
            config = snapshot(guest)
            assert config["disk"] > after["disk"] and config["disk-status"] & 2, (after, config)
            assert "storage I/O failed (-81)" in guest.command("disk flush")
            assert "error=-81" in guest.command("disk")
            assert "storage I/O failed (-81)" in guest.command("write /data/irq not-acknowledged")
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
            print(f"PASS shared INTx RX/TX/read/write/FLUSH and real configuration-change failure: cpus={cpus} {config}")
        finally:
            (ROOT / f"build/device-irqs-shared-{cpus}.log").write_bytes(guest.transcript)
            if monitor:
                monitor.close()
            guest.close()

def unsupported():
    guest = Minik(cpus=5, network=False)
    try:
        guest.until("unsupported CPU count 5; supported 1..=4")
        print("PASS explicit unsupported five-CPU topology rejection before IRQ/AP publication")
    finally:
        (ROOT / "build/device-irqs-unsupported.log").write_bytes(guest.transcript)
        guest.close()


def regression(cpus, name, functions):
    spec = importlib.util.spec_from_file_location("irq_regression", ROOT / f"tools/{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)

    class EvidenceGuest(Minik):
        irq_before = None

        def __init__(self, *args, **kwargs):
            super().__init__(*args, **kwargs)
            self.initial_boot = True

        def until(self, text, timeout=30):
            if self.initial_boot and text == "minik> ":
                self.initial_boot = False
                # Initial provisioning validates all 64 MiB of zeroed media;
                # this is not any held-I/O response/progress deadline.
                timeout = 90
            return super().until(text, timeout)

        def command(self, command, timeout=30):
            output = super().command(command, timeout)
            if command == "mem" and self.irq_before is None:
                self.irq_before = snapshot(self)
            return output

        def halt(self):
            info = snapshot(self)
            assert self.irq_before is not None
            if info["disk-line"]:
                assert info["disk"] > self.irq_before["disk"], (self.irq_before, info)
                assert info["disk-status"] & 1, info
            if info["network-line"]:
                assert info["network"] > self.irq_before["network"], (self.irq_before, info)
            print(f"IRQ evidence {name} cpus={cpus}: {info}")
            super().halt()

    module.Minik = EvidenceGuest
    for function, kwargs in functions:
        getattr(module, function)(cpus, **kwargs)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1, 2, 4])
    parser.add_argument("--spurious-iso", type=str)
    parser.add_argument("--progress", action="store_true")
    args = parser.parse_args()
    for cpus in args.cpus:
        network(cpus)
        absent(cpus, args.spurious_iso)
        shared(cpus)
        if args.progress:
            regression(cpus, "io-progress", [("run", {}), ("retirement", {})])
            regression(cpus, "io-disk-progress", [
                ("run", {}), ("run", {"event": "flush_to_disk"}), ("run", {"timeout": True}),
            ])
            regression(cpus, "runtime", [("disk", {}), ("disk", {"late": True})])
    if 4 in args.cpus:
        network(4, sparse=True)
    unsupported()
