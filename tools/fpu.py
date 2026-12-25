#!/usr/bin/env python3
"""Eager x87/SSE2 context isolation in private 128 MiB guests."""
import argparse
from pathlib import Path
import runpy
import tempfile
from smoke import Minik, ROOT, free_pages


def verify(cpus, disk=None):
    guest = Minik(cpus=cpus, network=False, disk=disk)
    try:
        guest.until("minik> ", timeout=120)
        baseline = free_pages(guest.command("mem"))
        for _ in range(2):
            output = guest.command("probe fpu", timeout=180)
            assert "all registers/control, timer/syscall/sleep, processes/fault/kill/reuse OK" in output, output
            assert "FAILED" not in output, output
            assert free_pages(guest.command("mem")) == baseline
        if disk:
            output = guest.command("/data/c-numeric", timeout=60)
            assert "compiled f64 SSE2 arithmetic/yield/sleep OK" in output, output
            assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        print(f"PASS fpu: {cpus} CPUs/128 MiB, all x87/XMM/control state, numerical results and exact reuse baselines")
    except Exception:
        print(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        (ROOT / f"build/fpu-{cpus}.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, nargs="+", choices=(1, 2, 4), default=(1, 2, 4))
    parser.add_argument("--disk", action="store_true")
    args = parser.parse_args()
    if args.disk:
        image_tools = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
        provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
        with tempfile.TemporaryDirectory(prefix="fpu-numeric-", dir=ROOT / "build") as directory:
            root = Path(directory)
            source, disk = root / "source.img", root / "private.img"
            provision(source, version=4)
            guest = Minik(cpus=1, network=False, disk=source)
            try:
                guest.until("minik> ", timeout=120)
                guest.halt()
            finally:
                guest.close()
            image_tools["upgrade"](source, disk, version=4, additions=[
                f"/data/c-numeric={ROOT / 'build/c/numeric'}",
            ])
            for cpus in args.cpus:
                verify(cpus, disk)
    else:
        for cpus in args.cpus:
            verify(cpus)
    guest = Minik(cpus=1, network=False, cpu="qemu64,+nx,+rdrand,-sse2")
    try:
        guest.until("x87/FXSR/SSE/SSE2 required")
        print("PASS fpu: missing SSE2 explicitly rejected before user dispatch")
    finally:
        (ROOT / "build/fpu-unsupported.log").write_bytes(guest.transcript)
        guest.close()
    guest = Minik(cpus=2, network=False, cpu="max,+nx,+rdrand")
    try:
        guest.until("minik> ")
        output = guest.command("probe fpu-avx")
        assert "fault 6" in output and "FAILED" not in output, output
        assert "all registers/control" in guest.command("probe fpu", timeout=180)
        guest.halt()
        print("PASS fpu: AVX-capable CPU rejects VZEROUPPER; eager legacy state remains isolated")
    finally:
        (ROOT / "build/fpu-avx.log").write_bytes(guest.transcript)
        guest.close()
