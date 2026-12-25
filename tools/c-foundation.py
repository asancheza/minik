#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Real C runtime/tools tests; only explicitly selected private v4 guest disks."""
import argparse
from pathlib import Path
import runpy
import tempfile
from smoke import Minik, ROOT, contains, free_pages

compat = runpy.run_path(str(ROOT / "tools/c-compat.py"))
image_tools = compat["image_tools"]
provision = compat["provision"]


def run(cpus):
    with tempfile.TemporaryDirectory(prefix=f"c-foundation-{cpus}-", dir=ROOT / "build") as directory:
        root = Path(directory)
        source, disk = root / "source.img", root / "private.img"
        provision(source, version=4)
        guest = Minik(cpus=cpus, network=False, disk=source)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        original = source.read_bytes()
        fixtures = {"input": b"z\nb\na\nb", "utf": "á 日\n".encode(),
                    "empty": b"", "oom": b"z\n" * 40000}
        additions = [f"/data/{name}={ROOT / 'build/c' / binary}" for name, binary in
                     [("c-foundation", "foundation"), ("c-wc", "c-wc"), ("c-sort", "c-sort")]]
        for name, data in fixtures.items():
            path = root / name
            path.write_bytes(data)
            additions.append(f"/data/{name}={path}")
        image_tools["upgrade"](source, disk, version=4, additions=additions)
        guest = Minik(cpus=cpus, network=False, disk=disk)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            baseline = free_pages(guest.command("mem"))
            for _ in range(2):
                result = guest.command("/data/c-foundation test", timeout=180)
                contains(result, "C foundation: native allocation/stdio/math/env/resize OK")
                contains(result, "C exit: second\nC exit: first\n")
                assert free_pages(guest.command("mem")) == baseline
            contains(guest.command("/data/c-wc -m /data/utf"), "4 /data/utf\n")
            contains(guest.command("/data/c-wc -c /data/utf"), "7 /data/utf\n")
            contains(guest.command("/data/c-sort -u /data/input"), "a\nb\nz\n")
            contains(guest.command("echo hello world | /data/c-wc"), "1 2 12\n")
            contains(guest.command("/data/c-wc /data/missing"), "No such file or directory")
            contains(guest.command("/data/c-sort /data/oom", timeout=180), "out of memory")
            contains(guest.command("/data/c-sort -c /data/empty"), "minik> ")
            contains(guest.command('/data/c-foundation args "a b" ""'),
                     "C foundation: vector args OK")
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
        except Exception:
            print(guest.transcript.decode(errors="replace"))
            raise
        finally:
            (ROOT / f"build/c-foundation-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        committed = disk.read_bytes()
        image_tools["validate_image"](committed)
        guest = Minik(cpus=cpus, network=False, disk=disk, disk_options=",readonly=on")
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            contains(guest.command("/data/c-foundation ro"), "C foundation: readonly OK")
            guest.halt()
        finally:
            (ROOT / f"build/c-foundation-ro-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        assert disk.read_bytes() == committed
        assert source.read_bytes() == original
    print(f"PASS C foundation: CPUs={cpus}, 128MiB, native runtime/tools, v4/readonly")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1])
    args = parser.parse_args()
    for name in ["foundation", "c-wc", "c-sort"]:
        compat["inspect_elf"](ROOT / "build/c" / name)
    for cpus in args.cpus:
        run(cpus)
