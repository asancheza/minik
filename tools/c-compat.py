#!/usr/bin/env python3
"""Compile/link inspection and real static-C guests on private MinikFSv4 disks."""
import argparse
from pathlib import Path
import runpy
import subprocess
import tempfile

from smoke import Minik, ROOT, contains, free_pages

image_tools = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]


def inspect_elf(path):
    assert not subprocess.check_output(["x86_64-linux-gnu-nm", "-u", str(path)])
    headers = subprocess.check_output(
        ["x86_64-linux-gnu-readelf", "-lW", str(path)], text=True)
    assert "INTERP" not in headers and "DYNAMIC" not in headers, headers
    loads = [line for line in headers.splitlines() if line.strip().startswith("LOAD")]
    assert len(loads) == 3 and not any("RWE" in line for line in loads), headers
    assert "EXEC (Executable file)" in headers, headers


def run(cpus):
    with tempfile.TemporaryDirectory(prefix=f"c-compat-{cpus}-", dir=ROOT / "build") as directory:
        root = Path(directory)
        source = root / "source-v4.img"
        provision(source, version=4)
        guest = Minik(cpus=cpus, network=False, disk=source)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        original = source.read_bytes()
        disk = root / "private-v4.img"
        image_tools["upgrade"](source, disk, version=4, additions=[
            f"/data/c-check={ROOT / 'build/c/check'}",
            f"/data/c-copy={ROOT / 'build/c/copy'}",
        ])
        assert source.read_bytes() == original, "source image was modified"
        guest = Minik(cpus=cpus, network=False, disk=disk)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            baseline = free_pages(guest.command("mem"))
            for _ in range(3):
                contains(guest.command("/data/c-check test", timeout=90),
                         "C check: files/cwd/rename/unlink/pipe/wait/errors OK")
                assert free_pages(guest.command("mem")) == baseline
            contains(guest.command("/data/c-check args 'a b'"),
                     "C args: quotes remain literal")
            # A real compiled utility streams across multiple calls, and persists.
            contains(guest.command(
                "python -c f=open('/data/source','w'); f.write('abc'*2000); f.close()"),
                "minik> ")
            contains(guest.command("/data/c-copy /data/source /data/copied"),
                     "C copy: complete")
            contains(guest.command(
                "python -c print(open('/data/copied','rb').read()==b'abc'*2000)"),
                "True\n")
            contains(guest.command("/data/c-copy /data/missing /data/no-copy"),
                     "source: No such file or directory")
            assert "C copy: complete" not in guest.command("/data/c-copy")
            # Existing native ABI path/process regressions, without new RAMFS nodes.
            contains(guest.command("probe fs-disk", timeout=90),
                     "filesystem rename/unlink/cwd/leases/resources OK")
            contains(guest.command("probe io"), "descriptor")
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
        except Exception:
            print(guest.transcript.decode(errors="replace"))
            raise
        finally:
            (ROOT / f"build/c-compat-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        committed = disk.read_bytes()
        image_tools["validate_image"](committed)
        guest = Minik(cpus=cpus, network=False, disk=disk, disk_options=",readonly=on")
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            contains(guest.command(
                "python -c print(open('/data/copied','rb').read()==b'abc'*2000)"),
                "True\n")
            output = guest.command("/data/c-copy /data/source /data/copied")
            contains(output, "destination: Read-only filesystem")
            assert "C copy: complete" not in output
            guest.halt()
        finally:
            (ROOT / f"build/c-compat-ro-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        assert disk.read_bytes() == committed, "read-only guest modified disk"
        assert source.read_bytes() == original, "source fixture was modified"
    print(f"PASS C compatibility: CPUs={cpus}, 128MiB, static ELF, repeated exact-frame "
          "recovery, native ABI, v4 persistence/read-only, raw argv and explicit errors")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1, 2, 4])
    args = parser.parse_args()
    for name in ("check", "copy"):
        inspect_elf(ROOT / "build/c" / name)
    for cpus in args.cpus:
        run(cpus)
