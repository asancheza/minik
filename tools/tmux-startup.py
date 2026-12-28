#!/usr/bin/env python3
"""Verify the real freestanding tmux ELF in private 128 MiB Minik guests."""
import argparse
from pathlib import Path
import runpy
import subprocess
import tempfile

from smoke import Minik, ROOT, contains, free_pages

IMAGE = ROOT / "build/tmux/minik-tmux.iso"
ELF = ROOT / "build/tmux/native/tmux/tmux"
formats = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]


def run(cpus):
    with tempfile.TemporaryDirectory(prefix=f"tmux-startup-{cpus}-",
                                     dir=ROOT / "build/tmux") as directory:
        root = Path(directory)
        source = root / "source-v4.img"
        provision(source, version=4)
        guest = Minik(network=False, cpus=cpus, iso=IMAGE, disk=source)
        try:
            contains(guest.until("minik> ", timeout=90), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        original = source.read_bytes()
        disk = root / "tmux-v4.img"
        formats["upgrade"](source, disk, version=4, additions=[f"/data/tmux={ELF}"])
        assert source.read_bytes() == original, "installer changed its source"
        guest = Minik(network=False, cpus=cpus, iso=IMAGE, disk=disk)
        try:
            contains(guest.until("minik> ", timeout=90), "/data mounted (v4")
            baseline = free_pages(guest.command("mem"))
            for _ in range(3):
                output = guest.command("/data/tmux -V", timeout=90)
                assert output == "tmux 3.5a\nminik> ", output
                assert free_pages(guest.command("mem")) == baseline, "tmux frames leaked"
            contains(guest.command("/data/tmux -Z"), "usage:")
            assert free_pages(guest.command("mem")) == baseline, "argument-error frames leaked"
            contains(guest.command("echo tmux-startup-shell-ok"), "tmux-startup-shell-ok\n")
            guest.halt()
        except Exception:
            print(guest.transcript.decode(errors="replace")[-12000:])
            raise
        finally:
            (ROOT / f"build/tmux/startup-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        formats["validate_image"](disk.read_bytes())
        assert source.read_bytes() == original, "source fixture changed"
    print(f"PASS native tmux 3.5a startup: {cpus} CPUs, 128 MiB, "
          "repeated version/error exits, exact frame recovery, original shell")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(2, 4), default=[2, 4])
    args = parser.parse_args()
    assert not subprocess.check_output(["x86_64-linux-gnu-nm", "-u", ELF])
    headers = subprocess.check_output(["x86_64-linux-gnu-readelf", "-lW", ELF], text=True)
    assert "EXEC (Executable file)" in headers and "INTERP" not in headers
    assert "DYNAMIC" not in headers and "RWE" not in headers
    assert len([line for line in headers.splitlines()
                if line.strip().startswith("LOAD")]) == 3
    for cpus in args.cpus:
        run(cpus)


if __name__ == "__main__":
    main()
