#!/usr/bin/env python3
"""Verify Linux x86_64 ABI execution in MiniK using only private QEMU disks."""
import argparse
import contextlib
import os
from pathlib import Path
import runpy
import struct
import subprocess
import sys
import tempfile

from smoke import Minik, ROOT, USER_ELFS, contains, free_pages

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
MESSAGE = "Linux ELF: native syscall on MiniK\n"
PROBE = "Linux ABI: stack, auxv, identity, errno and BSS OK\n"
PROGRAMS = ("hello", "seven", "repeat", "copy", "widecopy", "isolation", "probe")


@contextlib.contextmanager
def boot(iso, disk, cpus, log):
    guest = Minik(network=False, iso=iso, disk=disk, cpus=cpus)
    try:
        yield guest, guest.until("minik> ")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        guest.close()
        with log.open("ab") as output:
            output.write(guest.transcript)


def okay(guest, command):
    assert guest.command(command) == "minik> ", command


def malformed_files(examples):
    hello = (examples / "hello").read_bytes()
    phoff = struct.unpack_from("<Q", hello, 32)[0]
    count = struct.unpack_from("<H", hello, 56)[0]
    headers = [phoff + i * 56 for i in range(count)]
    loads = [h for h in headers if struct.unpack_from("<I", hello, h)[0] == 1]
    stack = next(h for h in headers if struct.unpack_from("<I", hello, h)[0] == 0x6474e551)
    cases = {
        "truncated": (32, None, None),
        "class": (4, "<B", 1),
        "osabi": (7, "<B", 9),
        "pie": (16, "<H", 3),
        "arm": (18, "<H", 183),
        "phoff": (32, "<Q", (1 << 64) - 1),
        "phsize": (54, "<H", 55),
        "phcount": (56, "<H", 17),
        "interp": (stack, "<I", 3),
        "dynamic": (stack, "<I", 2),
        "tls": (stack, "<I", 7),
        "unknown": (stack, "<I", 0x12345678),
        "exec-stack": (stack + 4, "<I", 7),
        "wx": (loads[1] + 4, "<I", 7),
        "overlap": (loads[1] + 16, "<Q", 0x400000),
        "unaligned": (loads[1] + 16, "<Q", 0x401001),
        "file-overflow": (loads[1] + 8, "<Q", (1 << 64) - 1),
        "memory-overflow": (loads[1] + 40, "<Q", (1 << 64) - 1),
        "file-size": (loads[1] + 32, "<Q", 0x1000000),
        "entry": (24, "<Q", 0x1000000),
        "bss-entry": (24, "<Q", struct.unpack_from("<Q", hello, loads[-1] + 16)[0]),
    }
    for name, (offset, fmt, value) in cases.items():
        content = bytearray(hello)
        if fmt is None:
            del content[offset:]
        else:
            struct.pack_into(fmt, content, offset, value)
        yield name, content


def linux_baseline(examples):
    environment = dict(os.environ, MINIK_LINUX="works")
    for name, arguments, data, expected, code in (
        ("hello", [], b"", MESSAGE.encode(), 0),
        ("seven", [], b"", MESSAGE.encode(), 7),
        ("repeat", [], b"", MESSAGE.encode() * 200, 0),
        ("copy", [], b"Linux stdin/stdout\n" * 1000, b"Linux stdin/stdout\n" * 1000, 0),
        ("widecopy", [], b"wide fd\n" * 1000, b"wide fd\n" * 1000, 0),
        ("probe", ["a b", "", "tail"], b"x", PROBE.encode(), 0),
    ):
        result = subprocess.run(
            [str(examples / name), *arguments], input=data, capture_output=True,
            env=environment, timeout=30, check=False,
        )
        assert result.returncode == code and result.stdout == expected, (
            name, result.returncode, result.stdout, result.stderr)


def verify(args, cpus):
    log = ROOT / f"build/linux-{cpus}.log"
    log.write_bytes(b"")
    with tempfile.TemporaryDirectory(prefix=f"linux-{cpus}-", dir=ROOT / "build") as directory:
        root = Path(directory)
        blank = root / "blank.img"
        provision(blank, version=3)
        with boot(args.iso, blank, cpus, log) as (guest, _):
            guest.halt()
        additions = [f"/data/{name}={args.examples / name}" for name in PROGRAMS]
        additions.append(f"/data/launcher={args.launcher}")
        malformed = list(malformed_files(args.examples))
        for name, content in malformed:
            path = root / name
            path.write_bytes(content)
            additions.append(f"/data/bad-{name}={path}")
        disk = root / "linux.img"
        upgrade(blank, disk, version=5, additions=additions)
        with boot(args.iso, disk, cpus, log) as (guest, _):
            contains(guest.command("probe linux"), "checked request and reserved arguments OK")
            contains(guest.command("linux"), "usage: linux PATH")
            okay(guest, "export MINIK_LINUX=works")
            contains(guest.command("linux /data/hello"), MESSAGE)
            contains(guest.command("echo x | linux /data/probe 'a b' '' tail"), PROBE)
            contains(guest.command("linux /data/isolation"), MESSAGE)
            okay(guest, "linux /data/hello > /data/output")
            contains(guest.command("cat /data/output"), MESSAGE)
            okay(guest, "write /tmp/linux-status linux /data/seven")
            contains(guest.command("source /tmp/linux-status"), "exit status 7")
            contains(guest.command("control run 1000 1000 0 sh"), "Minik shell.")
            contains(guest.command("echo x | linux /data/probe 'a b' '' tail"), PROBE)
            guest.command("exit")
            contains(guest.command("control jail /data 1000 1000 0 /launcher /hello"), MESSAGE)
            contains(guest.command("control jail /data 1000 1000 0 /launcher /bin/echo"), "not found")
            contains(guest.command("echo pipe-input | linux /data/copy"), "pipe-input\n")
            output = guest.command("linux /data/repeat | linux /data/widecopy | cat", timeout=60)
            assert output == MESSAGE * 200 + "minik> ", output
            contains(guest.command("linux /data/copy < /data/output"), MESSAGE)
            for name, _ in malformed:
                contains(guest.command(f"linux /data/bad-{name}"), "invalid argument")
            baseline = free_pages(guest.command("mem"))
            for _ in range(3):
                contains(guest.command("linux /data/hello"), MESSAGE)
                contains(guest.command("echo x | linux /data/probe 'a b' '' tail"), PROBE)
                contains(guest.command("linux /data/bad-wx"), "invalid argument")
            assert free_pages(guest.command("mem")) == baseline, "Linux ABI leaked frames"
            contains(guest.command("echo native-ABI-preserved"), "native-ABI-preserved\n")
            guest.halt()
        with boot(args.iso, disk, cpus, log) as (guest, _):
            contains(guest.command("linux /data/hello"), MESSAGE)
            contains(guest.command("cat /data/output"), MESSAGE)
            guest.halt()
    print(f"PASS Linux ABI: {cpus} CPUs, Linux baseline, stack/auxv/errno, real I/O, "
          f"ABI isolation, {len(malformed)} malformed files, cleanup and reboot", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path,
                        default=Path(os.environ.get("MINIK_TEST_ISO", ROOT / "build/minik.iso")))
    parser.add_argument("--examples", type=Path, default=ROOT / "build/linux")
    parser.add_argument("--launcher", type=Path, default=USER_ELFS / "linux")
    parser.add_argument("--cpus", type=int, nargs="+", choices=(1, 2, 4), default=[1, 2, 4])
    args = parser.parse_args()
    linux_baseline(args.examples)
    for cpus in args.cpus:
        verify(args, cpus)


if __name__ == "__main__":
    main()
