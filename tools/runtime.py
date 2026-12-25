#!/usr/bin/env python3
"""Native cancellation, truthful diagnostics and guarded-stack fatal tests at 128 MiB."""
import argparse
import importlib.util
from pathlib import Path
import runpy
import socket
import tempfile
import threading
from smoke import Minik, ROOT, free_pages


def run(cpus):
    server = socket.socket()
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind(("0.0.0.0", 19991))
    server.listen()
    server.settimeout(0.1)
    connections = []
    stopped = threading.Event()

    def accept():
        while not stopped.is_set():
            try:
                connection, _ = server.accept()
                connections.append(connection)
            except socket.timeout:
                continue

    thread = threading.Thread(target=accept)
    thread.start()
    guest = Minik(cpus=cpus, capture=f"runtime-{cpus}.pcap")
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        output = guest.command("probe runtime", timeout=60)
        assert "runtime: kill/reuse/DAC/wait/CPU/frames OK" in output, output
        assert "ERROR" not in output, output
        assert free_pages(guest.command("mem")) == baseline
        guest.process.stdin.write(b"probe runtime-foreground\r")
        guest.process.stdin.flush()
        guest.until("runtime: nested input waiting")
        guest.process.stdin.write(b"N")
        guest.process.stdin.flush()
        output = guest.until("minik> ")
        assert "runtime: nested console lease OK" in output, output
        assert "ERROR" not in output, output
        assert free_pages(guest.command("mem")) == baseline
        assert "attributed-kernel-us=" in guest.command("top")
        guest.halt()
        print(f"PASS runtime: CPUs={cpus}, spin/console/pipe/TCP kills, UID denial, PID reuse, exact frames, nested console")
    except Exception:
        print(guest.transcript.decode(errors="replace"))
        raise
    finally:
        (ROOT / f"build/runtime-{cpus}.log").write_bytes(guest.transcript)
        guest.close()
        stopped.set()
        thread.join()
        server.close()
        for connection in connections:
            connection.close()


def disk(cpus, late=False):
    spec = importlib.util.spec_from_file_location("disk_progress", ROOT / "tools/io-disk-progress.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
    with tempfile.TemporaryDirectory(prefix="runtime-disk-", dir=ROOT / "build") as directory:
        root = Path(directory)
        image = root / "data.img"
        provision(image)
        guest = Minik(cpus=cpus, network=False, disk=f"blkdebug::{image}", qmp=root / "qmp.sock")
        monitor = None
        try:
            guest.until("minik> ")
            guest.command("touch /data/runtime")
            baseline = free_pages(guest.command("mem"))
            monitor = module.Monitor(root / "qmp.sock")
            monitor.hmp('qemu-io data "break pwritev runtime-held"')
            guest.process.stdin.write(b"probe runtime-disk\r")
            guest.process.stdin.flush()
            guest.until("runtime: disk kill accepted")
            monitor.hmp('qemu-io data "wait_break runtime-held"')
            if not late:
                monitor.hmp('qemu-io data "resume runtime-held"')
            output = guest.until("minik> ", timeout=12)
            assert "runtime: disk drain reaped" in output, output
            assert "ERROR" not in output, output
            assert free_pages(guest.command("mem")) == baseline
            for _ in range(3):
                assert "descriptor" in guest.command("probe io")
            if late:
                monitor.hmp('qemu-io data "resume runtime-held"')
                assert "timed out" in guest.command("disk")
            else:
                assert "drain safely" in guest.command("cat /data/runtime")
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
            print(f"PASS runtime disk: CPUs={cpus}, kill with {'late DMA quarantine' if late else 'active commit drain'}")
        except Exception:
            print(guest.transcript.decode(errors="replace"))
            raise
        finally:
            (ROOT / f"build/runtime-disk-{cpus}-{late}.log").write_bytes(guest.transcript)
            if monitor:
                monitor.close()
            guest.close()


def guard(cpus, iso):
    guest = Minik(cpus=cpus, network=False, iso=iso)
    try:
        guest.until("guard-test: expected fatal")
        guest.until("execute=0", timeout=10)
        text = guest.transcript.decode(errors="replace")
        assert "MINIK PANIC" in text and "kernel exception 14" in text, text
        assert "stack-slot=Some(" in text and "present=0 write=1 user=0" in text, text
        assert guest.process.poll() is None, "expected isolated fatal halt"
        print(f"PASS guard: CPUs={cpus}, actual unmapped stack push, IST fault report and NMI stop/ack")
    finally:
        (ROOT / f"build/runtime-guard-{cpus}.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1, 2, 4])
    parser.add_argument("--guard-iso", type=Path)
    parser.add_argument("--disk", action="store_true")
    args = parser.parse_args()
    for cpus in args.cpus:
        if args.guard_iso:
            guard(cpus, args.guard_iso)
        elif args.disk:
            disk(cpus)
            disk(cpus, late=True)
        else:
            run(cpus)
