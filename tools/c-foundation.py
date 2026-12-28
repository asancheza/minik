#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Real C runtime/tools tests; only explicitly selected private v4 guest disks."""
import argparse
from pathlib import Path
import runpy
import tempfile
import time
from smoke import Minik, ROOT, contains, free_pages

compat = runpy.run_path(str(ROOT / "tools/c-compat.py"))
image_tools = compat["image_tools"]
provision = compat["provision"]


def run(cpus):
    with tempfile.TemporaryDirectory(prefix=f"c-foundation-{cpus}-", dir=ROOT / "build") as directory:
        root = Path(directory)
        source, disk = root / "source.img", root / "private.img"
        provision(source, version=4)
        boot_start = time.monotonic()
        guest = Minik(cpus=cpus, network=False, disk=source)
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")
            print(f"CPUS={cpus} initializer first prompt: {time.monotonic() - boot_start:.2f}s", flush=True)
            guest.halt()
        finally:
            guest.close()
        original = source.read_bytes()
        fixtures = {"input": b"z\nb\na\nb", "utf": "á 日\n".encode(),
                    "empty": b"", "oom": b"z\n" * 40000, "copy-source": b"abc" * 2000}
        additions = [f"/data/{name}={ROOT / 'build/c' / binary}" for name, binary in
                     [("c-foundation", "foundation"), ("c-wc", "c-wc"), ("c-sort", "c-sort"),
                      ("c-check", "check"), ("c-copy", "copy")]]
        for name, data in fixtures.items():
            path = root / name
            path.write_bytes(data)
            additions.append(f"/data/{name}={path}")
        image_tools["upgrade"](source, disk, version=4, additions=additions)
        boot_start = time.monotonic()
        guest = Minik(cpus=cpus, network=False, disk=disk)
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")
            print(f"CPUS={cpus} writable first prompt: {time.monotonic() - boot_start:.2f}s", flush=True)
            action_start = time.monotonic()
            baseline = free_pages(guest.command("mem"))
            for _ in range(2):
                result = guest.command("/data/c-foundation test", timeout=180)
                contains(result, "C foundation: native allocation/stdio/math/env/resize OK")
                contains(result, "C exit: second\nC exit: first\n")
                assert free_pages(guest.command("mem")) == baseline
            contains(guest.command("/data/c-foundation exclusive"),
                     "C foundation: exclusive OK")
            assert free_pages(guest.command("mem")) == baseline
            contains(guest.command("/data/c-check test", timeout=90),
                     "C check: files/cwd/rename/unlink/pipe/wait/errors OK")
            contains(guest.command("/data/c-check args 'a b'"),
                     "C args: quotes remain literal")
            contains(guest.command("/data/c-copy /data/copy-source /data/copied"),
                     "C copy: complete")
            contains(guest.command(
                "python -c print(open('/data/copied','rb').read()==b'abc'*2000)"), "True\n")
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
            print(f"CPUS={cpus} writable checks: {time.monotonic() - action_start:.2f}s", flush=True)
            guest.halt()
        except Exception:
            print(guest.transcript.decode(errors="replace"))
            raise
        finally:
            (ROOT / f"build/c-foundation-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        committed = disk.read_bytes()
        image_tools["validate_image"](committed)
        boot_start = time.monotonic()
        guest = Minik(cpus=cpus, network=False, disk=disk, disk_options=",readonly=on")
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")
            print(f"CPUS={cpus} readonly first prompt: {time.monotonic() - boot_start:.2f}s", flush=True)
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
    for name in ["foundation", "c-wc", "c-sort", "check", "copy"]:
        compat["inspect_elf"](ROOT / "build/c" / name)
    for cpus in args.cpus:
        run(cpus)
